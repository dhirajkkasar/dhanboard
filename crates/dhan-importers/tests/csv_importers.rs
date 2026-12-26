//! The Python suite's tests of the CSV importers, on the same made-up samples
//! (`tools/parity/reference/csv`).

use std::collections::HashSet;
use std::path::Path;

use dhan_domain::{AssetType, TxnType};
use dhan_importers::{ImportOptions, ImportResult, Importer, Registry};
use jiff::civil::date;

fn sample(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/parity/reference/csv")
        .join(format!("{name}.csv"));
    std::fs::read(path).expect("sample")
}

fn importer(source: &str, user_inputs: Option<&str>) -> Box<dyn Importer> {
    let options = ImportOptions {
        filename: String::new(),
        user_inputs: user_inputs.map(str::to_owned),
    };
    Registry::standard()
        .get(source, "csv", &options)
        .expect("registered")
}

fn parse(source: &str, file: &[u8], user_inputs: Option<&str>) -> ImportResult {
    importer(source, user_inputs).parse(file)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * b.abs().max(1.0)
}

fn unique_ids(r: &ImportResult) -> bool {
    let ids: HashSet<&str> = r.transactions.iter().map(|t| t.txn_id.as_str()).collect();
    ids.len() == r.transactions.len()
}

// Zerodha

#[test]
fn zerodha_maps_buys_and_sells() {
    let r = parse("zerodha", &sample("zerodha_tradebook"), None);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.transactions.len(), 5);
    let tcs = r
        .transactions
        .iter()
        .find(|t| t.asset_name == "TCS")
        .expect("TCS");
    assert_eq!(tcs.isin.as_deref(), Some("INE467B01029"));
    assert_eq!(tcs.txn_type, TxnType::Buy);
    assert_eq!((tcs.units, tcs.price_per_unit), (Some(2.0), Some(3000.0)));
    assert!(close(tcs.amount_inr, -6000.0));
    assert_eq!(tcs.asset_type, AssetType::StockIn);
    let adani = r
        .transactions
        .iter()
        .find(|t| t.txn_type == TxnType::Sell)
        .expect("a sale");
    assert_eq!(adani.asset_name, "ADANIENT");
    assert!(adani.amount_inr > 0.0);
    assert!(
        r.transactions
            .iter()
            .all(|t| t.source.as_str() == "zerodha")
    );
    assert!(unique_ids(&r));
}

#[test]
fn zerodha_ids_name_trade_date_and_side_and_keep_the_old_one() {
    let r = parse("zerodha", &sample("zerodha_tradebook"), None);
    let tcs = r
        .transactions
        .iter()
        .find(|t| t.asset_name == "TCS")
        .expect("TCS");
    let day = tcs.date.strftime("%Y%m%d");
    assert_eq!(tcs.txn_id, format!("zerodha_v2_10000001_{day}_BUY"));
    assert_eq!(tcs.former_txn_id.as_deref(), Some("zerodha_10000001"));
    let again = parse("zerodha", &sample("zerodha_tradebook"), None);
    let ids = |r: &ImportResult| {
        r.transactions
            .iter()
            .map(|t| t.txn_id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&r), ids(&again));
}

#[test]
fn zerodha_without_a_trade_number_has_no_former_id() {
    let file =
        b"symbol,isin,trade_date,trade_type,quantity,price\nTCS,INE467B01029,2024-01-05,buy,1,10\n";
    let r = parse("zerodha", file, None);
    let t = &r.transactions[0];
    assert!(t.former_txn_id.is_none() && !t.txn_id.starts_with("zerodha_v2_"));
}

// PPF

#[test]
fn ppf_reads_the_account_and_its_rows() {
    let r = parse("ppf", &sample("ppf_statement"), None);
    assert_eq!(r.source.as_str(), "ppf_csv");
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.transactions.len(), 3);
    for t in &r.transactions {
        assert_eq!(t.asset_identifier, "10000000001");
        assert_eq!(t.asset_name, "PPF - SBI");
        assert_eq!(t.asset_type, AssetType::Ppf);
        assert!(t.txn_id.starts_with("ppf_csv_"));
    }
    assert!(unique_ids(&r));
    let interest: Vec<_> = r
        .transactions
        .iter()
        .filter(|t| t.txn_type == TxnType::Interest)
        .collect();
    assert_eq!(interest.len(), 1);
    assert!(close(interest[0].amount_inr, 543.0));
    assert_eq!(interest[0].date, date(2013, 3, 31));
    let contributions: Vec<_> = r
        .transactions
        .iter()
        .filter(|t| t.txn_type == TxnType::Contribution)
        .collect();
    assert_eq!(contributions.len(), 2);
    assert!(contributions.iter().all(|t| t.amount_inr < 0.0));
}

