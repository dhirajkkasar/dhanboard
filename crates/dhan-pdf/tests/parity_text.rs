//! Every PDF the Python test suite opened, read here and compared with what pdfplumber
//! returned for it: each page's `extract_text()` and `extract_tables()`, the creation date,
//! or the error.

use std::fs;
use std::path::{Path, PathBuf};

use dhan_pdf::{Pdf, PdfError};
use serde_json::Value;

fn reference() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/parity/reference")
}

fn recorded() -> Vec<(PathBuf, Value)> {
    let mut out = Vec::new();
    for dir in ["pdf", "locked", "pdf_cases"] {
        let mut names: Vec<PathBuf> = fs::read_dir(reference().join(dir))
            .expect("reference folder")
            .map(|e| e.expect("entry").path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        names.sort();
        for json in names {
            let value: Value =
                serde_json::from_slice(&fs::read(&json).expect("read")).expect("json");
            out.push((json.with_extension("pdf"), value));
        }
    }
    out
}

#[test]
fn text_and_tables_match_pdfplumber() {
    let cases = recorded();
    assert!(cases.len() > 145, "only {} recordings", cases.len());
    let mut failures = Vec::new();
    for (path, want) in &cases {
        let bytes = fs::read(path).expect("pdf");
        let password = want["password"].as_str();
        let got = Pdf::open(&bytes, password);
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        match (&got, want.get("error").and_then(Value::as_str)) {
            (Err(e), Some(error)) => {
                let expected = match error {
                    "PdfminerException(PDFPasswordIncorrect)" => PdfError::WrongPassword,
                    _ => PdfError::NotPdf,
                };
                if *e != expected {
                    failures.push(format!("{name}: error {e:?}, Python had {error}"));
                }
            }
            (Ok(_), Some(error)) => failures.push(format!("{name}: opened, Python had {error}")),
            (Err(e), None) => failures.push(format!("{name}: {e:?}, Python read it")),
            (Ok(pdf), None) => {
                let got = pdf.pages();
                let pages = want["pages"].as_array().expect("pages");
                if got.len() != pages.len() {
                    failures.push(format!(
                        "{name}: {} pages, Python had {}",
                        got.len(),
                        pages.len()
                    ));
                    continue;
                }
                for (i, (page, expected)) in got.iter().zip(pages).enumerate() {
                    let text = expected["text"].as_str().expect("text");
                    if page.text != text {
                        failures.push(format!(
                            "{name} page {i}:\n--- rust\n{}\n--- python\n{text}",
                            page.text
                        ));
                    }
                    let tables = serde_json::to_value(&page.tables).expect("tables");
                    if tables != expected["tables"] {
                        failures.push(format!(
                            "{name} page {i} tables:\n--- rust\n{tables}\n--- python\n{}",
                            expected["tables"]
                        ));
                    }
                }
                if pdf.creation_date() != want["creation_date"].as_str().unwrap_or("") {
                    failures.push(format!("{name}: creation date {:?}", pdf.creation_date()));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}
