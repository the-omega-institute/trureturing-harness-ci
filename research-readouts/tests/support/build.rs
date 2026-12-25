use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    // Build for the test's target, including when the build host differs.
    println!("cargo::rerun-if-changed=gh.rs");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("gh");
    let status = Command::new(env::var_os("RUSTC").unwrap())
        .args(["--edition=2024", "--target"])
        .arg(env::var_os("TARGET").unwrap())
        .args(["gh.rs", "-o"])
        .arg(output)
        .status()
        .expect("compile the test-only gh substitute");
    assert!(status.success(), "building gh failed with {status}");
}
