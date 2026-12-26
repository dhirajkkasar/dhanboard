//! The importer core: registry, pipeline, deduplication, rate checks and trade IDs, as
//! `tests/unit/test_importer_registry.py`, `test_import_pipeline.py` and
//! `test_exchange_rate_validation_helper.py` check them in the Python app.

use std::collections::HashSet;

use dhan_domain::{AssetType, TxnType};
use dhan_importers::{
    Deduplicator, Entry, Format, ImportError, ImportOptions, ImportResult, Importer, KnownIds,
    MonthHints, ParsedTransaction, Pipeline, Registry, Source, StoreDeduplicator, StoredTxn,
    StoredTxns, UNOPENABLE, Validation, asset_type_of, parse_exchange_rates_json,
    parse_tax_statement, pdf_text, required_months, trade_ids, validate_exchange_rates,
};
use jiff::civil::{Date, date};
use serde_json::json;

fn txn(id: &str, day: Date) -> ParsedTransaction {
    let mut t = ParsedTransaction::new(
        Source::Zerodha,
        AssetType::StockIn,
        "Test",
        "TEST",
        TxnType::Buy,
        day,
    );
    t.amount_inr = -10_000.0;
    id.clone_into(&mut t.txn_id);
    t
}

fn with(txns: Vec<ParsedTransaction>) -> ImportResult {
    let mut r = ImportResult::new(Source::Zerodha);
    r.transactions = txns;
    r
}

/// Returns what it was made with; its check fails when told to.
struct Fake {
    errors: Vec<String>,
    check: Validation,
    ids: Vec<&'static str>,
}

impl Importer for Fake {
    fn source(&self) -> Source {
        Source::Zerodha
    }
    fn asset_type(&self) -> AssetType {
        AssetType::StockIn
    }
    fn format(&self) -> Format {
        Format::Csv
    }
    fn parse(&self, _file: &[u8]) -> ImportResult {
        let mut r = with(
            self.ids
                .iter()
                .map(|id| txn(id, date(2024, 1, 1)))
                .collect(),
        );
        r.errors.clone_from(&self.errors);
        r
    }
    fn validate(&self, _result: &ImportResult) -> Validation {
        self.check.clone()
    }
}

fn registry(make: fn(&ImportOptions) -> Box<dyn Importer>) -> Registry {
    Registry::with(vec![Entry {
        source: Source::Zerodha,
        format: Format::Csv,
        make,
    }])
}

fn two_rows(_: &ImportOptions) -> Box<dyn Importer> {
    Box::new(Fake {
        errors: vec![],
        check: Validation::ok(),
        ids: vec!["existing_id", "new_id"],
    })
}

#[test]
fn registry_finds_by_source_and_format_and_names_what_it_has() {
    let reg = registry(two_rows);
    let importer = reg
        .get("zerodha", "csv", &ImportOptions::default())
        .expect("as set up");
    assert_eq!(importer.source(), Source::Zerodha);
    assert_eq!(reg.list_registered(), [("zerodha", "csv")]);
    let err = reg
        .get("groww", "csv", &ImportOptions::default())
        .err()
        .expect("as set up");
    assert_eq!(
        err.to_string(),
        "No importer for source='groww' format='csv'. Registered: [('zerodha', 'csv')]"
    );
    assert_eq!(
        Registry::standard().list_registered(),
        [
            ("cas", "pdf"),
            ("cdsl", "pdf"),
            ("epf", "pdf"),
            ("fidelity_closed", "csv"),
            ("fidelity_open", "csv"),
            ("hdfc_fd", "pdf"),
            ("ibkr", "csv"),
            ("icici_fd", "pdf"),
            ("mfcentral", "pdf"),
            ("nps", "csv"),
            ("nps", "pdf"),
            ("paasa", "pdf"),
            ("paasa_order", "txt"),
            ("ppf", "csv"),
            ("sbi_fd", "pdf"),
            ("zerodha", "csv"),
            ("zerodha", "pdf")
        ]
    );
}

