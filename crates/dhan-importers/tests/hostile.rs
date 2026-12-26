//! Crafted statement texts stay fast and small: each is a few megabytes built to make a
//! naive reader quadratic or make it copy a long line many times.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use dhan_importers::{TaxStatement, parse_tax_statement_text};
use dhan_itr::form16::parse_form16_text;

const SIZE: usize = 4 << 20;

fn quick<T>(what: &str, run: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = run();
    // Generous for an unoptimised build on a slow machine; the naive versions took hours.
    assert!(
        start.elapsed() < Duration::from_secs(60),
        "{what} took {:?}",
        start.elapsed()
    );
    out
}

#[test]
fn a_label_repeated_without_figures_is_read_once() {
    let text = "Gross Salary ".repeat(SIZE / 13);
    let form = quick("repeated label", || parse_form16_text(&text)).expect("readable");
    assert!(form.warnings.iter().any(|w| w.contains("Gross Salary")));
}

#[test]
fn a_long_deductor_name_with_many_sections_stays_small() {
    let mut text = String::from("Annual Tax Statement\n(PAN) ABCPE1234F Financial Year 2025-26\n");
    text.push_str("PART-I - Details of Tax Deducted at Source\n");
    text.push_str("1 TEST BANK LIMITED MUMT11111B 1.00 1.00 1.00\n");
    text.push_str(&"LONG NAME ".repeat(100_000));
    text.push('\n');
    let mut i = 0;
    while text.len() < SIZE {
        let _ = writeln!(text, "{i} S{i} 01-Jan-2026 - 1.00 1.00 1.00");
        i += 1;
    }
    let read = quick("long name", || parse_tax_statement_text(&text));
    assert_eq!(
        read.unwrap_err().to_string(),
        "Could not read this Form 26AS"
    );

    let mut few = text.lines().take(5).collect::<Vec<_>>().join("\n");
    few.push_str("\n1 194A 01-Jan-2026 F 03-Jun-2026 - 1.00 1.00 1.00\n");
    let Ok(TaxStatement::Form26As(s)) = parse_tax_statement_text(&few) else {
        panic!("a Form 26AS")
    };
    assert_eq!(s.tds[0].name.chars().count(), 1000);
}

#[test]
fn repeated_ais_entries_add_a_bounded_amount_of_warnings() {
    let payer = "X".repeat(200_000);
    let mut text = format!(
        "Annual Information Statement Financial Year 2025-26\nABCPE1234F\n1 SFT-015 Dividend income (SFT-015) {payer} (AAACT0000R.AZ000) 1 340\n"
    );
    while text.len() < SIZE {
        text.push_str("1 06/05/2026 340 Active\n");
    }
    let Ok(TaxStatement::Ais(s)) = quick("repeated entries", || parse_tax_statement_text(&text))
    else {
        panic!("an AIS")
    };
    let bytes: usize = s.warnings.iter().map(String::len).sum();
    assert!(bytes <= 1 << 20, "{bytes} bytes of warnings");
    assert_ne!(s.warnings.len(), 0);
}

#[test]
fn a_text_of_line_breaks_is_read_line_by_line() {
    let mut text = String::from("Annual Information Statement Financial Year 2025-26 ABCPE1234F");
    text.push_str(&"\n".repeat(SIZE));
    let read = quick("line breaks", || parse_tax_statement_text(&text));
    assert!(matches!(read, Ok(TaxStatement::Ais(_))));
}
