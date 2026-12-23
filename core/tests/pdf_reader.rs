//! The PDF reader as the process it is in the app: what a crafted PDF breaks is
//! only that process.
#![allow(clippy::unwrap_used)]

use std::io::Write as _;
use std::process::{Command, Output, Stdio};

/// One page with `content`, and `form` as an XObject the page and the form
/// itself can draw with `/F Do`.
fn pdf(content: &str, form: &str) -> Vec<u8> {
    let resources = "/Resources << /XObject << /F 5 0 R >> \
         /Font << /T << /Type /Font /Subtype /Type1 /BaseFont /Helvetica \
         /Encoding /WinAnsiEncoding >> >> >>";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R {resources} >>"),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 600 800] {resources} /Length {} >>\nstream\n{form}\nendstream",
            form.len()
        ),
    ];
    let mut out = "%PDF-1.5\n".to_string();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let start = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for offset in offsets {
        out.push_str(&format!("{offset:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

fn read(bytes: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_aiwm-cored"))
        .arg("--read-pdf")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(bytes).unwrap();
    child.wait_with_output().unwrap()
}

const TEXT: &str = "BT /T 12 Tf 50 700 Td (Rechnung Nummer 2026 0147 vom Dezember) Tj ET";

#[test]
fn the_text_comes_out() {
    let out = read(&pdf(TEXT, ""));
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("Nummer 2026 0147"), "{text}");
}

#[test]
fn a_pdf_without_text_is_refused_with_the_reason() {
    let out = read(&pdf("", ""));
    assert_eq!(out.status.code(), Some(3));
    assert!(String::from_utf8(out.stdout).unwrap().contains("scan"));
}

#[test]
fn a_form_that_draws_itself_only_ends_the_reader() {
    let out = read(&pdf("/F Do", "/F Do"));
    assert!(!out.status.success());
    assert_ne!(out.status.code(), Some(3));
}
