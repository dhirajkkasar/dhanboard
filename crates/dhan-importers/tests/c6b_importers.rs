//! The Python suite's tests of the EPF passbook and Paasa importers
//! (`test_epf_passbook_layout.py`, and the importer halves of `test_paasa_import.py`), on the
//! same made-up files (`tools/parity/reference/c6b`).

use std::collections::BTreeMap;
use std::path::Path;

use dhan_domain::{TxnType, sha256_hex};
use dhan_importers::{
    EpfImporter, EpfPassbook, ImportOptions, ImportResult, Registry, parse_epf_text,
};
use jiff::civil::{Date, date};

const MEMBER: &str = "BGBNG00000000000000001";

fn file(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/parity/reference/c6b")
        .join(name);
    std::fs::read(path).expect("made-up file")
}

/// The passbook `epf{n}.pdf`; see `passbook()` in the recorder for what each holds.
fn book(n: usize) -> EpfPassbook {
    EpfImporter::read(&file(&format!("epf{n}.pdf")))
}

fn notes(r: &ImportResult) -> BTreeMap<&str, usize> {
    let mut seen = BTreeMap::new();
    for t in &r.transactions {
        *seen.entry(t.notes.as_deref().unwrap_or("")).or_default() += 1;
    }
    seen
}

#[test]
fn contributions_are_contributions_and_not_transfers() {
    let r = book(0).result;
    assert_eq!((r.errors.len(), r.warnings.len()), (0, 0));
    let want = [
        ("EPS Interest", 1),
        ("Employee Interest", 1),
        ("Employee Share", 12),
        ("Employer Interest", 1),
        ("Employer Share", 12),
        ("Pension Contribution (EPS)", 12),
    ];
    assert_eq!(notes(&r), BTreeMap::from(want));
    let first = &r.transactions[0];
    assert_eq!(
        (first.date, first.amount_inr),
        (date(2025, 4, 30), -24_000.0)
    );
    let last: Date = r.transactions.iter().map(|t| t.date).max().expect("rows");
    assert_eq!(last, date(2026, 3, 31));
}

#[test]
fn ids_are_those_of_the_earlier_layout() {
    // Otherwise the months already stored would be added again.
    let first = &book(1).result.transactions[0];
    let want = sha256_hex(&format!("{MEMBER}|CONTRIB_EMP|042025|2400000"));
    assert_eq!(first.txn_id, format!("epf_{want}"));
}

#[test]
fn the_earlier_one_line_layout_still_reads() {
    let book = parse_epf_text(&format!(
        "Member ID/Name {MEMBER} / ASHA\nApr-2025 15-05-2025 CR Cont. For Due-Month 052025 2,00,000 15,000 24,000 22,750 1,250"
    ));
    let first = &book.result.transactions[0];
    assert_eq!(
        (first.notes.as_deref(), first.date),
        (Some("Employee Share"), date(2025, 5, 31))
    );
}

#[test]
fn a_year_in_progress_has_no_interest_and_adds_up() {
    let r = book(2).result;
    assert_eq!((r.warnings.len(), r.notes.len()), (0, 0));
    assert!(
        r.transactions
            .iter()
            .all(|t| t.txn_type == TxnType::Contribution)
    );
    let closing = r.epf_closing.expect("closing balance");
    assert_eq!(
        (closing.epf_inr, closing.pension_inr, closing.day),
        (423_750.0, 11_250.0, date(2026, 8, 31))
    );
}

#[test]
fn a_shortfall_that_can_be_tds_is_recorded_as_tds_and_said() {
    let r = book(3).result;
    let tds: Vec<_> = r
        .transactions
        .iter()
        .filter(|t| t.notes.as_deref() == Some("TDS Deduction"))
        .map(|t| (t.txn_type, t.amount_inr, t.date))
        .collect();
    assert_eq!(tds, [(TxnType::Interest, -300.0, date(2026, 3, 31))]);
    assert_eq!(r.warnings.len(), 0);
    assert!(r.notes[0].contains("300") && r.notes[0].contains("26AS"));
}

#[test]
fn anything_else_that_does_not_add_up_is_a_warning() {
    // More than TDS can be, more money than the lines explain, another column off, a row
    // not read.
    for n in 4..=7 {
        let r = book(n).result;
        assert_ne!(r.warnings.len(), 0, "passbook {n}");
        assert!(
            !r.transactions
                .iter()
                .any(|t| t.notes.as_deref() == Some("TDS Deduction")),
            "passbook {n}"
        );
    }
}

#[test]
fn no_closing_balance_is_a_warning() {
    let r = parse_epf_text(&format!("Member ID/Name {MEMBER} / ASHA")).result;
    assert!(r.warnings[0].contains("closing balance"));
}

#[test]
fn an_unreadable_passbook_is_an_error() {
    for name in ["bad_epf0.pdf", "bad_epf1.pdf"] {
        let r = EpfImporter::read(&file(name)).result;
        assert_eq!(r.transactions.len(), 0);
        assert_ne!(r.errors.len(), 0, "{name}");
    }
}

const ORDER: &str = "BUY VOO
Here's a summary of your recent buy order for Vanguard S&P 500 ETF:
Order type Limit Order
Shares 1
Average price $669.00
Buy amount $669.00
Filled at 11 Jun 2026 12:23 am
Est. brokerage fee $0.35 Final brokerage is calculated and updated by Interactive Brokers at the end of day.";

