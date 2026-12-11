//! The PDF annotation sidecar, as the window uses it (REQ-PDF-2, REQ-PDF-4, D14).
//!
//! `pdf-core` owns the annotation model and the JSON format; this module only connects that format
//! to a file next to the PDF in the vault. The PDF itself is never written. A person's highlight is
//! written atomically, so a crash cannot leave half a sidecar. Everything here is usable headless;
//! `window.rs` calls `load` when a PDF is opened and `save` after an edit.

use std::path::{Path, PathBuf};

use regolith_markdown_pdf_core::{
    Annotation, AnnotationKind, RectF, annotations_from_json, annotations_to_json,
    next_annotation_id, sidecar_path,
};
use regolith_markdown_vault_core::VaultPath;

/// The sidecar's absolute path for a PDF in a vault.
pub fn sidecar_in(root: &Path, pdf: &VaultPath) -> PathBuf {
    root.join(sidecar_path(pdf.as_str()))
}

/// Read the annotations of a PDF. A sidecar that is absent is an empty list; one that cannot be read
/// or parsed is an error with its reason, never a silent loss (REQ-PDF-4).
pub fn load(root: &Path, pdf: &VaultPath) -> Result<Vec<Annotation>, String> {
    let path = sidecar_in(root, pdf);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    annotations_from_json(&text).map_err(|e| format!("{}: {}", path.display(), e.reason()))
}

/// Write the annotations of a PDF back to its sidecar, creating it when needed. The file is written
/// to a temporary name and renamed, so a crash cannot leave a damaged sidecar.
pub fn save(root: &Path, pdf: &VaultPath, annotations: &[Annotation]) -> Result<(), String> {
    let path = sidecar_in(root, pdf);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension("annotations.json.tmp");
    std::fs::write(&tmp, annotations_to_json(annotations))
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

/// A highlight of selected text: one rectangle per line, with the text kept so a quote survives a
/// renderer change. The id is the next unused one, so links to earlier highlights keep working.
pub fn add_highlight(
    annotations: &mut Vec<Annotation>,
    page: u32,
    rects: Vec<RectF>,
    quote: String,
) -> Annotation {
    let annotation = Annotation {
        id: next_annotation_id(annotations),
        page,
        kind: AnnotationKind::TextHighlight { rects },
        color: "yellow".to_string(),
        note: None,
        quote: Some(quote),
    };
    annotations.push(annotation.clone());
    annotation
}

/// The rectangles of an annotation in points, whatever its kind.
pub fn annotation_rects(annotation: &Annotation) -> Vec<RectF> {
    match &annotation.kind {
        AnnotationKind::TextHighlight { rects } => rects.clone(),
        AnnotationKind::AreaHighlight { rect } => vec![*rect],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_testkit::tempdir::scratch_root;

    fn dir(name: &str) -> PathBuf {
        let path = scratch_root().join(format!(
            "regolith-annotations-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn a_missing_sidecar_is_an_empty_list() {
        let root = dir("missing");
        let pdf = VaultPath::new("notes/file.pdf").unwrap();
        assert!(load(&root, &pdf).unwrap().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_highlight_round_trips_through_the_sidecar() {
        let root = dir("roundtrip");
        let pdf = VaultPath::new("notes/file.pdf").unwrap();
        let mut annotations = Vec::new();
        let first = add_highlight(
            &mut annotations,
            2,
            vec![RectF {
                x: 1.0,
                y: 2.0,
                width: 30.0,
                height: 8.0,
            }],
            "hello".to_string(),
        );
        assert_eq!(first.id, "a1");
        let second = add_highlight(&mut annotations, 2, vec![], "again".to_string());
        assert_eq!(second.id, "a2");
        save(&root, &pdf, &annotations).unwrap();
        assert!(sidecar_in(&root, &pdf).is_file());
        let read = load(&root, &pdf).unwrap();
        assert_eq!(read, annotations);
        assert_eq!(annotation_rects(&read[0]).len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_damaged_sidecar_is_reported_not_silently_emptied() {
        let root = dir("damaged");
        let pdf = VaultPath::new("file.pdf").unwrap();
        let path = sidecar_in(&root, &pdf);
        std::fs::write(&path, "not json").unwrap();
        assert!(load(&root, &pdf).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_failed_save_leaves_the_old_sidecar_in_place() {
        let root = dir("failed-save");
        let pdf = VaultPath::new("file.pdf").unwrap();
        let path = sidecar_in(&root, &pdf);
        std::fs::write(&path, "original").unwrap();
        // A directory where the file should be makes the rename fail.
        let tmp = path.with_extension("annotations.json.tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(save(&root, &pdf, &[]).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        std::fs::remove_dir_all(root).unwrap();
    }
}
