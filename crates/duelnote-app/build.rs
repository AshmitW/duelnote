//! Windows: embeds the app icon as icon resource 1, which is where GPUI
//! looks for the window's title bar and taskbar icon.
//!
//! macOS: onnxruntime's CoreML code checks the system version at run time
//! through `__isPlatformVersionAtLeast`, which lives in clang's runtime
//! library. Rust doesn't link that library, so it is added here.

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("windows") => windows_icon(),
        Ok("macos") => macos_runtime(),
        _ => {}
    }
}

#[cfg(windows)]
fn windows_icon() {
    let icon =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/duelnote.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let mut res = winresource::WindowsResource::new();
    res.set_icon_with_id(&icon.to_string_lossy(), "1");
    if let Err(e) = res.compile() {
        panic!("couldn't embed the Windows icon: {e}");
    }
}

/// Windows programs are only built on Windows, where the resource compiler is.
#[cfg(not(windows))]
fn windows_icon() {
    println!("cargo:warning=building for Windows from another system: no app icon embedded");
}

fn macos_runtime() {
    let Ok(out) = Command::new("clang").arg("--print-resource-dir").output() else {
        println!("cargo:warning=clang not found; the macOS link may fail");
        return;
    };
    let dir = String::from_utf8_lossy(&out.stdout).trim().to_string();
    println!("cargo:rustc-link-search=native={dir}/lib/darwin");
    println!("cargo:rustc-link-lib=static=clang_rt.osx");
}
