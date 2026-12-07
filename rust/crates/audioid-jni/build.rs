//! Lets the package be renamed without touching symbol names (02 §14): the JNI classes are
//! registered by name at runtime and the names can be overridden when building.
//!
//!   AUDIOID_NATIVE_CLASS=org/acme/app/nativebridge/NativeCore  cargo build ...
//!   AUDIOID_HOST_CLASS=org/acme/app/nativebridge/HostCallbacks  (optional; defaults to the
//!                                  `HostCallbacks` class in the same package as NativeCore)

fn main() {
    println!("cargo:rerun-if-env-changed=AUDIOID_NATIVE_CLASS");
    println!("cargo:rerun-if-env-changed=AUDIOID_HOST_CLASS");
}
