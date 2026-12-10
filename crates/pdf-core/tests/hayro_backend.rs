//! The real PDF backend, run with `cargo test -p regolith-markdown-pdf-core --features hayro`.
//! Gated: the default build and test run need no renderer.
#![cfg(feature = "hayro")]

use regolith_markdown_pdf_core::{HayroBackend, PdfBackend, PdfError};

/// A one-page PDF with a text line, 200 by 100 points, written by hand (no PDF library needed).
fn tiny_pdf() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        {
            let stream = "BT /F1 18 Tf 20 40 Td (Hello) Tj ET";
            format!("<< /Length {} >>\nstream\n{}\nendstream", stream.len(), stream)
        },
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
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

#[test]
fn req_pdf_9_a_page_opens_reports_its_size_and_renders_at_the_requested_zoom() {
    let doc = HayroBackend.open(&tiny_pdf(), None).expect("opens");
    assert_eq!(doc.page_count(), 1);
    assert_eq!(doc.page_size(0), Some((200.0, 100.0)));
    assert_eq!(doc.page_size(1), None);
    let page = doc.render(0, 2.0).expect("renders");
    assert_eq!((page.width, page.height), (400, 200));
    assert_eq!(page.rgba.len(), 400 * 200 * 4);
    assert!(page.rgba.chunks(4).all(|px| px[3] == 255), "an opaque page");
    assert!(
        page.rgba.chunks(4).any(|px| px[0] < 128),
        "the text is drawn"
    );
}

#[test]
fn req_pdf_10_damaged_input_and_bad_requests_are_clear_errors() {
    assert!(matches!(
        HayroBackend.open(b"not a pdf", None),
        Err(PdfError::Damaged(_))
    ));
    let doc = HayroBackend.open(&tiny_pdf(), None).expect("opens");
    assert!(doc.render(5, 1.0).is_err());
    assert!(doc.render(0, 0.0).is_err());
    assert!(doc.render(0, 1.0e6).is_err());
    assert!(matches!(doc.text_layer(0), Err(PdfError::Unsupported(_))));
    assert!(doc.outline().is_empty() && doc.links(0).is_empty());
    // REQ-PDF-1: a password is only needed for an encrypted file; for this one it is ignored.
    assert!(HayroBackend.open(&tiny_pdf(), Some("pw")).is_ok());
}
