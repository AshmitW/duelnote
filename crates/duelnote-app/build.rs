//! macOS: onnxruntime's CoreML code checks the system version at run time
//! through `__isPlatformVersionAtLeast`, which lives in clang's runtime
//! library. Rust doesn't link that library, so it is added here.

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let Ok(out) = Command::new("clang").arg("--print-resource-dir").output() else {
        println!("cargo:warning=clang not found; the macOS link may fail");
        return;
    };
    let dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
    println!("cargo:rustc-link-search=native={dir}/lib/darwin");
    println!("cargo:rustc-link-lib=static=clang_rt.osx");
}
