//! The Python suite's tests of the NPS statement PDF, fixed deposit advice and contract note
//! importers (`test_contract_note_importer.py`, and the importer halves of
//! `test_nps_pdf_import.py` and `test_fd_advice_import.py`), on the same made-up files
//! (`tools/parity/reference/c6`).

use std::path::Path;

use dhan_domain::{AssetType, TxnType};
use dhan_importers::{ImportOptions, ImportResult, Registry};
use jiff::civil::date;

fn read(source: &str, name: &str) -> ImportResult {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/parity/reference/c6")
        .join(format!("{name}.pdf"));
    Registry::standard()
        .get(source, "pdf", &ImportOptions::default())
        .expect("registered")
        .parse(&std::fs::read(path).expect("pdf"))
}

#[test]
fn contract_note_trades_get_the_tradebooks_ids() {
    let r = read("zerodha", "note0");
    assert_eq!((r.errors.len(), r.warnings.len()), (0, 0));
    let [buy, sale, gold] = r.transactions.as_slice() else {
        panic!("three trades")
    };
    assert_eq!(
        (
            buy.asset_name.as_str(),
            buy.isin.as_deref(),
            buy.asset_type,
            buy.txn_type
        ),
        (
            "ACME",
            Some("INE000A01011"),
            AssetType::StockIn,
            TxnType::Buy
        )
    );
    assert_eq!(
        (buy.date, buy.units, buy.price_per_unit, buy.amount_inr),
        (date(2026, 12, 22), Some(10.0), Some(100.5), -1005.0)
    );
    assert_eq!(buy.txn_id, "zerodha_v2_2001_20261222_BUY");
    assert_eq!(buy.former_txn_id.as_deref(), Some("zerodha_2001"));
    assert_eq!(
        (sale.txn_type, sale.units, sale.amount_inr),
        (TxnType::Sell, Some(4.0), 1000.0)
    );
    assert_eq!(gold.asset_type, AssetType::Gold);
    assert_eq!(read("zerodha", "note1").transactions.len(), 5);
    assert_eq!(
        read("zerodha", "note2").transactions[0].asset_name,
        "BAJAJ-AUTO"
    );
}

#[test]
fn what_a_contract_note_leaves_in_doubt_is_said() {
    for (name, said) in [
        ("note3", "not a trade in shares"),
        ("note4", "bought and sold on the same day"),
        ("note5", "brokerage"),
        ("note5", "remark"),
        ("note6", "do not add up"),
    ] {
        let r = read("zerodha", name);
        assert!(
            r.errors.is_empty() && r.warnings.iter().any(|w| w.contains(said)),
            "{name}"
        );
    }
    assert_ne!(read("zerodha", "note7").errors.len(), 0);
    assert_ne!(read("zerodha", "bad_zerodha1").errors.len(), 0);
}

#[test]
fn nps_statements_in_either_layout_read_alike() {
    for name in ["nps0", "nps1", "nps2", "nps3"] {
        let r = read("nps", name);
        assert_eq!((r.transactions.len(), r.warnings.len()), (6, 0), "{name}");
    }
    let r = read("nps", "nps4");
    assert!(r.warnings.len() == 1 && r.warnings[0].contains("SBI PENSION FUND SCHEME C"));
    let r = read("nps", "nps5");
    assert!(r.warnings.len() == 1 && r.warnings[0].contains("6.9800"));
    assert!(
        read("nps", "nps6")
            .transactions
            .iter()
            .all(|t| t.notes.as_deref().is_some_and(|n| n.starts_with("Tier II")))
    );
}

#[test]
fn deposit_advices_give_the_deposit_and_its_contribution() {
    let r = read("sbi_fd", "sbi_fd0");
    let d = r.deposit.as_ref().expect("a deposit");
    assert_eq!(
        (d.bank.as_str(), d.account.as_str()),
        ("SBI", "12345678901")
    );
    assert_eq!(
        (d.principal_inr, d.rate_pct, d.maturity_inr),
        (100_000.0, 6.8, 114_394.0)
    );
    assert_eq!(
        (d.start_date, d.maturity_date),
        (date(2025, 1, 10), date(2027, 1, 8))
    );
    let t = &r.transactions[0];
    assert_eq!(
        (t.txn_type, t.amount_inr),
        (TxnType::Contribution, -100_000.0)
    );
    assert_eq!(t.asset_name, "SBI FD 8901 (10 Jan 2025)");
    assert!(t.txn_id.starts_with("fd_"));
    assert!(read("sbi_fd", "sbi_fd2").warnings[0].contains("does not fit the rate and dates"));
    for (source, name) in [
        ("sbi_fd", "sbi_fd3"),
        ("icici_fd", "icici_fd6"),
        ("hdfc_fd", "hdfc_fd9"),
    ] {
        assert!(
            read(source, name).errors[0].contains("pays out interest"),
            "{name}"
        );
    }
    assert!(read("icici_fd", "icici_fd5").deposit.is_some());
    assert!(read("hdfc_fd", "hdfc_fd8").deposit.is_some());
    assert!(read("hdfc_fd", "hdfc_fd10").deposit.is_some());
    assert_eq!(
        read("sbi_fd", "bad_sbi_fd1").errors,
        ["The layout of this SBI FD advice was not recognised."]
    );
}

#[test]
fn a_maturity_past_a_floats_range_passes_unremarked_as_in_python() {
    use dhan_importers::{Bank, FdAdviceImporter};
    let text = "e-Special Term Deposit Advice\n\
                00000012345678901 1 Year(s) 16000000000000000000000000000000000000000% INR 10/01/2025 08/01/2027 INR\n\
                11 Month(s) 10000000000.00 20000000000.00";
    let r = FdAdviceImporter::new(Bank::Sbi).parse_text(Some(text));
    assert_eq!(
        (r.errors.len(), r.warnings.len(), r.transactions.len()),
        (0, 0, 1)
    );
}
