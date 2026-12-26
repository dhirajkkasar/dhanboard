//! The Python suite's tests of the mutual fund statements (`test_cas_rows.py`, and the
//! importer halves of `test_cdsl_import.py` and `test_mfcentral_import.py`), on the same
//! made-up statements (`tools/parity/reference/mf`).

use std::collections::HashSet;
use std::path::Path;

use dhan_domain::TxnType;
use dhan_importers::{ImportOptions, ImportResult, Registry, parse_cas_text};

const HEADER: &str = "Consolidated Account Statement\n01-Jan-2015 To 21-Dec-2026\n";
const SCHEME: &str = "ABCDG-Alpha Growth Fund - Direct Plan (Non-Demat) - ISIN: INF000A01011(Advisor: DIRECT) Registrar : CAMS";
const BUY: &str = "12-Jun-2018 Purchase 25,000.00 1,000.000 25.0000 1,000.000";

/// `tests/cas_text.py`'s `statement(fund(rows, ...))`.
fn statement(rows: &[&str], scheme: &str, opening: &str, closing: &str) -> ImportResult {
    let mut lines = vec![
        "Folio No: 1234567 / 0 PAN: ABCDE1234F KYC: OK PAN: OK".to_owned(),
        "ASHA TESTER".to_owned(),
        scheme.to_owned(),
        "Nominee 1: Nominee 2: Nominee 3:".to_owned(),
        format!("Opening Unit Balance: {opening}"),
    ];
    lines.extend(rows.iter().map(|r| (*r).to_owned()));
    lines.push(format!(
        "Closing Unit Balance: {closing} NAV on 18-Dec-2026: INR 10.0000 Total Cost Value: 0.00 \
         Market Value on 18-Dec-2026: INR 0.00"
    ));
    parse_cas_text(&format!("{HEADER}{}\n", lines.join("\n"))).expect("readable")
}

fn rows(r: &ImportResult) -> Vec<(TxnType, Option<f64>, f64)> {
    r.transactions
        .iter()
        .map(|t| (t.txn_type, t.units, t.amount_inr))
        .collect()
}

#[test]
fn direction_follows_the_units_sign() {
    for (line, want) in [
        (
            "12-Feb-2021 Payment - Units Extinguished (15,000.00) (500.000) 30.0000 500.000",
            (TxnType::Redemption, 500.0, 15000.0),
        ),
        (
            "15-Apr-2021 Lateral Shift Out (To LF F.No:49)(To BETA (15,000.00) (500.000) 30.0000 500.000",
            (TxnType::SwitchOut, 500.0, 15000.0),
        ),
        (
            "31-Dec-2018 Purchase-Reversed 0/ (12,500.00) (500.000) 25.0000 500.000",
            (TxnType::Redemption, 500.0, 12500.0),
        ),
        (
            "15-Apr-2021 Lateral Shift In (From ST F.No:49) 15,000.00 500.000 30.0000 1,500.000",
            (TxnType::SwitchIn, 500.0, -15000.0),
        ),
        (
            "16-Apr-2021 Redemption - Rejection Reversal 15,000.00 500.000 30.0000 1,500.000",
            (TxnType::Buy, 500.0, -15000.0),
        ),
    ] {
        let closing = line.rsplit(' ').next().expect("balance");
        let r = statement(&[BUY, line], SCHEME, "0.000", closing);
        assert_eq!(rows(&r)[1], (want.0, Some(want.1), want.2), "{line}");
        assert_eq!(r.warnings, Vec::<String>::new());
    }
}

#[test]
fn a_payout_without_units_is_money_received() {
    let r = statement(
        &[
            BUY,
            "30-Dec-2019 Redemption Directly credited to your Bank account (DCB) (210.40) 1,000.000",
        ],
        SCHEME,
        "0.000",
        "1,000.000",
    );
    assert_eq!(rows(&r)[1], (TxnType::Redemption, Some(0.0), 210.40));
}

#[test]
fn a_reinvested_dividend_is_a_purchase_the_fund_paid_for() {
    let r = statement(
        &[
            BUY,
            "25-Jul-2026 IDCW Reinvestment @ Rs.2.08 per unit 2,080.00 80.000 26.0000 1,080.000",
        ],
        SCHEME,
        "0.000",
        "1,080.000",
    );
    assert_eq!(
        rows(&r)[1..],
        [
            (TxnType::Buy, Some(80.0), -2080.0),
            (TxnType::Dividend, None, 2080.0)
        ]
    );
}

#[test]
fn segregated_units_cost_nothing() {
    let segregated = "XY911-Alpha Ultra Short Fund-Segregated Portfolio1 (8.25% Bond) (Demat) - ISIN: Registrar : CAMS\nINF000A01VK0(Advisor: INZ000031633)";
    let r = statement(
        &[
            "24-Jan-2020 Creation of units - Segregated Portfolio 1,200.000 1,200.000",
            "17-Jul-2020 Payment - Units Extinguished (1,800.00) (1,200.000) 1.5000 0.000",
        ],
        segregated,
        "0.000",
        "0.000",
    );
    assert_eq!(
        rows(&r),
        [
            (TxnType::Bonus, Some(1200.0), 0.0),
            (TxnType::Redemption, Some(1200.0), 1800.0)
        ]
    );
    let t = &r.transactions[0];
    assert_eq!(t.isin.as_deref(), Some("INF000A01VK0"));
    assert_eq!(
        t.asset_name,
        "Alpha Ultra Short Fund-Segregated Portfolio1 (8.25% Bond)"
    );
}