#[test]
fn pipeline_parses_and_leaves_out_stored_rows() {
    let reg = registry(two_rows);
    let none = KnownIds::default();
    let result = Pipeline::new(&reg, &none)
        .run("zerodha", "csv", b"data", &ImportOptions::default())
        .expect("as set up");
    assert_eq!(result.transactions.len(), 2);

    let known = KnownIds::new(HashSet::from(["existing_id".to_owned()]));
    let result = Pipeline::new(&reg, &known)
        .run("zerodha", "csv", b"data", &ImportOptions::default())
        .expect("as set up");
    assert_eq!(result.transactions.len(), 1);
    assert_eq!(result.transactions[0].txn_id, "new_id");
    assert_eq!(result.duplicate_count, 1);
}

#[test]
fn parse_errors_block_the_preview_even_when_the_check_passes() {
    fn broken(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(Fake {
            errors: vec!["bad row".into(), "bad row".into(), "no date".into()],
            check: Validation {
                is_valid: true,
                errors: vec!["no date".into()],
                required_inputs: None,
            },
            ids: vec![],
        })
    }
    let reg = registry(broken);
    let err = Pipeline::new(&reg, &KnownIds::default())
        .run("zerodha", "csv", b"", &ImportOptions::default())
        .unwrap_err();
    assert_eq!(err.to_string(), "no date; bad row");
}

#[test]
fn a_failed_check_names_the_months_it_needs() {
    fn silent(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(Fake {
            errors: vec![],
            check: Validation {
                is_valid: false,
                errors: vec![],
                required_inputs: None,
            },
            ids: vec![],
        })
    }
    fn rates(_: &ImportOptions) -> Box<dyn Importer> {
        Box::new(Fake {
            errors: vec![],
            check: Validation::failed(
                "Missing exchange_rates for months: 2024-09",
                Some(MonthHints {
                    required_months: vec!["2024-09".into(), "2025-03".into()],
                    provided_months: vec![],
                }),
            ),
            ids: vec![],
        })
    }
    let reg = registry(rates);
    let err = Pipeline::new(&reg, &KnownIds::default())
        .run("zerodha", "csv", b"", &ImportOptions::default())
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "Missing exchange_rates for months: 2024-09 (required_months: 2024-09, 2025-03; provided_months: none)"
    );
    let ImportError::Invalid {
        errors,
        required_inputs,
        ..
    } = err
    else {
        panic!("not a check failure")
    };
    assert_eq!(errors.len(), 1);
    assert_eq!(required_inputs.expect("as set up").required_months.len(), 2);

    let reg = registry(silent);
    let err = Pipeline::new(&reg, &KnownIds::default())
        .run("zerodha", "csv", b"", &ImportOptions::default())
        .unwrap_err();
    assert_eq!(err.to_string(), "Validation failed");
}

#[test]
fn deduplication_counts_stored_rows_and_repeats_within_the_file() {
    let known = KnownIds::new(HashSet::from(["a".to_owned()]));
    let mut result = with(vec![
        txn("a", date(2024, 3, 1)),
        txn("b", date(2024, 1, 5)),
        txn("b", date(2024, 2, 1)),
        txn("c", date(2023, 12, 31)),
    ]);
    result.notices.push("kept".into());
    result.ticker = "AMZN".into();
    let out = known.filter_duplicates(result);
    let ids: Vec<&str> = out.transactions.iter().map(|t| t.txn_id.as_str()).collect();
    assert_eq!(ids, ["b", "c"]);
    assert_eq!(out.duplicate_count, 2);
    assert_eq!(out.notices, ["kept", "2 duplicate transaction(s) skipped"]);
    assert_eq!(out.recognised.len(), 1);
    assert_eq!(out.all_txn_ids, ["a", "b", "b", "c"]);
    assert_eq!(out.period_start, Some(date(2023, 12, 31)));
    assert_eq!(out.period_end, Some(date(2024, 3, 1)));
    assert_eq!(out.ticker, "AMZN");

    let empty = KnownIds::default().filter_duplicates(with(vec![]));
    assert_eq!((empty.duplicate_count, empty.period_start), (0, None));
    assert_eq!(empty.notices, Vec::<String>::new());
}