#[test]
fn ppf_says_what_is_missing() {
    let has = |file: &[u8], what: &str| {
        parse("ppf", file, None)
            .errors
            .iter()
            .any(|e| e.to_lowercase().contains(what))
    };
    assert!(has(
        b"Date,Details,,,Ref,Debit,Credit,Balance\n01/01/2024,Test,,,,-,1000.00,1000.00\n",
        "account number"
    ));
    assert!(has(
        b"Account No  :  10000000001,,,,,,\n",
        "transaction table"
    ));
    assert!(has(
        b"Account No  :  10000000001,,,,,,\nIFSC Code  :  SBIN0000001,,,,,,\n\
          Date,Details,,,Ref No./Cheque No,Debit,Credit,Balance\n",
        "no transactions"
    ));
}

// NPS

#[test]
fn nps_tier_one_reads_contributions_billing_and_notes() {
    let r = parse("nps", &sample("nps_tier1"), None);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let contributions: Vec<_> = r
        .transactions
        .iter()
        .filter(|t| t.txn_type == TxnType::Contribution)
        .collect();
    assert_eq!(contributions.len(), 6);
    assert!(contributions.iter().all(|t| t.amount_inr < 0.0));
    assert!(
        contributions
            .iter()
            .all(|t| t.notes.as_deref().is_some_and(|n| n.contains('|')))
    );
    let schemes: HashSet<&str> = r
        .transactions
        .iter()
        .map(|t| t.asset_name.as_str())
        .collect();
    assert_eq!(schemes.len(), 3);
    let billing: Vec<_> = r
        .transactions
        .iter()
        .filter(|t| t.txn_type == TxnType::Billing)
        .collect();
    assert!(!billing.is_empty() && billing.iter().all(|t| t.amount_inr < 0.0));
    for t in &r.transactions {
        assert!(t.notes.as_deref().is_some_and(|n| n.starts_with("Tier I")));
        assert!(t.txn_id.starts_with("nps_") && t.txn_id.len() >= 68);
    }
    assert!(unique_ids(&r));
}

#[test]
fn nps_tier_two_without_contributions() {
    let r = parse("nps", &sample("nps_tier2"), None);
    assert!(
        !r.transactions
            .iter()
            .any(|t| t.txn_type == TxnType::Contribution)
    );
}

// Fidelity

const RATES: &str = r#""exchange_rates": {"2025-03": 86.5, "2025-06": 84.0, "2025-10": 85.0}"#;

fn fidelity(extra: &str) -> String {
    format!(r#"{{"ticker": "FAKE", {RATES}{extra}}}"#)
}

#[test]
fn fidelity_open_lots_vest_and_buy() {
    let inputs = fidelity("");
    let r = parse("fidelity_open", &sample("fidelity_open"), Some(&inputs));
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.transactions.len(), 2);
    let vest = r
        .transactions
        .iter()
        .find(|t| t.txn_type == TxnType::Vest)
        .expect("vest");
    assert!(close(vest.units.expect("units"), 40.0));
    assert!(close(vest.price_per_unit.expect("price"), 127.0));
    assert!(close(vest.forex_rate.expect("rate"), 86.5));
    assert!(close(vest.amount_inr, -5080.0 * 86.5));
    assert_eq!(vest.asset_identifier, "FAKE");
    let buy = r
        .transactions
        .iter()
        .find(|t| t.txn_type == TxnType::Buy)
        .expect("buy");
    assert!(close(buy.units.expect("units"), 25.0));
    assert!(close(buy.amount_inr, -3125.0 * 84.0));
    assert!(
        r.transactions
            .iter()
            .all(|t| t.txn_id.starts_with("fidelity_open_"))
    );
    assert_ne!(r.transactions[0].lot_id, r.transactions[1].lot_id);
}

#[test]
fn fidelity_open_checks_ticker_and_rates() {
    let open = importer("fidelity_open", Some(&format!("{{{RATES}}}")));
    assert!(
        !open
            .validate(&open.parse(&sample("fidelity_open")))
            .is_valid
    );
    let open = importer(
        "fidelity_open",
        Some(r#"{"ticker": "FAKE", "exchange_rates": {"2025-03": 86.5}}"#),
    );
    let r = open.parse(&sample("fidelity_open"));
    assert_ne!(r.errors.len(), 0);
    assert!(!open.validate(&r).is_valid);
}

#[test]
fn fidelity_closed_lots_pair_each_sale_with_its_acquisition() {
    let inputs = fidelity("");
    let r = parse("fidelity_closed", &sample("fidelity_closed"), Some(&inputs));
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.transactions.len(), 6);
    for pair in r.transactions.chunks(2) {
        assert_eq!(pair[0].lot_id, pair[1].lot_id);
        assert!(pair[0].date <= pair[1].date);
    }
    let (vest, sell) = (&r.transactions[0], &r.transactions[1]);
    assert_eq!(
        (vest.date, sell.date),
        (date(2025, 3, 10), date(2025, 3, 10))
    );
    assert!(close(vest.amount_inr + sell.amount_inr, 0.0));
    let (vest, sell) = (&r.transactions[2], &r.transactions[3]);
    assert_eq!(
        (vest.date, sell.date),
        (date(2025, 3, 10), date(2025, 10, 2))
    );
    assert_eq!(vest.txn_type, TxnType::Vest);
    assert!(close(vest.amount_inr, -635.0 * 86.5));
    assert!(close(sell.amount_inr, 775.0 * 85.0));
    assert!(close(sell.price_per_unit.expect("price"), 155.0));
    assert!(r.warnings.iter().any(|w| w.contains("2025-03-10")));
}

