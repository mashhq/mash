//! Native build inputs for ONNX Runtime and Windows ML.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=glibc_compat.c");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let libc = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os == "linux" && libc == "gnu" {
        // Whole-archive, because ONNX Runtime is linked after this crate and a
        // linker that reads archives in order would otherwise skip these.
        cc::Build::new()
            .file("glibc_compat.c")
            .link_lib_modifier("+whole-archive")
            .compile("mash_glibc_compat");
    }
    if os == "windows"
        && libc == "msvc"
        && std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64")
    {
        build_windows_ml_catalog();
    }
}

fn build_windows_ml_catalog() {
    println!("cargo:rerun-if-changed=windows_ml_catalog.c");
    let output = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo build directory"));
    let compiler = cc::Build::new().get_compiler();
    let mut command = compiler.to_command();
    if compiler.is_like_clang_cl() {
        command.arg("-fuse-ld=lld");
    }
    let status = command
        .args(["/nologo", "/O2", "/MT", "windows_ml_catalog.c"])
        .arg(format!(
            "/Fo{}",
            output.join("windows_ml_catalog.obj").display()
        ))
        .arg(format!(
            "/Fe{}",
            output.join("mash-winml-catalog.exe").display()
        ))
        .status()
        .expect("start the Windows ML catalog helper compiler");
    assert!(status.success(), "build the Windows ML catalog helper");
}
