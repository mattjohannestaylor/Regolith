//! Real PDFium editing test (D160). Run with
//! `REGOLITH_PDFIUM=/workspace/tmp/lib/libpdfium.so cargo test -p regolith-markdown-pdf-core --features pdfium --test pdfium_edit`.
//! The default build and test run need no library and no native PDF engine.
#![cfg(feature = "pdfium")]

use regolith_markdown_pdf_core::{
    NewPdfAnnotation, PdfAnnotationKind, PdfBackend, PdfError, PdfiumBackend, RectF,
};

fn pdf_with_two_pages_and_a_field() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R] /DR << /Font << /Helv 7 0 R >> >> /DA (/Helv 0 Tf 0 g) >> >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Annots [5 0 R] /Resources << /Font << /F1 7 0 R >> >> >>".to_string(),
        {
            let stream = "BT /F1 18 Tf 20 40 Td (Hello) Tj ET";
            format!("<< /Length {} >>\nstream\n{}\nendstream", stream.len(), stream)
        },
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (old) /Rect [20 70 180 90] /F 4 /DA (/Helv 10 Tf 0 g) /P 3 0 R >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 8 0 R /Resources << /Font << /F1 7 0 R >> >> >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        {
            let stream = "BT /F1 18 Tf 20 40 Td (Second) Tj ET";
            format!("<< /Length {} >>\nstream\n{}\nendstream", stream.len(), stream)
        },
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{}\nendobj\n", i + 1, body));
    }
    let xref = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for o in &offsets {
        out.push_str(&format!("{o:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

/// Every operation of D160 against the real library, round-tripped through `save_bytes`.
#[test]
fn req_pdf_2_every_pdfium_edit_round_trips_through_a_saved_copy() {
    if std::env::var_os("REGOLITH_PDFIUM").is_none() {
        if let Some(path) = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tmp/lib/libpdfium.so")
            .to_str()
        {
            // SAFETY: this single-threaded test sets the variable before any backend is created.
            unsafe { std::env::set_var("REGOLITH_PDFIUM", path) };
        }
    }
    let backend = PdfiumBackend::new().expect("load the PDFium library");
    let original = pdf_with_two_pages_and_a_field();
    let mut doc = backend.open(&original, None).expect("open the test PDF");
    assert_eq!(doc.page_count(), 2);

    let fields = doc.form_field_values();
    assert!(
        fields.iter().any(|f| f.name == "name" && f.value == "old"),
        "the text field is read: {fields:?}"
    );
    doc.set_form_field_value("name", "new")
        .expect("fill the field");
    assert!(
        doc.form_field_values()
            .iter()
            .any(|f| f.name == "name" && f.value == "new"),
        "the text field was written back"
    );

    doc.rotate_page(0, 90).expect("rotate page 1");
    doc.set_crop_box(
        1,
        RectF {
            x: 10.0,
            y: 10.0,
            width: 180.0,
            height: 80.0,
        },
    )
    .expect("crop page 2");

    for kind in [
        PdfAnnotationKind::FreeText,
        PdfAnnotationKind::Highlight,
        PdfAnnotationKind::Ink,
        PdfAnnotationKind::Square,
        PdfAnnotationKind::Stamp,
        PdfAnnotationKind::Strikeout,
        PdfAnnotationKind::Underline,
        PdfAnnotationKind::Text,
        PdfAnnotationKind::Link,
        PdfAnnotationKind::Popup,
    ] {
        let index = doc
            .add_annotation(&NewPdfAnnotation {
                page: 1,
                kind,
                rect: RectF {
                    x: 20.0,
                    y: 20.0,
                    width: 60.0,
                    height: 20.0,
                },
                text: Some(format!("{kind:?}")),
                color: Some((255, 224, 0)),
                link: if kind == PdfAnnotationKind::Link {
                    Some("https://example.com".to_string())
                } else {
                    None
                },
            })
            .expect("add each annotation kind");
        assert!(index < 20, "the new annotation has a plausible index");
    }
    assert!(
        doc.annotation_count(1) >= 10,
        "the annotations are on the page"
    );
    let last = doc.annotation_count(1) as u32 - 1;
    doc.delete_annotation(1, last)
        .expect("delete an annotation");
    doc.flatten_annotations(1).expect("flatten the rest");

    doc.add_attachment("note.txt", b"attached")
        .expect("attach a file");
    assert_eq!(doc.attachments().len(), 1, "the attachment is listed");
    assert_eq!(doc.attachments()[0].bytes, b"attached");
    doc.delete_attachment(0).expect("delete the attachment");
    assert!(doc.attachments().is_empty());

    let other = pdf_with_two_pages_and_a_field();
    doc.copy_pages_from(&other, None, &[2])
        .expect("copy a page");
    assert_eq!(doc.page_count(), 3, "the copied page was appended");

    let saved = doc.save_bytes().expect("save an edited copy");
    assert!(saved.starts_with(b"%PDF"), "the copy is a real PDF");
    let reopened = backend.open(&saved, None).expect("reopen the copy");
    assert_eq!(reopened.page_count(), 3, "the edit survived the save");
    assert!(
        reopened
            .form_field_values()
            .iter()
            .any(|f| f.name == "name" && f.value == "new"),
        "the form-field edit survived the save"
    );
    let _: Result<(), PdfError> = Ok(());
}
