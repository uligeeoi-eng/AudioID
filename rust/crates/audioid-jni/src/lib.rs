//! Raw JNI bridge (D-02): five native methods, registered in `JNI_OnLoad`, and the
//! `HostCallbacks` up-calls (`openFd`, `onEvent`). All logic lives in `audioid-core`.
//!
//! Rules (02 §14): the `JavaVM` and the `GlobalRef` of the host are cached; Rust threads attach
//! permanently before calling Kotlin; every up-call checks and clears a pending Java exception;
//! up-calls run inside a local frame; `nPush` copies the array in chunks of ≤ 16 384 samples
//! (no `GetPrimitiveArrayCritical`); every entry point is wrapped in `catch_unwind`.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::fs::File;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use audioid_core::ctx::EngineConfig;
use audioid_core::engine::Engine;
use audioid_core::host::{Host, HostError, UriKind};
use jni::objects::{GlobalRef, JObject, JShortArray, JString, JValue};
use jni::sys::{jint, jlong, jstring, JNI_ERR, JNI_VERSION_1_6};
use jni::{JNIEnv, JavaVM, NativeMethod};
use parking_lot::RwLock;

const DEFAULT_NATIVE_CLASS: &str = "com/audioid/app/nativebridge/NativeCore";
const CHUNK: usize = 16_384;

static ENGINE: RwLock<Option<Arc<Engine>>> = RwLock::new(None);

fn native_class() -> &'static str {
    option_env!("AUDIOID_NATIVE_CLASS").unwrap_or(DEFAULT_NATIVE_CLASS)
}

/// `…/nativebridge/NativeCore` → `…/nativebridge/HostCallbacks` unless overridden.
fn host_class() -> String {
    if let Some(c) = option_env!("AUDIOID_HOST_CLASS") {
        return c.to_string();
    }
    match native_class().rsplit_once('/') {
        Some((pkg, _)) => format!("{pkg}/HostCallbacks"),
        None => "HostCallbacks".to_string(),
    }
}

fn engine() -> Option<Arc<Engine>> {
    ENGINE.read().clone()
}

/// A response envelope for failures that happen before the engine can answer.
fn error_json(code: &str, message: &str) -> String {
    serde_json::json!({
        "v": 1, "id": null, "ok": false,
        "error": { "code": code, "message": message, "retryable": code != "E_BAD_REQUEST", "details": {} },
    })
    .to_string()
}

/// Clears a pending Java exception after an up-call.
fn clear_exception(env: &mut JNIEnv) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
}

/// `openFd` result → `File` or the matching host error (00 §8.4: −1 not found, −2 denied, −3 I/O).
fn fd_to_file(fd: i32) -> Result<File, HostError> {
    match fd {
        f if f >= 0 => {
            // SAFETY: `openFd` hands over a descriptor obtained with `detachFd()`; Rust owns it now.
            Ok(unsafe { audioid_core::host::fd::file_from_owned_fd(f) })
        }
        -1 => Err(HostError::NotFound),
        -2 => Err(HostError::PermissionDenied),
        other => Err(HostError::Io(format!("openFd failed ({other})"))),
    }
}

struct AndroidHost {
    vm: JavaVM,
    callbacks: GlobalRef,
}

impl Host for AndroidHost {
    fn open_fd(&self, uri: &str, _kind: UriKind) -> Result<File, HostError> {
        // The source kind is not passed over JNI; Kotlin tells staged files by their path (03 §4).
        let mut env = self
            .vm
            .attach_current_thread_permanently()
            .map_err(|e| HostError::Io(e.to_string()))?;
        let result = env.with_local_frame(8, |env| -> jni::errors::Result<i32> {
            let juri = env.new_string(uri)?;
            env.call_method(
                &self.callbacks,
                "openFd",
                "(Ljava/lang/String;)I",
                &[JValue::Object(&juri)],
            )?
            .i()
        });
        clear_exception(&mut env);
        match result {
            Ok(fd) => fd_to_file(fd),
            Err(e) => Err(HostError::Io(e.to_string())),
        }
    }

    fn emit(&self, json: &str) {
        let Ok(mut env) = self.vm.attach_current_thread_permanently() else {
            return;
        };
        let _ = env.with_local_frame(8, |env| -> jni::errors::Result<()> {
            let s = env.new_string(json)?;
            env.call_method(
                &self.callbacks,
                "onEvent",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&s)],
            )?;
            Ok(())
        });
        clear_exception(&mut env);
    }

    fn log(&self, level: log::Level, msg: &str) {
        log::log!(level, "{msg}");
    }
}

#[cfg(target_os = "android")]
fn init_android_logger() {
    use android_logger::{AndroidLogger, Config};
    let cfg = Config::default()
        .with_max_level(log::LevelFilter::Trace)
        .with_tag("AudioID");
    audioid_core::logging::set_forward(Box::new(AndroidLogger::new(cfg)));
}

#[cfg(not(target_os = "android"))]
fn init_android_logger() {}

// ---------------------------------------------------------------------- natives

