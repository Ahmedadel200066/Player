//! Point the linker at the API level AAudio lives in.
//!
//! AAudio arrived in Android 8 (API 26). cargo-apk links the app against API
//! 23, whose stub libraries do not include `libaaudio.so`, so the link fails
//! even though every phone this app runs on has it. Adding the API 26 stub
//! directory to the search path fixes the link without changing what the app
//! asks for at runtime.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=ANDROID_NDK_HOME");
    println!("cargo:rerun-if-env-changed=ANDROID_NDK_ROOT");

    let Ok(ndk) = std::env::var("ANDROID_NDK_HOME").or_else(|_| std::env::var("ANDROID_NDK_ROOT"))
    else {
        return;
    };

    let host = match std::env::var("HOST").unwrap_or_default().as_str() {
        h if h.contains("apple-darwin") => "darwin-x86_64",
        h if h.contains("windows") => "windows-x86_64",
        _ => "linux-x86_64",
    };
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let triple = match arch.as_str() {
        "aarch64" => "aarch64-linux-android",
        "arm" => "arm-linux-androideabi",
        "x86_64" => "x86_64-linux-android",
        "x86" => "i686-linux-android",
        other => {
            println!("cargo:warning=no Android triple for {other}");
            return;
        }
    };

    for api in ["26", "27", "28", "29", "30", "31", "32", "33", "34", "35"] {
        let path = PathBuf::from(&ndk)
            .join("toolchains/llvm/prebuilt")
            .join(host)
            .join("sysroot/usr/lib")
            .join(triple)
            .join(api);
        if path.exists() {
            println!("cargo:rustc-link-search=native={}", path.display());
            return;
        }
    }
    println!("cargo:warning=no Android API 26+ libraries found under {ndk}");
}
