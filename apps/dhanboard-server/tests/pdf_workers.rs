//! PDFs read by the server's own worker processes, and workers that fail or hang.
#![allow(clippy::unwrap_used)] // a test file

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dhan_adapters::PdfWorkers;
use dhan_pdf::Isolation;

fn fixtures() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/parity/reference/pdf_cases");
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "pdf"))
        .collect();
    all.sort();
    all.truncate(6);
    all
}

fn request(ask: &str, file: &[u8]) -> Vec<u8> {
    [ask.as_bytes(), b"\n", file].concat()
}

#[test]
fn the_server_reads_a_file_in_a_worker_as_in_itself() {
    let workers = PdfWorkers::new(env!("CARGO_BIN_EXE_dhanboard-server").into());
    for path in fixtures() {
        let file = std::fs::read(&path).unwrap();
        for ask in [
            r#"{"Open":{"password":null}}"#,
            r#"{"Pages":{"password":null}}"#,
        ] {
            let asked = request(ask, &file);
            assert_eq!(
                workers.run(asked.clone()).unwrap(),
                dhan_pdf::serve(&asked),
                "{}",
                path.display()
            );
        }
    }
}

/// A program standing in for a worker: a shell script.
fn script(name: &str, body: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dhan-workers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

#[cfg(unix)]
#[test]
fn a_worker_that_takes_too_long_is_stopped() {
    let workers = PdfWorkers::new(script("hangs", "sleep 30")).waiting(Duration::from_millis(300));
    let started = Instant::now();
    assert!(workers.run(request("{}", b"%PDF")).is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[cfg(unix)]
#[test]
fn a_worker_that_fails_gives_no_answer() {
    let workers = PdfWorkers::new(script("fails", "cat >/dev/null; echo half; exit 9"));
    assert!(workers.run(request("{}", b"%PDF")).is_err());
}

#[test]
fn a_file_that_takes_too_much_memory_stops_only_its_worker() {
    // Millions of empty arrays: small on disk, gigabytes once loaded.
    let mut file = b"%PDF-1.4\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n\
        2 0 obj << /Type /Pages /Kids [] /Count 0 >> endobj\n3 0 obj [["
        .to_vec();
    file.extend(b"[]".repeat(7_900_000));
    file.extend(b"] endobj\ntrailer << /Root 1 0 R >>\n%%EOF\n");
    let workers = PdfWorkers::new(env!("CARGO_BIN_EXE_dhanboard-server").into());
    let asked = request(
        r#"{"version":1,"ask":{"Open":{"password":null,"want":"Texts"}}}"#,
        &file,
    );
    assert!(workers.run(asked).is_err());
}
