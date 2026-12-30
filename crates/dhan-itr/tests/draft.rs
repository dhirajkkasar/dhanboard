//! Ported from the Python tests of how foreign holdings enter a return's draft. Made up.
#![allow(clippy::unwrap_used, clippy::needless_pass_by_value)]

use dhan_itr::draft::{PortfolioFacts, ReturnDraft, TaxSummary, assemble_draft};
use dhan_itr::foreign::ForeignHolding;
use dhan_itr::input::ReturnInput;
use dhan_rules::FxRates;
use serde_json::{Value, json};

fn holding() -> ForeignHolding {
    serde_json::from_value(json!({
        "asset_id": 1, "name": "ACME", "identifier": "ACME", "units_opening": 10.0, "units_closing": 10.0,
        "first_acquired": "2023-03-01", "initial_inr": 1000.0, "gross_proceeds_inr": 0.0
    }))
    .unwrap()
}

fn draft(holdings: &[ForeignHolding], extra: Value) -> ReturnDraft {
    let mut doc = json!({"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27",
                         "salary": [{"gross_salary": 1_000_000.0}]});
    for (k, v) in extra.as_object().unwrap() {
        doc[k] = v.clone();
    }
    let inp: ReturnInput = serde_json::from_value(doc).unwrap();
    assemble_draft(
        &inp,
        &TaxSummary::default(),
        holdings,
        &PortfolioFacts::default(),
        FxRates::bundled(),
    )
    .unwrap()
}

#[test]
fn an_unsold_holding_forces_itr2_and_blocks_generation() {
    let d = draft(&[holding()], json!({}));
    assert_eq!(d.form, "ITR2");
    assert!(
        d.blockers
            .iter()
            .any(|b| b.contains("ACME") && b.contains("Schedule FA"))
    );
    assert!(d.blockers.iter().all(|b| d.warnings.contains(b)));
}

#[test]
fn complete_details_clear_the_block_and_take_known_facts() {
    let ov = json!({"foreign": {"fa_asset_overrides": [{"asset": "ACME", "entity": "Acme Inc", "peak": 2000.0, "closing": 1800.0}]}});
    let d = draft(&[holding()], ov);
    assert!(d.blockers.is_empty(), "{:?}", d.blockers);
    let row = &d.foreign_assets[0];
    assert_eq!(
        (row.entity.as_str(), row.initial, row.acquire_date.as_str()),
        ("Acme Inc", 1000.0, "2023-03-01")
    );
    for missing in [json!({"peak": 2000.0}), json!({"closing": 1800.0})] {
        let mut ov = missing;
        ov["asset"] = json!("ACME");
        let d = draft(
            &[holding()],
            json!({"foreign": {"fa_asset_overrides": [ov]}}),
        );
        assert!(d.blockers.iter().any(|b| b.contains("ACME")));
    }
}

#[test]
fn dividends_without_assets_non_residents_and_addresses() {
    let d = draft(&[], json!({"foreign": {"dividends": 147.0}}));
    assert!(
        d.blockers
            .iter()
            .any(|b| b.to_lowercase().contains("dividend"))
    );
    assert_eq!(
        draft(&[holding()], json!({"residential_status": "NRI"})).blockers,
        Vec::<String>::new()
    );
    let row = json!({"asset": "ACME", "entity": "Acme Inc", "peak": 2000.0, "closing": 1800.0});
    let flagged = draft(
        &[holding()],
        json!({"foreign": {"fa_asset_overrides": [row.clone()]}}),
    );
    assert!(
        flagged
            .warnings
            .iter()
            .any(|w| w.contains("Acme Inc") && w.contains("address"))
    );
    let mut full = row;
    full["address"] = json!("1 Example St");
    full["zip_code"] = json!("19801");
    let d = draft(
        &[holding()],
        json!({"foreign": {"fa_asset_overrides": [full]}}),
    );
    assert!(!d.warnings.iter().any(|w| w.contains("Schedule FA")));
}

fn attempt(
    holdings: &[ForeignHolding],
    extra: Value,
    summary: Value,
) -> Result<ReturnDraft, String> {
    let mut doc = json!({"member_id": 1, "fy_label": "2025-26", "ay_label": "2026-27"});
    for (k, v) in extra.as_object().unwrap() {
        doc[k] = v.clone();
    }
    let inp: ReturnInput = serde_json::from_value(doc).unwrap();
    let summary: TaxSummary = serde_json::from_value(summary).unwrap();
    assemble_draft(
        &inp,
        &summary,
        holdings,
        &PortfolioFacts::default(),
        FxRates::bundled(),
    )
    .map_err(|e| e.to_string())
}

/// Cases the reviews found.
#[test]
fn figures_that_cannot_be_filed_are_refused() {
    for peak in [json!("inf"), json!("nan"), json!("1e400")] {
        let ov = json!({"foreign": {"fa_asset_overrides": [{"asset": "ACME", "peak": peak, "closing": "1"}]}});
        let err = attempt(&[holding()], ov, json!({})).unwrap_err();
        assert_eq!(
            err,
            "Schedule FA: the peak of 'ACME' is not a usable figure"
        );
    }
    let sale = json!({"stcg": {"assets": [{"gain": 100.0, "dated": [["2026-04-02", 100.0]]}]}});
    assert_eq!(
        attempt(&[], json!({}), sale).unwrap_err(),
        "2026-04-02 is outside the financial year"
    );
    let usd = json!({"foreign": {"fa_asset_overrides": [{"asset": "ACME", "peak": 10, "closing": 5, "currency": "usd", "fx_rate": "84"}]}});
    let d = attempt(&[holding()], usd, json!({})).unwrap();
    assert_eq!(
        (d.foreign_assets[0].peak, d.foreign_assets[0].closing),
        (840.0, 420.0)
    );
}

#[test]
fn a_foreign_account_needs_all_its_details() {
    let part = json!({"foreign_accounts": [{"institution": "Sample Brokerage", "peak": 10.0}]});
    let d = draft(&[], part.clone());
    assert_eq!(d.form, "ITR2");
    for what in [
        "address",
        "ZIP code",
        "account number",
        "date it was opened",
    ] {
        assert!(
            d.blockers
                .iter()
                .any(|b| b.contains(what) && b.contains("Sample Brokerage")),
            "{what}: {:?}",
            d.blockers
        );
    }
    let full = json!([{
        "institution": "Sample Brokerage", "address": "1 Example St", "zip_code": "19801",
        "account_number": "TEST-1", "opened": "2021-02-01", "peak": 229_680.0,
        "closing": 200_970.0, "gross_paid": 500.0, "nature": "D"
    }]);
    let d = draft(&[], json!({"foreign_accounts": full}));
    assert!(d.blockers.is_empty(), "{:?}", d.blockers);
    let a = &d.foreign_accounts[0];
    assert_eq!((a.status.as_str(), a.nature.as_str()), ("OWNER", "D"));
    assert!(!format!("{a:?}").contains("TEST-1"));
    // Opened after the calendar year; and somebody who owes no Schedule FA.
    let mut late = full.clone();
    late[0]["opened"] = json!("2026-02-01");
    let d = draft(&[], json!({"foreign_accounts": late}));
    assert!(d.blockers.iter().any(|b| b.contains("later return")));
    let away = draft(
        &[],
        json!({"foreign_accounts": part["foreign_accounts"], "residential_status": "NRI"}),
    );
    assert!(away.foreign_accounts.is_empty() && away.blockers.is_empty());
}