#[test]
fn fidelity_closed_sources_turn_a_lot_into_a_buy() {
    let inputs = fidelity(r#", "sources": {"2025-06-20": "SP"}"#);
    let r = parse("fidelity_closed", &sample("fidelity_closed"), Some(&inputs));
    let june: HashSet<TxnType> = r
        .transactions
        .iter()
        .filter(|t| t.date == date(2025, 6, 20))
        .map(|t| t.txn_type)
        .collect();
    assert_eq!(june, HashSet::from([TxnType::Buy, TxnType::Sell]));
    assert!(!r.warnings.iter().any(|w| w.contains("2025-06-20")));
    assert!(r.warnings.iter().any(|w| w.contains("2025-03-10")));
}

// IBKR

const IBKR_RATES: &str = r#"{"2026-04": 85.0, "2026-05": 86.0, "2026-08": 87.5}"#;

fn ibkr_lines(rows: &[usize]) -> Vec<u8> {
    let text = String::from_utf8(sample("ibkr_trades")).expect("text");
    let lines: Vec<&str> = text.lines().collect();
    let mut out = vec![lines[0]];
    out.extend(rows.iter().map(|&i| lines[i]));
    (out.join("\n") + "\n").into_bytes()
}

#[test]
fn ibkr_buys_and_sells_in_rupees() {
    let r = parse("ibkr", &ibkr_lines(&[1]), Some(IBKR_RATES));
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    let t = &r.transactions[0];
    assert_eq!(
        (t.asset_name.as_str(), t.asset_identifier.as_str()),
        ("AAPL", "AAPL")
    );
    assert_eq!(
        (t.asset_type, t.txn_type),
        (AssetType::StockUs, TxnType::Buy)
    );
    assert_eq!(t.date, date(2026, 5, 15));
    assert!(close(t.units.expect("units"), 5.0));
    assert!(close(t.forex_rate.expect("rate"), 86.0));
    assert!(close(t.amount_inr, -(1500.0 + 0.35) * 86.0));
    assert_eq!(t.txn_id, "ibkr_1000000001");
    let r = parse("ibkr", &ibkr_lines(&[3]), Some(IBKR_RATES));
    let t = &r.transactions[0];
    assert_eq!(t.txn_type, TxnType::Sell);
    assert!(close(t.amount_inr, (1600.0 - 0.35) * 87.5));
    let r = parse("ibkr", &ibkr_lines(&[2, 4]), Some(IBKR_RATES));
    assert!(
        r.transactions
            .iter()
            .all(|t| t.asset_type == AssetType::StockUs)
    );
    assert!(close(r.transactions[0].units.expect("units"), 0.5));
    assert_eq!(r.transactions[1].asset_name, "VOO");
}

#[test]
fn ibkr_needs_each_months_rate() {
    let r = parse("ibkr", &ibkr_lines(&[1, 2]), Some(r#"{"2026-05": 86.0}"#));
    assert_eq!(r.transactions.len(), 1);
    assert!(r.errors.iter().any(|e| e.contains("2026-04")));
    let bare = importer("ibkr", None);
    let check = bare.validate(&bare.parse(&ibkr_lines(&[1])));
    assert!(!check.is_valid && check.errors[0].contains("2026-05"));
    let rated = importer("ibkr", Some(r#"{"2026-05": 86.0}"#));
    assert!(rated.validate(&bare.parse(&ibkr_lines(&[1]))).is_valid);
}

#[test]
fn ibkr_refuses_other_currencies_and_skips_other_rows() {
    let text = String::from_utf8(ibkr_lines(&[1])).expect("text");
    let euro = text.replacen(",USD,1,", ",EUR,1,", 1);
    let r = parse("ibkr", euro.as_bytes(), Some(IBKR_RATES));
    assert_eq!(r.transactions.len(), 0);
    assert!(
        r.errors
            .iter()
            .any(|e| e.to_lowercase().contains("currency"))
    );
    let dividend = text.replace("ExchTrade", "Dividends");
    let r = parse("ibkr", dividend.as_bytes(), Some(IBKR_RATES));
    assert_eq!(r.transactions.len(), 0);
    assert!(r.warnings.iter().any(|w| w.to_lowercase().contains("skip")));
}