extern "system" fn n_init(
    mut env: JNIEnv,
    _this: JObject,
    config_json: JString,
    host: JObject,
) -> jint {
    catch_unwind(AssertUnwindSafe(|| -> jint {
        let Ok(cfg_text) = env.get_string(&config_json).map(String::from) else {
            return 1;
        };
        let Ok(cfg) = serde_json::from_str::<EngineConfig>(&cfg_text) else {
            return 1;
        };
        let (Ok(vm), Ok(callbacks)) = (env.get_java_vm(), env.new_global_ref(&host)) else {
            return 2;
        };
        init_android_logger();
        match Engine::new(cfg, Arc::new(AndroidHost { vm, callbacks })) {
            Ok(e) => {
                *ENGINE.write() = Some(Arc::new(e));
                0
            }
            Err(e) => {
                log::error!("engine init failed: {e}");
                3
            }
        }
    }))
    .unwrap_or(4)
}

extern "system" fn n_call(mut env: JNIEnv, _this: JObject, request: JString) -> jstring {
    let out = catch_unwind(AssertUnwindSafe(|| -> String {
        let Ok(req) = env.get_string(&request).map(String::from) else {
            return error_json("E_BAD_REQUEST", "request is not valid UTF-8");
        };
        match engine() {
            Some(e) => e.call(&req),
            None => error_json("E_STATE", "engine is not initialised"),
        }
    }))
    .unwrap_or_else(|_| error_json("E_NATIVE_PANIC", "panic in nCall"));
    env.new_string(out)
        .map_or(std::ptr::null_mut(), |s| s.into_raw())
}

extern "system" fn n_push(
    env: JNIEnv,
    _this: JObject,
    pcm: JShortArray,
    len: jint,
    mono_ms: jlong,
) -> jint {
    catch_unwind(AssertUnwindSafe(|| -> jint {
        let Some(e) = engine() else { return 0 };
        let total = len.max(0) as usize;
        let mut buf = [0i16; CHUNK];
        let (mut offset, mut directive) = (0usize, 0);
        while offset < total {
            let n = (total - offset).min(CHUNK);
            if env
                .get_short_array_region(&pcm, offset as i32, &mut buf[..n])
                .is_err()
            {
                break;
            }
            let d = e.push_audio(&buf[..n], mono_ms);
            if d != 0 {
                directive = d;
                if d == 3 {
                    break;
                }
            }
            offset += n;
        }
        directive
    }))
    .unwrap_or(0)
}

extern "system" fn n_tick(_env: JNIEnv, _this: JObject, mono_ms: jlong) -> jint {
    catch_unwind(AssertUnwindSafe(|| engine().map_or(0, |e| e.tick(mono_ms)))).unwrap_or(0)
}

extern "system" fn n_shutdown(_env: JNIEnv, _this: JObject) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let taken = ENGINE.write().take();
        if let Some(e) = taken {
            e.shutdown();
        }
    }));
}

#[no_mangle]
pub extern "system" fn JNI_OnLoad(vm: JavaVM, _reserved: *mut c_void) -> jint {
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<(), jni::errors::Error> {
        let mut env = vm.get_env()?;
        let class = env.find_class(native_class())?;
        let host_sig = format!("(Ljava/lang/String;L{};)I", host_class());
        let methods = [
            NativeMethod {
                name: "nInit".into(),
                sig: host_sig.into(),
                fn_ptr: n_init as *mut c_void,
            },
            NativeMethod {
                name: "nCall".into(),
                sig: "(Ljava/lang/String;)Ljava/lang/String;".into(),
                fn_ptr: n_call as *mut c_void,
            },
            NativeMethod {
                name: "nPush".into(),
                sig: "([SIJ)I".into(),
                fn_ptr: n_push as *mut c_void,
            },
            NativeMethod {
                name: "nTick".into(),
                sig: "(J)I".into(),
                fn_ptr: n_tick as *mut c_void,
            },
            NativeMethod {
                name: "nShutdown".into(),
                sig: "()V".into(),
                fn_ptr: n_shutdown as *mut c_void,
            },
        ];
        env.register_native_methods(&class, &methods)
    }));
    match result {
        Ok(Ok(())) => JNI_VERSION_1_6,
        _ => JNI_ERR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_fd_codes_map_to_host_errors() {
        assert!(matches!(fd_to_file(-1), Err(HostError::NotFound)));
        assert!(matches!(fd_to_file(-2), Err(HostError::PermissionDenied)));
        assert!(matches!(fd_to_file(-3), Err(HostError::Io(_))));
        assert!(matches!(fd_to_file(-99), Err(HostError::Io(_))));
    }

    #[test]
    fn error_envelope_is_the_contract_shape() {
        let v: serde_json::Value = serde_json::from_str(&error_json("E_STATE", "x")).unwrap();
        assert_eq!((v["v"].as_i64(), v["ok"].as_bool()), (Some(1), Some(false)));
        assert!(v["id"].is_null());
        assert_eq!(v["error"]["code"], "E_STATE");
        assert_eq!(v["error"]["retryable"], true);
        assert!(error_json("E_BAD_REQUEST", "x").contains(r#""retryable":false"#));
    }

    #[test]
    fn host_class_follows_the_native_class_package() {
        assert!(host_class().ends_with("/HostCallbacks"));
        assert!(native_class().ends_with("NativeCore"));
    }
}