fn order(text: &str, rates: &str) -> ImportResult {
    let options = ImportOptions {
        filename: String::new(),
        user_inputs: Some(rates.to_owned()),
    };
    Registry::standard()
        .get("paasa_order", "txt", &options)
        .expect("registered")
        .parse(text.as_bytes())
}

#[test]
fn an_order_email_is_a_trade_on_the_us_date_at_the_months_rate() {
    // Filled 00:23 IST on 11 June: 10 June in New York. The fee is part of the cost.
    let r = order(ORDER, r#"{"2026-06": 85.0}"#);
    let [t] = r.transactions.as_slice() else {
        panic!("one trade: {:?}", r.errors)
    };
    assert_eq!(
        (t.asset_identifier.as_str(), t.txn_type, t.date, t.units),
        ("VOO", TxnType::Buy, date(2026, 6, 10), Some(1.0))
    );
    assert!((t.amount_inr - (-(669.00 + 0.35) * 85.0)).abs() < 1e-9);
    assert_eq!(
        t.notes.as_deref(),
        Some("Paasa buy of Vanguard S&P 500 ETF, est. brokerage $0.35")
    );
    assert!(t.txn_id.starts_with(dhan_importers::PAASA_ID_PREFIX));
}

#[test]
fn a_sale_takes_the_fee_off_the_proceeds() {
    let text = ORDER
        .replace("BUY VOO", "SELL VOO")
        .replace("Buy amount $669.00", "Sell amount $700.00")
        .replace("$669.00", "$700.00")
        .replace("$0.35", "$0.50")
        .replace("11 Jun 2026 12:23 am", "20 Aug 2026 9:30 pm");
    let r = order(&text, r#"{"2026-08": 87.0}"#);
    let t = &r.transactions[0];
    assert_eq!((t.txn_type, t.date), (TxnType::Sell, date(2026, 8, 20)));
    assert!((t.amount_inr - (700.00 - 0.50) * 87.0).abs() < 1e-9);
}

#[test]
fn the_same_order_has_the_same_id_however_it_is_spaced() {
    let spaced = ORDER.replace("11 Jun 2026 12:23 am", "11 jun 2026   12:23 AM");
    let a = order(ORDER, "{}");
    let b = order(&spaced, "{}");
    assert_eq!(a.transactions[0].txn_id, b.transactions[0].txn_id);
}

#[test]
fn a_missing_rate_is_said_and_the_month_is_asked_for() {
    let r = order(ORDER, r#"{"2026-05": 84.0}"#);
    assert_eq!(r.errors, ["No exchange rate for 2026-06."]);
    assert_eq!(
        dhan_importers::PaasaOrderImporter::required_months(ORDER.as_bytes()),
        Ok(vec!["2026-06".to_owned()])
    );
}

#[test]
fn an_email_that_is_not_an_order_says_what_is_missing() {
    let r = order("Hello there", "{}");
    assert_eq!(r.errors, ["The order email has no BUY or SELL line."]);
}

#[test]
fn the_snapshot_lists_holdings_as_of_its_last_day() {
    let r = Registry::standard()
        .get("paasa", "pdf", &ImportOptions::default())
        .expect("registered")
        .parse(&file("snapshot1.pdf"));
    let held: Vec<_> = r
        .account
        .iter()
        .map(|h| (h.isin.as_str(), h.name.as_str(), h.day, h.units))
        .collect();
    assert_eq!(
        held,
        [
            ("VOO", "Vanguard S&P 500 ETF", date(2026, 12, 19), 1.2),
            ("QQQ", "Invesco QQQ", date(2026, 12, 19), 3.0)
        ]
    );
    assert_eq!(r.period_end, Some(date(2026, 12, 19)));
    assert_eq!((r.errors.len(), r.transactions.len()), (0, 0));
}

#[test]
fn a_snapshot_whose_holdings_cannot_be_read_says_so() {
    let r = dhan_importers::parse_paasa_snapshot_text(
        "Weekly snapshot\n12 December 2026 - 19 December 2026\nDirect Investing\nVOO $669.000 avg. (+3.43%)",
    );
    assert_eq!(r.account.len(), 0);
    assert_eq!(r.warnings.len(), 1);
}

#[test]
fn a_fill_time_before_year_one_in_new_york_is_an_error_where_python_stopped() {
    let text = "Filled at 1 Jan 0001 10:00 am";
    assert!(dhan_importers::PaasaOrderImporter::required_months(text.as_bytes()).is_err());
}

#[test]
fn a_snapshot_quantity_of_commas_alone_is_an_error() {
    // Python stopped here; a holding must not go missing without a word.
    let r = dhan_importers::parse_paasa_snapshot_text(
        "1 December 2026 - 8 December 2026\nFund $1.000\n, $1.000 $1.000\nVOO $1.000 avg.",
    );
    assert_eq!(r.account.len(), 0);
    assert_eq!(r.errors.len(), 1);
}

#[test]
fn long_security_names_are_cut() {
    let text = ORDER.replace("Vanguard S&P 500 ETF", &"\u{20000}".repeat(1_000));
    let r = order(&text, r#"{"2026-06": 85.0}"#);
    assert!(r.transactions[0].notes.as_deref().expect("notes").len() < 700);
}
