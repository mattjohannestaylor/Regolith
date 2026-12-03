//! Compile-time discovery of the native PDFium library (D120, D159).
//!
//! `pdfium-render` is the Rust binding; `libpdfium.so` itself is a native runtime dependency that a
//! package may install beside the binary *after* the build. A hard failure here would therefore
//! break valid packaging, so this script warns by default and only fails when
//! `REGOLITH_REQUIRE_PDFIUM=1` is set (the release/verification gate does that). The runtime loader
//! in `src/pdfium_backend.rs` remains authoritative: it also checks the executable's folder, the
//! current folder and the system library path, and reports a clear broken-PDF error when absent.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=REGOLITH_PDFIUM");
    println!("cargo:rerun-if-env-changed=REGOLITH_REQUIRE_PDFIUM");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_PDFIUM").is_none() {
        return;
    }
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let repo = manifest
        .parent()
        .and_then(Path::parent)
        .expect("the crate lives in crates/pdf-core");
    let candidates = [
        std::env::var_os("REGOLITH_PDFIUM").map(PathBuf::from),
        Some(repo.join("libpdfium.so")),
        Some(repo.join("target/debug/libpdfium.so")),
        Some(repo.join("target/release/libpdfium.so")),
        Some(repo.join("../tmp/lib/libpdfium.so")),
        Some(manifest.join("libpdfium.so")),
    ];
    let found = candidates.into_iter().flatten().find(|path| path.is_file());
    if found.is_some() {
        return;
    }
    let message = "PDFium (libpdfium.so) was not found at build time. The PDF code will still \
                   compile; at run time it looks next to the executable, in the current folder, \
                   on the system library path, or at REGOLITH_PDFIUM. Set REGOLITH_PDFIUM or put \
                   libpdfium.so in the repository root, target/debug/, target/release/, or ../tmp/lib/.";
    if std::env::var_os("REGOLITH_REQUIRE_PDFIUM").as_deref() == Some(std::ffi::OsStr::new("1")) {
        panic!("{message}");
    }
    println!("cargo:warning={message}");
}