#[test]
fn ids_ignore_wording_and_tell_identical_rows_apart() {
    let a = statement(
        &["10-Jun-2024 Purchase 1,000.00 100.000 10.0000 100.000"],
        SCHEME,
        "0.000",
        "100.000",
    );
    let b = statement(
        &["10-Jun-2024 Purchase - via MFUTILITY 1,000.00 100.000 10.0000 100.000"],
        "ABCDG-Renamed Fund - Direct Plan (Non-Demat) - ISIN: INF000A01029(Advisor: DIRECT) Registrar : CAMS",
        "0.000",
        "100.000",
    );
    assert_eq!(a.transactions[0].txn_id, b.transactions[0].txn_id);
    assert!(a.transactions[0].txn_id.starts_with("cas_v2_"));
    let twice = statement(
        &[
            "10-Jun-2024 Purchase 1,000.00 100.000 10.0000 100.000",
            "10-Jun-2024 Purchase 1,000.00 100.000 10.0000 200.000",
        ],
        SCHEME,
        "0.000",
        "200.000",
    );
    let ids: HashSet<&str> = twice
        .transactions
        .iter()
        .map(|t| t.txn_id.as_str())
        .collect();
    assert_eq!(ids.len(), 2);
}

#[test]
fn rows_that_do_not_add_up_are_reported() {
    let r = statement(
        &[BUY, "13-Jun-2018 Mystery event 77.000 1,077.000 9.99"],
        SCHEME,
        "0.000",
        "1,077.000",
    );
    assert!(
        r.warnings
            .iter()
            .any(|w| w.contains("Alpha Growth Fund") && w.contains("closing balance"))
    );
}

#[test]
fn a_face_value_change_carries_the_ratio_once() {
    let r = statement(
        &[
            "08-Jun-2026 Purchase 40,000.00 100.000 400.0000 100.000",
            "19-Jun-2026 Switch Out Face value changed from Rs.1000.00 to Rs.100.00(To A (5,000.00) (100.000) 50.0000 0.000",
            "20-Jun-2026 Switch In Face value changed from Rs.1000.00 to Rs.100.00(From A 5,000.00 1,000.000 5.0000 1,000.000",
        ],
        SCHEME,
        "0.000",
        "1,000.000",
    );
    let got: Vec<_> = r
        .transactions
        .iter()
        .map(|t| (t.txn_type, t.units, t.amount_inr, t.split_ratio))
        .collect();
    assert_eq!(
        got,
        [
            (TxnType::Buy, Some(100.0), -40000.0, None),
            (TxnType::Split, None, 0.0, None),
            (TxnType::Split, None, 0.0, Some(10.0)),
        ]
    );
    assert_eq!(r.warnings, Vec::<String>::new());
}

fn pdf(source: &str, name: &str) -> ImportResult {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/parity/reference/mf")
        .join(name);
    Registry::standard()
        .get(source, "pdf", &ImportOptions::default())
        .expect("registered")
        .parse(&std::fs::read(path).expect("pdf"))
}

#[test]
fn cdsl_statements_read_funds_and_say_what_waits() {
    let r = pdf("cdsl", "cdsl0.pdf");
    assert_eq!(r.errors, Vec::<String>::new());
    assert_eq!(r.transactions.len(), 2);
    assert!(
        r.transactions
            .iter()
            .all(|t| t.txn_id.starts_with("cdsl_v1_"))
    );
    assert_eq!(r.snapshots.len(), 2);
    for (file, hint) in [
        ("cdsl6.pdf", "do not add up"),
        ("cdsl7.pdf", "holdings list"),
        ("cdsl8.pdf", "total"),
        ("cdsl9.pdf", "not seen"),
        ("cdsl10.pdf", "not seen"),
        ("cdsl11.pdf", "not seen"),
    ] {
        let r = pdf("cdsl", file);
        assert!(
            r.warnings.iter().any(|w| w.contains(hint)),
            "{file}: {:?}",
            r.warnings
        );
    }
    assert!(pdf("cdsl", "cdsl12.pdf").errors[0].contains("layout"));
    assert_eq!(pdf("cdsl", "cdsl14.pdf").demat.len(), 4);
}

#[test]
fn mf_central_statements_read_funds_and_say_what_waits() {
    let r = pdf("mfcentral", "mfcentral0.pdf");
    assert_eq!(r.errors, Vec::<String>::new());
    assert_eq!(r.transactions.len(), 2);
    assert!(
        r.transactions
            .iter()
            .all(|t| t.txn_id.starts_with("mfc_v1_"))
    );
    let reinvested = pdf("mfcentral", "mfcentral3.pdf");
    assert_eq!(reinvested.warnings, Vec::<String>::new());
    assert_eq!(
        reinvested
            .transactions
            .iter()
            .map(|t| t.txn_type)
            .collect::<Vec<_>>(),
        [TxnType::Buy, TxnType::Dividend]
    );
    let held = pdf("mfcentral", "mfcentral6.pdf");
    assert!(held.transactions.is_empty() && held.snapshots.len() == 1);
    for (file, hint) in [
        ("mfcentral8.pdf", "do not add up"),
        ("mfcentral9.pdf", "holdings list"),
        ("mfcentral10.pdf", "total"),
        ("mfcentral11.pdf", "not seen"),
    ] {
        let r = pdf("mfcentral", file);
        assert!(
            r.warnings.iter().any(|w| w.contains(hint)),
            "{file}: {:?}",
            r.warnings
        );
    }
}

#[test]
fn unreadable_statements_say_so() {
    assert_eq!(
        pdf("cas", "bad_cas1.pdf").errors,
        ["Failed to parse CAS PDF: No /Root object! - Is this really a PDF?"]
    );
    assert!(pdf("cas", "bad_cas2.pdf").errors[0].contains("password-protected"));
    assert!(pdf("cdsl", "bad_cdsl2.pdf").errors[0].contains("could not be opened"));
}
