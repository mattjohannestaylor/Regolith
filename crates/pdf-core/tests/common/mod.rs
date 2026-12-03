//! Shared PDFium discovery for integration tests. The runtime loader in `src/pdfium_backend.rs`
//! already searches the executable folder, the current folder and the system path; this only makes
//! the test process find the container's downloaded library without every test repeating a wrong
//! `../../tmp` path.

use std::path::{Path, PathBuf};

/// The first library the tests can see, or `None`.
pub fn library() -> Option<PathBuf> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = manifest.parent()?.parent()?;
    let candidates = [
        std::env::var_os("REGOLITH_PDFIUM").map(PathBuf::from),
        Some(repo.join("libpdfium.so")),
        Some(repo.join("target/debug/libpdfium.so")),
        Some(repo.join("../tmp/lib/libpdfium.so")),
        Some(PathBuf::from("./libpdfium.so")),
    ];
    candidates.into_iter().flatten().find(|path| path.is_file())
}

/// Make the library visible to the backend, or panic with the search list and the fix.
pub fn require() {
    if std::env::var_os("REGOLITH_PDFIUM").is_some() {
        return;
    }
    let Some(path) = library() else {
        panic!(
            "PDFium is required for this test but libpdfium.so was not found. Set \
             REGOLITH_PDFIUM, put it in the repository root or target/debug/, or in ../tmp/lib/."
        );
    };
    // SAFETY: the PDFium library is loaded lazily on the first backend; this sets the same value
    // for every test in this process before any of them creates one. A data race here would only
    // write the same path twice, and the environment API requires the unsafe block since Rust 2024.
    unsafe { std::env::set_var("REGOLITH_PDFIUM", &path) };
}
