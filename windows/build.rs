use std::env;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || !matches!(
            env::var("CARGO_CFG_TARGET_ARCH").as_deref(),
            Ok("x86" | "x86_64")
        )
    {
        return;
    }

    println!("cargo:rerun-if-changed=build.rs");
    for variable in ["NASM", "PATH", "OPENH264_NO_ASM"] {
        println!("cargo:rerun-if-env-changed={variable}");
    }

    assert!(
        env::var("OPENH264_NO_ASM").is_err(),
        "Unset OPENH264_NO_ASM. The Windows build requires OpenH264 assembly."
    );

    // An empty source list runs the same NASM discovery and version check as OpenH264.
    if let Err(error) = nasm_rs::Build::new().compile_objects() {
        panic!(
            "NASM is required for OpenH264 assembly. Install NASM and add it to PATH or set NASM to its executable. {error}"
        );
    }
}
