//! Debian can keep the linker name in CPython's multiarch config directory
//! even though the shared object itself resides in LIBDIR.
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let config = pyo3_build_config::get();
    let (Some(dir), Some(name)) = (config.lib_dir(), config.lib_name()) else {
        return;
    };
    let lib = Path::new(dir);
    let (Some(parent), Some(triplet)) = (lib.parent(), lib.file_name()) else {
        return;
    };
    let linker = format!("lib{name}.so");
    if lib.join(&linker).exists() {
        return;
    }
    let config_dir = parent.join(name).join(format!(
        "config-{}-{}",
        config.version(),
        triplet.to_string_lossy()
    ));
    if config_dir.join(&linker).is_file() {
        println!("cargo:rustc-link-search=native={}", config_dir.display());
    }
}
