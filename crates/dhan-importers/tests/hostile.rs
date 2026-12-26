//! Crafted statement texts stay fast and small: each is a few megabytes built to make a
//! naive reader quadratic or make it copy a long line many times.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use dhan_importers::{
    ImportError, ImportOptions, KnownIds, MAX_FILE_BYTES, Pipeline, Registry, TaxStatement,
    parse_tax_statement_text,
};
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

fn run(source: &str, file: &[u8], user_inputs: Option<&str>) -> Result<usize, ImportError> {
    let registry = Registry::standard();
    let options = ImportOptions {
        filename: String::new(),
        user_inputs: user_inputs.map(str::to_owned),
    };
    Pipeline::new(&registry, &KnownIds::default())
        .run(source, "csv", file, &options)
        .map(|r| r.transactions.len())
}

/// A header many columns wide, then many one-cell lines: every line is short of the header.
fn wide(first: &str) -> String {
    let mut text = String::from(first);
    let mut i = 0;
    while text.len() < SIZE / 2 {
        let _ = write!(text, ",c{i}");
        i += 1;
    }
    text.push('\n');
    while text.len() < SIZE {
        text.push_str("2024-01-05\n");
    }
    text
}

#[test]
fn a_wide_header_over_many_short_lines_costs_the_lines_not_their_product() {
    for (source, first) in [
        ("zerodha", "trade_date"),
        ("ibkr", "DateTime"),
        ("fidelity_open", "Date acquired"),
        ("fidelity_closed", "Date acquired"),
    ] {
        let file = wide(first);
        let _ = quick(source, || {
            run(source, file.as_bytes(), Some(r#"{"ticker": "AMZN"}"#))
        });
    }
}

#[test]
fn many_bad_rows_give_a_bounded_message_quickly() {
    let mut file = String::from("symbol,isin\n");
    while file.len() < SIZE {
        file.push_str("x\n");
    }
    let err = quick("bad rows", || run("zerodha", file.as_bytes(), None)).expect_err("bad rows");
    let ImportError::Invalid {
        errors, message, ..
    } = err
    else {
        panic!("invalid")
    };
    assert!(message.len() <= 2 << 20, "{} bytes", message.len());
    assert!(errors.last().is_some_and(|e| e.ends_with("more not shown")));
}

#[test]
fn a_long_cell_quoted_in_messages_is_cut() {
    let cell = "9".repeat(131_000);
    let mut file = String::from("symbol,trade_date,quantity,price,trade_type\n");
    for _ in 0..40 {
        let _ = writeln!(file, "ABC,2024-01-05,{cell}x,1,buy");
    }
    let Err(ImportError::Invalid { errors, .. }) = run("zerodha", file.as_bytes(), None) else {
        panic!("invalid")
    };
    assert!(
        errors.iter().all(|e| e.chars().count() <= 2001),
        "a message was not cut"
    );
}

#[test]
fn a_long_ticker_is_refused_before_it_is_copied_into_every_lot() {
    let mut file = String::from("Date acquired,Quantity,Cost basis,Cost basis/share\n");
    for _ in 0..2000 {
        file.push_str("Jan-05-2024,1,10,10\n");
    }
    let inputs = format!(
        r#"{{"ticker": "{}", "exchange_rates": {{"2024-01": 83}}}}"#,
        "A".repeat(60_000)
    );
    let err = quick("long ticker", || {
        run("fidelity_open", file.as_bytes(), Some(&inputs))
    })
    .expect_err("refused");
    assert_eq!(
        err.to_string(),
        r#"user_inputs "ticker" is too long: at most 32 characters"#
    );
}

#[test]
fn many_nps_scheme_blocks_add_up_in_one_pass() {
    let mut file = String::from("Transaction Details\n");
    let mut i = 0;
    while file.len() < SIZE {
        let _ = write!(
            file,
            "S{i} SCHEME TIER I\nDate,Description,Amount,NAV,Units\n\
             01-Jan-2020,contribution,1,1,1\n01-Jan-2020,opening balance,,,1\n\
             02-Jan-2020,closing balance,,,2\n"
        );
        i += 1;
    }
    let _ = quick("nps blocks", || run("nps", file.as_bytes(), None));
}

#[test]
fn files_past_the_limit_are_refused_unread() {
    let file = vec![b'x'; MAX_FILE_BYTES + 1];
    let err = run("zerodha", &file, None).expect_err("too large");
    assert_eq!(err.to_string(), "The file is too large: at most 32 MB");
}

#[test]
fn a_long_cas_scheme_name_over_many_rows_stays_quick_and_small() {
    let mut text = format!(
        "Folio No: 1 PAN: ABCDE1234F\nX\n{} - ISIN: INF000A01011\nOpening Unit Balance: 0.000\n",
        "N".repeat(100_000)
    );
    let mut balance = 0;
    while text.len() < SIZE {
        balance += 1;
        let _ = writeln!(text, "01-Jan-2020 x 1.00 1.000 1.00 {balance}.000");
    }
    let read = quick("long cas name", || dhan_importers::parse_cas_text(&text)).expect("readable");
    assert!(
        read.transactions
            .iter()
            .all(|t| t.asset_name.chars().count() <= 300)
    );
}

#[test]
fn many_cdsl_holdings_and_sections_match_in_linear_time() {
    use dhan_pdf::Page;
    let cell = |s: &str| Some(s.to_owned());
    let mut rows = Vec::new();
    for i in 0..40_000 {
        let isin = format!("INF{i:09}");
        rows.push(vec![
            cell("Fund"),
            cell(&isin),
            cell("1"),
            cell("1.000"),
            cell("1"),
            cell("1"),
            cell("1"),
            cell("1"),
            cell("1"),
        ]);
    }
    for _ in 0..40_000 {
        rows.push(vec![cell("ISIN : INE999999999 UCC")]);
    }
    let page = Page {
        text: "PERIOD FROM 01-10-2026 TO 31-10-2026".to_owned(),
        tables: vec![rows],
    };
    let read = quick("cdsl matching", || {
        dhan_importers::parse_cdsl_pages(&[page])
    });
    assert_eq!(read.snapshots.len(), 80_000);
}

#[test]
fn many_nps_schemes_side_by_side_are_refused_and_long_cells_cut() {
    use dhan_pdf::Page;
    let cell = |s: &str| Some(s.to_owned());
    let mut head = vec![cell("Date"), cell("Particulars")];
    for i in 0..450 {
        head.push(cell(&format!("S{i} SCHEME E - TIER I")));
        head.push(cell("Units"));
    }
    let wide = Page {
        text: String::new(),
        tables: vec![vec![head]],
    };
    let read = quick("wide nps", || dhan_importers::parse_nps_pages(&[wide]));
    assert_eq!(read.transactions.len(), 0);
    assert_eq!(read.errors.len(), 1);

    let long = "x".repeat(100_000);
    let mut rows = vec![vec![
        cell(&format!("{long} SCHEME E - TIER I")),
        cell(""),
        cell(""),
        cell(""),
        cell(""),
    ]];
    rows.push(vec![
        cell("Date"),
        cell("Description"),
        cell("Amount"),
        cell("NAV"),
        cell("Units"),
    ]);
    for _ in 0..2_000 {
        rows.push(vec![
            cell("08-Jun-26"),
            cell(&long),
            cell("1.00"),
            cell("1.0"),
            cell("1.0"),
        ]);
    }
    let page = Page {
        text: String::new(),
        tables: vec![rows],
    };
    let read = quick("long nps cells", || {
        dhan_importers::parse_nps_pages(&[page])
    });
    assert!(read.warnings.iter().all(|w| w.len() < 2_000));
}

#[test]
fn a_long_epf_member_and_employer_over_many_rows_stay_quick_and_small() {
    // Four-byte characters: cut by bytes as well as characters.
    let mut text = format!(
        "Member ID/Name {} / A\nEstablishment ID/Name X / {}\n",
        "M".repeat(100_000),
        "\u{20000}".repeat(100_000)
    );
    for n in 0..3_000 {
        let _ = writeln!(
            text,
            "Apr-2025 15-05-2025 CR Cont. For Due-Month {:02}{} 1 1 24,000 22,750 1,250",
            n % 12 + 1,
            2000 + n / 12
        );
    }
    let book = quick("long epf names", || dhan_importers::parse_epf_text(&text));
    assert!(book.result.transactions.len() > 3_000);
    assert!(
        book.result
            .transactions
            .iter()
            .all(|t| t.asset_name.len() <= 620 && t.asset_identifier.len() <= 600)
    );
}

#[test]
fn many_epf_rows_that_do_not_read_stay_quick() {
    let mut text = "Member ID/Name X1 / A\n".to_owned();
    while text.len() < SIZE {
        text.push_str("Int. Updated upto 31/03/2026 a b c\nClaim: Against PARA 57(1) , ,\n");
    }
    quick("bad epf rows", || dhan_importers::parse_epf_text(&text));
}

#[test]
fn a_paasa_order_email_of_long_lines_and_spaces_stays_quick() {
    let mut text = format!("BUY VOO\norder for {}:\n", "N".repeat(SIZE / 4));
    text.push_str(&" ".repeat(SIZE / 4));
    text.push_str("\nShares 1\nAverage price $1\nBuy amount $1\nFilled at ");
    text.push_str(&" ".repeat(SIZE / 4));
    let options = ImportOptions {
        filename: String::new(),
        user_inputs: Some("{}".into()),
    };
    let registry = Registry::standard();
    let read = quick("long paasa order", || {
        Pipeline::new(&registry, &KnownIds::default()).run(
            "paasa_order",
            "txt",
            text.as_bytes(),
            &options,
        )
    });
    // The fill time is only spaces: the order says so, in a message of bounded length.
    let Err(ImportError::Invalid { errors, .. }) = read else {
        panic!("the order should be refused")
    };
    assert_eq!(errors.len(), 1);
    assert!(errors[0].len() < 1_000, "{}", errors[0].len());
}

#[test]
fn a_paasa_snapshot_of_many_holdings_stays_quick() {
    let mut text = "1 December 2026 - 8 December 2026\n".to_owned();
    while text.len() < SIZE {
        text.push_str("Fund $1.000\n1 $1.000 $1.000\nVOO $1.000 avg.\n");
    }
    let read = quick("many paasa holdings", || {
        dhan_importers::parse_paasa_snapshot_text(&text)
    });
    assert!(read.account.len() > 10_000);
}

#[test]
fn a_passbook_of_more_rows_than_a_real_one_is_refused() {
    let mut text = "Member ID/Name X1 / A\n".to_owned();
    while text.len() < SIZE {
        text.push_str("Cont. For 012020 1 1 1 1 1\n");
    }
    let book = quick("many epf rows", || dhan_importers::parse_epf_text(&text));
    assert_eq!(book.result.transactions.len(), 0);
    assert_eq!(book.result.errors.len(), 1);
}
