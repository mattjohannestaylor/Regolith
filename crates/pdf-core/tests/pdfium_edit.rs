//! Real PDFium editing test (D160). Run with
//! `REGOLITH_PDFIUM=/workspace/tmp/lib/libpdfium.so cargo test -p regolith-markdown-pdf-core --features pdfium --test pdfium_edit`.
//! The default build and test run need no library and no native PDF engine.
#![cfg(feature = "pdfium")]

mod common;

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

/// The box of a found word covers the word's ink and nothing of its neighbours.
#[test]
fn req_pdf_1_a_found_word_is_marked_where_it_is_drawn() {
    common::require();
    let backend = PdfiumBackend::new().expect("load the PDFium library");
    let bytes = include_bytes!("../../../test_vaults/test_vault_primary/attachments/sample.pdf");
    let doc = backend.open(bytes, None).expect("open the sample PDF");
    let runs = doc.text_layer(0).expect("text layer");
    let zoom = 4.0;
    let image = doc.render(0, zoom).expect("draw");
    let ink = |x: f32| {
        let x = (x * zoom) as u32;
        (0..image.height).any(|y| {
            let at = ((y * image.width + x) * 4) as usize;
            image.rgba[at] < 128
        })
    };
    let found = regolith_markdown_pdf_core::find_in_text_layer(&runs, "test");
    assert_eq!(found.len(), 1, "{runs:?}");
    let rects = regolith_markdown_pdf_core::selection_rects(&runs, found[0].clone());
    let (left, right) = (rects[0].x, rects[0].x + rects[0].width);
    let columns: Vec<f32> = (0..((right - left) * zoom) as u32)
        .map(|i| left + i as f32 / zoom)
        .filter(|x| ink(*x))
        .collect();
    let (first, last) = (columns[0], columns[columns.len() - 1]);
    assert!(first - left < 1.5, "starts at {left}, ink at {first}");
    assert!(right - last < 1.5, "ends at {right}, ink to {last}");
    assert!(!ink(left - 1.0) && !ink(right + 1.0), "touches a neighbour");
}

/// D160: every edit method takes a **1-based** page. Deleting page 2 must leave the first page's text, and
/// deleting page 1 must leave the second page's text. The two pages of the fixture have distinct text, so an
/// off-by-one cannot pass unnoticed.
#[test]
fn req_pdf_3_edit_pages_are_one_based() {
    common::require();
    let backend = PdfiumBackend::new().expect("load the PDFium library");
    let original = pdf_with_two_pages_and_a_field();

    let mut doc = backend.open(&original, None).expect("open the test PDF");
    doc.delete_page(2).expect("delete page 2, not page 1");
    assert_eq!(doc.page_count(), 1, "one page is left");
    let text = doc
        .text_layer(0)
        .expect("text of the remaining page")
        .iter()
        .map(|run| run.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(text.contains("Hello"), "page 1 survived: {text:?}");
    assert!(!text.contains("Second"), "page 2 was deleted: {text:?}");

    let mut doc = backend
        .open(&original, None)
        .expect("open the test PDF again");
    doc.delete_page(1).expect("delete page 1, not page 2");
    let text = doc
        .text_layer(0)
        .expect("text of the remaining page")
        .iter()
        .map(|run| run.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(text.contains("Second"), "page 2 survived: {text:?}");
    assert!(!text.contains("Hello"), "page 1 was deleted: {text:?}");
}

/// D180 audit: index 0 is a valid annotation index. A page with exactly one annotation must be able to
/// lose it; the window previously treated `count - 1 == 0` as "nothing to delete".
#[test]
fn req_pdf_4_the_only_annotation_can_be_deleted() {
    common::require();
    let backend = PdfiumBackend::new().expect("load the PDFium library");
    let mut doc = backend
        .open(&pdf_with_two_pages_and_a_field(), None)
        .expect("open the test PDF");
    let index = doc
        .add_annotation(&NewPdfAnnotation {
            page: 2,
            kind: PdfAnnotationKind::FreeText,
            rect: RectF {
                x: 20.0,
                y: 20.0,
                width: 60.0,
                height: 20.0,
            },
            text: Some("only one".to_string()),
            color: None,
            link: None,
        })
        .expect("add one annotation");
    assert_eq!(index, 0, "the first annotation has index 0");
    assert_eq!(
        doc.annotation_count(2),
        1,
        "there is exactly one annotation"
    );
    doc.delete_annotation(2, index)
        .expect("delete annotation 0 of a page with one annotation");
    assert_eq!(doc.annotation_count(2), 0, "the page is now empty");
}

/// Every operation of D160 against the real library, round-tripped through `save_bytes`.
#[test]
fn req_pdf_2_every_pdfium_edit_round_trips_through_a_saved_copy() {
    common::require();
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

    doc.rotate_page(1, 90).expect("rotate page 1");
    doc.set_crop_box(
        2,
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
                page: 2,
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
        doc.annotation_count(2) >= 10,
        "the annotations are on the page"
    );
    let last = doc.annotation_count(2) as u32 - 1;
    doc.delete_annotation(2, last)
        .expect("delete an annotation");
    doc.flatten_annotations(2).expect("flatten the rest");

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
