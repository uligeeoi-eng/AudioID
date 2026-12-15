#!/usr/bin/env python3
"""Inspects a built APK: ABI set, ELF headers and segments, zip alignment, JNI contract, signature.

Usage: tools/verify_apk.py APK --signing {unsigned,signed} [--report FILE]
                           [--version-code N] [--version-name X.Y.Z] [--cert-sha256 HEX]
                           [--size-budget FILE]
--version-name: the APK must carry exactly this versionName (the version chosen for the build).
--version-code: the APK must carry exactly this versionCode (CI passes the run number, so every build is
                newer than the previous one and installs over it).
--cert-sha256:  the APK must be signed by this certificate (SHA-256, hex). A different key cannot update
                the installed app, so a mismatch fails the build instead of shipping an APK that cannot update.
--size-budget:  JSON with the largest allowed `apk_bytes` and `libaudioid_jni.so` (BL-02), by default
                `size-budget.json` next to this script. Raise the numbers in a commit of their own, with the reason.
Needs ANDROID_HOME, NDK_VERSION and BUILD_TOOLS_VERSION. Exit code 1 if any check fails.
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ABI = "arm64-v8a"
JNI_LIB = f"lib/{ABI}/libaudioid_jni.so"
MIN_ALIGN = 0x4000  # 16 KB pages
SYSTEM_LIBS = {"libc.so", "libm.so", "libdl.so", "liblog.so", "libandroid.so", "libz.so"}
PKG = "com/audioid/app/nativebridge"
# The same table as `JNI_OnLoad` in rust/crates/audioid-jni/src/lib.rs.
NATIVE_METHODS = {
    "nInit": f"(Ljava/lang/String;L{PKG}/HostCallbacks;)I",
    "nCall": "(Ljava/lang/String;)Ljava/lang/String;",
    "nPush": "([SIJ)I",
    "nTick": "(J)I",
    "nShutdown": "()V",
}
HOST_METHODS = {"openFd": "(Ljava/lang/String;)I", "onEvent": "(Ljava/lang/String;)V"}


def load_size_budget(path):
    """`size-budget.json` -> {name: limit in bytes}."""
    return {k: int(v) for k, v in json.loads(Path(path).read_text(encoding="utf-8")).items()}


def check_sizes(budget, apk_bytes, jni_bytes):
    """Size checks for the APK and the Rust library: [(label, ok, detail)]. `jni_bytes` None = library missing."""
    limits = {"APK": ("apk_bytes", apk_bytes), "libaudioid_jni.so": ("libaudioid_jni.so", jni_bytes)}
    results = []
    for label, (key, size) in limits.items():
        limit = budget[key]
        if size is None:
            results.append((f"{label} size within budget", False, f"{label} not found, budget {limit} B"))
            continue
        left = limit - size
        detail = f"{size} B of {limit} B, {left} B left" if left >= 0 else f"{size} B is over the budget of {limit} B by {-left} B"
        results.append((f"{label} size within budget", left >= 0, detail))
    return results


def run(*cmd):
    p = subprocess.run([str(c) for c in cmd], capture_output=True, text=True, errors="replace")
    return p.returncode, p.stdout + p.stderr


def dex_methods(dump):
    """`dexdump` text -> {class descriptor: {method name: (type, access flags text)}}."""
    classes, cls, name, sig = {}, None, None, None
    for line in dump.splitlines():
        if m := re.search(r"Class descriptor\s*:\s*'(.+)'", line):
            cls = m.group(1)
            classes.setdefault(cls, {})
        elif m := re.match(r"\s+name\s*:\s*'(.+)'", line):
            name, sig = m.group(1), None
        elif m := re.match(r"\s+type\s*:\s*'(.+)'", line):
            sig = m.group(1)
        elif (m := re.match(r"\s+access\s*:\s*0x\w+ \((.*)\)", line)) and cls and name and sig:
            if sig.startswith("("):
                classes[cls][name] = (sig, m.group(1))
            name = sig = None
    return classes


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("apk", type=Path)
    ap.add_argument("--signing", choices=["unsigned", "signed"], required=True)
    ap.add_argument("--report", type=Path)
    ap.add_argument("--version-code", type=int)
    ap.add_argument("--version-name")
    ap.add_argument("--cert-sha256")
    ap.add_argument("--size-budget", type=Path, default=Path(__file__).resolve().parent / "size-budget.json")
    args = ap.parse_args()

    sdk = Path(os.environ["ANDROID_HOME"])
    tools = sdk / "build-tools" / os.environ["BUILD_TOOLS_VERSION"]
    llvm = sdk / "ndk" / os.environ["NDK_VERSION"] / "toolchains/llvm/prebuilt/linux-x86_64/bin"
    results, notes = [], []

    def check(label, ok, detail=""):
        results.append((label, bool(ok), detail))

    apk = args.apk
    check("APK exists and is not empty", apk.is_file() and apk.stat().st_size > 0)
    if not results[-1][1]:
        return finish(args, results, notes)
    data = apk.read_bytes()
    notes.append(f"File: `{apk.name}`, {len(data)} bytes ({len(data) / 1048576:.2f} MiB)")
    notes.append(f"SHA-256: `{hashlib.sha256(data).hexdigest()}`")

    with zipfile.ZipFile(apk) as z, tempfile.TemporaryDirectory() as tmp:
        check("ZIP integrity", z.testzip() is None)

        code, badging = run(tools / "aapt2", "dump", "badging", apk)
        check("Package is readable (aapt2)", code == 0 and "name='com.audioid.app'" in badging)
        vcode = re.search(r"versionCode='(\d+)'", badging)
        vname = re.search(r"versionName='([^']*)'", badging)
        notes.append(f"versionCode: {vcode[1] if vcode else '?'}, versionName: {vname[1] if vname else '?'}")
        if args.version_name is not None:
            check(f"versionName is {args.version_name}", vname and vname[1] == args.version_name,
                  f"found {vname and vname[1]}")
        if args.version_code is not None:
            check(f"versionCode is {args.version_code} (newer than every earlier build)",
                  vcode and int(vcode[1]) == args.version_code, f"found {vcode and vcode[1]}")
        min_sdk = re.search(r"^(?:sdkVersion|minSdkVersion):'(\d+)'", badging, re.M)
        target = re.search(r"^targetSdkVersion:'(\d+)'", badging, re.M)
        check("minSdk 28, targetSdk 36", min_sdk and target and (min_sdk[1], target[1]) == ("28", "36"),
              f"min={min_sdk and min_sdk[1]} target={target and target[1]}")
        native = re.search(r"^native-code:(.*)$", badging, re.M)
        abis = re.findall(r"'([^']+)'", native[1]) if native else []
        check(f"aapt2 native-code is only {ABI}", abis == [ABI], str(abis))
        check("No INTERNET permission", "android.permission.INTERNET" not in badging)

        libs = [i for i in z.infolist() if i.filename.startswith("lib/") and not i.is_dir()]
        names = [i.filename for i in libs]
        check(f"Native files only under lib/{ABI}/", names and all(n.startswith(f"lib/{ABI}/") for n in names),
              ", ".join(names))
        check(f"{JNI_LIB} present", JNI_LIB in names)
        jni_info = next((i for i in libs if i.filename == JNI_LIB), None)
        for label, ok, detail in check_sizes(load_size_budget(args.size_budget), len(data),
                                             jni_info.file_size if jni_info else None):
            check(label, ok, detail)
        check("Native libraries stored uncompressed",
              all(i.compress_type == zipfile.ZIP_STORED for i in libs))

        bundled = {Path(n).name for n in names}
        for info in libs:
            so = Path(z.extract(info, tmp))
            short = so.name
            _, header = run(llvm / "llvm-readelf", "-h", so)
            check(f"{short}: ELF64 AArch64", re.search(r"Class:\s+ELF64", header)
                  and re.search(r"Machine:\s+AArch64", header))
            _, segments = run(llvm / "llvm-readelf", "-lW", so)
            aligns = [int(l.split()[-1], 16) for l in segments.splitlines() if l.split()[:1] == ["LOAD"]]
            check(f"{short}: LOAD segments aligned to 16 KB", aligns and min(aligns) >= MIN_ALIGN,
                  " ".join(hex(a) for a in aligns))
            _, dynamic = run(llvm / "llvm-readelf", "-d", so)
            needed = set(re.findall(r"\(NEEDED\).*\[(.+?)\]", dynamic))
            check(f"{short}: all NEEDED libraries available", needed <= SYSTEM_LIBS | bundled,
                  ", ".join(sorted(needed)))

        if JNI_LIB in names:
            so = Path(tmp) / JNI_LIB
            _, sections = run(llvm / "llvm-readelf", "-S", so)
            check("libaudioid_jni.so is stripped in the APK", ".symtab" not in sections and ".debug_" not in sections)
            _, symbols = run(llvm / "llvm-nm", "-D", "--defined-only", so)
            check("libaudioid_jni.so exports JNI_OnLoad", re.search(r"\sT JNI_OnLoad$", symbols, re.M))
            blob = so.read_bytes()
            # `JNI_OnLoad` composes the nInit signature at run time from the class name, so only its parts are
            # in the binary. The full signature is checked on the Kotlin side (DEX) below.
            wanted = [*NATIVE_METHODS, *HOST_METHODS, *HOST_METHODS.values()]
            wanted += [sig for name, sig in NATIVE_METHODS.items() if name != "nInit"]
            wanted += [f"{PKG}/NativeCore", "/HostCallbacks", "(Ljava/lang/String;L"]
            absent = [s for s in wanted if s.encode() not in blob]
            check("Rust library carries the JNI names and signatures", not absent, ", ".join(absent))

        classes, dexdump_ok = {}, True
        for n in z.namelist():
            if re.fullmatch(r"classes\d*\.dex", n):
                code, out = run(tools / "dexdump", z.extract(n, tmp))
                dexdump_ok &= code == 0
                classes.update(dex_methods(out))
        check("DEX is readable", dexdump_ok and classes)
        native_core = classes.get(f"L{PKG}/NativeCore;", {})
        bad = [m for m, s in NATIVE_METHODS.items()
               if native_core.get(m, ("", ""))[0] != s or "NATIVE" not in native_core.get(m, ("", ""))[1]]
        check("Kotlin NativeCore native methods match Rust (after R8)", not bad, ", ".join(bad))
        host = classes.get(f"L{PKG}/HostCallbacks;", {})
        bad = [m for m, s in HOST_METHODS.items() if host.get(m, ("", ""))[0] != s]
        check("HostCallbacks up-calls kept (after R8)", not bad, ", ".join(bad))
        check("No debug-only fake core in release", not any(c.startswith("Lcom/audioid/app/fake/") for c in classes))

    code, out = run(tools / "zipalign", "-c", "-P", "16", "-v", "4", apk)
    check("zipalign -c -P 16 4", code == 0, "" if code == 0 else out[-600:])

    code, out = run(tools / "apksigner", "verify", "--verbose", "--print-certs", apk)
    if args.signing == "signed":
        check("apksigner verify", code == 0, "" if code == 0 else out[-600:])
        check("Not signed with the Android debug certificate", "CN=Android Debug" not in out)
        if args.cert_sha256:
            found = re.findall(r"certificate SHA-256 digest:\s*([0-9a-fA-F]+)", out)
            check("Signed by the production key (updates install over the previous build)",
                  found and all(f.lower() == args.cert_sha256.strip().lower() for f in found),
                  f"found {', '.join(found) or 'none'}")
        notes.extend(l.strip() for l in out.splitlines()
                     if re.search(r"certificate DN|certificate SHA-256|^Verified using", l) and "false" not in l)
    else:
        check("APK is unsigned, as expected without a release key", code != 0)
        notes.append("**The APK is NOT signed** and cannot be installed until it is signed.")
    return finish(args, results, notes)


def finish(args, results, notes):
    lines = [f"### APK verification: {args.apk.name}", ""] + [f"- {n}" for n in notes] + [""]
    lines += ["| Check | Result | Detail |", "|---|---|---|"]
    lines += [f"| {l} | {'PASS' if ok else 'FAIL'} | {d.replace(chr(10), ' ').replace('|', '/')} |"
              for l, ok, d in results]
    text = "\n".join(lines) + "\n"
    print(text)
    if args.report:
        args.report.write_text(text)
    failed = [l for l, ok, _ in results if not ok]
    # Also publish as an annotation so the result is visible on the run page without opening logs.
    level = "error" if failed else "notice"
    body = "\n".join(notes + [f"{'PASS' if ok else 'FAIL'} {l}" + (f" [{d}]" if d else "") for l, ok, d in results])
    body = body.replace("%", "%25").replace("\r", "").replace("\n", "%0A")
    print(f"::{level} title=APK verification ({args.apk.name})::{body}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
