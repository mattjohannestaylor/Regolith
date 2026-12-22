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
    static SET: std::sync::Once = std::sync::Once::new();
    // SAFETY: changing the environment while another thread reads it is not sound. `call_once` lets one test
    // change it and holds every other test here until that is done; only after it does any of them load PDFium,
    // whose C code is what could read the environment without a lock.
    SET.call_once(|| unsafe { std::env::set_var("REGOLITH_PDFIUM", &path) });
}