struct Stored;

impl StoredTxns for Stored {
    fn find(&self, txn_id: &str) -> Option<StoredTxn> {
        let row = |txn_type| {
            Some(StoredTxn {
                date: date(2024, 1, 1),
                txn_type,
            })
        };
        match txn_id {
            "stored" => row(TxnType::Sell),
            "zerodha_42" => row(TxnType::Buy),
            _ => None,
        }
    }
}

#[test]
fn a_row_stored_under_its_former_id_counts_only_with_the_same_date_and_type() {
    let dedup = StoreDeduplicator::new(Stored);
    let mut same = txn("zerodha_v2_42_20240101_BUY", date(2024, 1, 1));
    same.former_txn_id = Some("zerodha_42".into());
    let mut other_day = same.clone();
    other_day.txn_id = "zerodha_v2_42_20240102_BUY".into();
    other_day.date = date(2024, 1, 2);
    let mut other_side = same.clone();
    other_side.txn_id = "zerodha_v2_42_20240101_SELL".into();
    other_side.txn_type = TxnType::Sell;
    let out = dedup.filter_duplicates(with(vec![
        txn("stored", date(2024, 5, 5)),
        same,
        other_day,
        other_side,
    ]));
    let ids: Vec<&str> = out.transactions.iter().map(|t| t.txn_id.as_str()).collect();
    assert_eq!(
        ids,
        ["zerodha_v2_42_20240102_BUY", "zerodha_v2_42_20240101_SELL"]
    );
    assert_eq!(out.recognised.len(), 2);
}

#[test]
fn exchange_rates_must_be_an_object_of_numbers_covering_every_month() {
    let result = with(vec![
        txn("x", date(2025, 3, 10)),
        txn("y", date(2024, 9, 1)),
    ]);
    assert_eq!(required_months(&result), ["2024-09", "2025-03"]);
    let check = |rates: Option<serde_json::Value>| validate_exchange_rates(&result, rates.as_ref());
    assert!(
        check(Some(
            json!({"2025-03": 86.5, "2024-09": 83, "2020-01": true})
        ))
        .is_valid
    );
    assert!(check(None).errors[0].contains("valid JSON"));
    assert!(check(Some(json!([1, 2]))).errors[0].contains("dictionary"));
    assert!(check(Some(json!({"2025-03": "86.5"}))).errors[0].contains("numbers"));
    assert!(check(Some(json!({"2025-03": null}))).errors[0].contains("numbers"));
    let missing = check(Some(json!({"2025-03": 86.5, "2023-01": 80.0})));
    assert_eq!(
        missing.errors,
        ["Missing exchange_rates for months: 2024-09"]
    );
    assert_eq!(
        missing.required_inputs,
        Some(MonthHints {
            required_months: vec!["2024-09".into(), "2025-03".into()],
            provided_months: vec!["2023-01".into(), "2025-03".into()],
        })
    );
    assert!(validate_exchange_rates(&with(vec![]), Some(&json!({}))).is_valid);
    assert_eq!(
        parse_exchange_rates_json(r#"{"2025-03": 86.5}"#),
        Some(json!({"2025-03": 86.5}))
    );
    assert_eq!(parse_exchange_rates_json("{not json"), None);
}

#[test]
fn indian_trades_are_named_by_symbol_and_dated_ids() {
    assert_eq!(asset_type_of(" sgbjun31 "), AssetType::Sgb);
    assert_eq!(asset_type_of("goldbees"), AssetType::Gold);
    assert_eq!(asset_type_of("INFY"), AssetType::StockIn);
    assert_eq!(
        trade_ids("zerodha", "1234", date(2024, 1, 5), "BUY"),
        ("zerodha_v2_1234_20240105_BUY".into(), "zerodha_1234".into())
    );
}

#[test]
fn a_file_that_is_not_a_pdf_gets_pythons_message() {
    assert_eq!(pdf_text(b"not a pdf").unwrap_err(), UNOPENABLE);
    assert_eq!(
        parse_tax_statement(b"").unwrap_err().to_string(),
        UNOPENABLE
    );
}
