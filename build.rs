//! Builds faad2 2.11.2 (`third_party/faad2`, stock, GPL-2.0-or-later) into the
//! plugin for DAB+ audio (HE-AAC v2 with 960-sample frames). Not with
//! `DRM_SUPPORT`: that swaps in DRM's parametric stereo.

use std::path::PathBuf;

fn main() {
    let faad2 = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("third_party/faad2");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=third_party/faad2");
    let mut b = cc::Build::new();
    b.include(faad2.join("libfaad"))
        .include(faad2.join("include"))
        .define("HAVE_INTTYPES_H", "1")
        .define("HAVE_MEMCPY", "1")
        .define("HAVE_STRING_H", "1")
        .define("HAVE_STRINGS_H", "1")
        .define("HAVE_SYS_STAT_H", "1")
        .define("HAVE_SYS_TYPES_H", "1")
        .define("PACKAGE_VERSION", "\"2.11.2\"")
        .opt_level(2)
        .warnings(false);
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        b.define("HAVE_LRINTF", "1");
    }
    let mut src: Vec<PathBuf> = std::fs::read_dir(faad2.join("libfaad"))
        .expect("third_party/faad2/libfaad")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "c"))
        .collect();
    src.sort();
    b.files(src).compile("faad");
}
