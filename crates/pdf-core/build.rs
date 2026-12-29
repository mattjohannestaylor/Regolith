//! Compile-time discovery of the native PDFium library (D120, D159).
//!
//! `pdfium-render` is the Rust binding; `libpdfium.so` on Linux and `pdfium.dll` on Windows are
//! native runtime dependencies that a package may install beside the binary *after* the build. A
//! hard failure here would therefore break valid packaging, so this script warns by default and
//! only fails when `REGOLITH_REQUIRE_PDFIUM=1` is set (the release/verification gate does that).
//! The runtime loader in `src/pdfium_backend.rs` remains authoritative: it also checks the
//! executable's folder and its `Bin` payload folder, and reports a clear broken-PDF error when
//! absent.

use std::path::{Path, PathBuf};

fn target_library_name() -> &'static str {
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("windows") => "pdfium.dll",
        _ => "libpdfium.so",
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=REGOLITH_PDFIUM");
    println!("cargo:rerun-if-env-changed=REGOLITH_REQUIRE_PDFIUM");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_PDFIUM").is_none() {
        return;
    }
    let library_name = target_library_name();
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let repo = manifest
        .parent()
        .and_then(Path::parent)
        .expect("the crate lives in crates/pdf-core");
    let candidates = [
        std::env::var_os("REGOLITH_PDFIUM").map(PathBuf::from),
        Some(repo.join(library_name)),
        Some(repo.join("Bin").join(library_name)),
        Some(repo.join("target/debug").join(library_name)),
        Some(repo.join("target/release").join(library_name)),
        Some(repo.join("../tmp/lib").join(library_name)),
        Some(manifest.join(library_name)),
    ];
    let found = candidates.into_iter().flatten().find(|path| path.is_file());
    if found.is_some() {
        return;
    }
    let message = format!(
        "PDFium ({library_name}) was not found at build time. The PDF code will still compile; \
         at run time it looks in the executable's Bin folder, beside the executable, or at \
         REGOLITH_PDFIUM. Set REGOLITH_PDFIUM or put {library_name} in the repository root, Bin/, \
         target/debug/, target/release/, or ../tmp/lib/."
    );
    if std::env::var_os("REGOLITH_REQUIRE_PDFIUM").as_deref() == Some(std::ffi::OsStr::new("1")) {
        panic!("{message}");
    }
    println!("cargo:warning={message}");
}
