//! Broken and hostile files: reading them must end quickly, without a panic.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use dhan_pdf::Pdf;

/// A small deterministic generator, so a failure can be replayed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n as u64)).unwrap_or(0)
    }
}

fn read_all(bytes: &[u8]) {
    if let Ok(pdf) = Pdf::open(bytes, None) {
        let _ = pdf.texts();
        let _ = pdf.creation_date();
    }
}

#[test]
fn mangled_files_do_not_panic() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/parity/reference/pdf_cases");
    let mut seeds: Vec<Vec<u8>> = fs::read_dir(&dir)
        .expect("cases")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "pdf"))
        .map(|p| fs::read(p).expect("pdf"))
        .collect();
    seeds.sort();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let started = Instant::now();
    for round in 0..600 {
        let mut bytes = seeds[round % seeds.len()].clone();
        match rng.below(4) {
            0 => bytes.truncate(rng.below(bytes.len())),
            1 => {
                for _ in 0..=rng.below(20) {
                    let at = rng.below(bytes.len());
                    bytes[at] = u8::try_from(rng.next() & 0xff).unwrap_or(0);
                }
            }
            2 => {
                let at = rng.below(bytes.len());
                let len = rng.below(64).min(bytes.len() - at);
                let chunk: Vec<u8> = bytes[at..at + len].to_vec();
                let to = rng.below(bytes.len());
                bytes.splice(to..to, chunk);
            }
            _ => {
                let at = rng.below(bytes.len());
                bytes.drain(at..(at + rng.below(32)).min(bytes.len()));
            }
        }
        read_all(&bytes);
    }
    assert!(
        started.elapsed() < Duration::from_secs(120),
        "took {:?}",
        started.elapsed()
    );
}

/// Builds a one-page file around the given content stream and extra objects.
fn file(content: &[u8], resources: &str, extra: &[String]) -> Vec<u8> {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!(
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 600 800] /Resources {resources} >>"
        ),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            content.len(),
            String::from_utf8_lossy(content)
        ),
    ];
    objects.extend(extra.iter().cloned());
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

#[test]
fn hostile_content_ends_quickly() {
    let started = Instant::now();
    let font = "<< /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> /XObject << /A 5 0 R >> >>";
    // Forms that each draw the next many times: an exponential tree of draws.
    let fan = "/A Do ".repeat(50);
    let form = format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 1 1] /Resources {font} /Length {} >>\nstream\n{fan}\nendstream",
        fan.len()
    );
    read_all(&file(fan.as_bytes(), font, std::slice::from_ref(&form)));
    // Many operands with no operator, deep arrays, and a long run of text.
    let mut big = b"BT /F 1 Tf ".to_vec();
    big.extend_from_slice(&b"(aaaaaaaaaa) Tj ".repeat(100_000));
    big.extend_from_slice(&"1 ".repeat(2_000_000).into_bytes());
    big.extend_from_slice(&b"[".repeat(10_000));
    read_all(&file(&big, font, &[form]));
    // A ToUnicode map with huge ranges.
    let ranges = "<00000000> <FFFFFFFF> <0041>\n".repeat(5_000);
    let cmap = format!("1 beginbfrange\n{ranges}endbfrange");
    let tu = format!("<< /Length {} >>\nstream\n{cmap}\nendstream", cmap.len());
    let res = "<< /Font << /F << /Type /Font /Subtype /Type0 /Encoding /Identity-H /ToUnicode 5 0 R \
               /DescendantFonts [<< /Subtype /CIDFontType2 /W [0 4294967295 500] >>] >> >> >>";
    read_all(&file(b"BT /F 10 Tf <00410042> Tj ET", res, &[tu]));
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn amplifying_files_stay_small_and_quick() {
    let started = Instant::now();
    // One code mapped to a long string, drawn many times.
    let long = "0041".repeat(100_000);
    let cmap = format!(
        "1 beginbfchar <0001> <{long}> endbfchar 1 beginbfrange <0002> <FFFF> <{long}> endbfrange"
    );
    let tu = format!("<< /Length {} >>\nstream\n{cmap}\nendstream", cmap.len());
    let res = "<< /Font << /F << /Type /Font /Subtype /Type0 /Encoding /Identity-H /ToUnicode 5 0 R \
               /DescendantFonts [<< /Subtype /CIDFontType2 >>] >> >> >>";
    let draw = "BT /F 10 Tf <0001000200030004> Tj ET ".repeat(20_000);
    read_all(&file(draw.as_bytes(), res, &[tu]));
    // Saves that are never restored, and many named forms drawn once each.
    let saves = "q ".repeat(1_000_000);
    read_all(&file(saves.as_bytes(), "<< >>", &[]));
    let names = (0..20_000).fold(String::new(), |acc, i| acc + &format!("/X{i} 5 0 R "));
    let calls = (0..20_000).fold(String::new(), |acc, i| acc + &format!("/X{i} Do "));
    let form = "<< /Type /XObject /Subtype /Form /BBox [0 0 1 1] /Length 0 >>\nstream\n\nendstream"
        .to_owned();
    read_all(&file(
        calls.as_bytes(),
        &format!("<< /XObject << {names}>> >>"),
        &[form],
    ));
    // A huge Widths array on a font.
    let widths = "500 ".repeat(1_000_000);
    let res = format!(
        "<< /Font << /F << /Type /Font /Subtype /TrueType /FirstChar 0 /Widths [{widths}] >> >> >>"
    );
    read_all(&file(b"BT /F 10 Tf (abc) Tj ET", &res, &[]));
    // A rotation that would overflow when added to.
    let mut rotated = file(b"BT /F 10 Tf (abc) Tj ET", "<< >>", &[]);
    let at = rotated
        .windows(9)
        .position(|w| w == b"/Contents")
        .unwrap_or(0);
    rotated.splice(at..at, b"/Rotate 9223372036854775807 ".iter().copied());
    read_all(&rotated);
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "took {:?}",
        started.elapsed()
    );
}
