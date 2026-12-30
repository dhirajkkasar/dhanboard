//! Schedule FA worked out from the portfolio: a row for each vesting, and the account they are
//! held in. A made-up person, company and broker.

use std::collections::BTreeMap;
use std::sync::Arc;

use dhan_domain::{Asset, AssetClass, AssetType, Member, Paise, Pan, Txn, TxnType};
use dhan_itr::foreign::MarketHistory;
use dhan_ports::{Repos, Store};
use dhan_services::ServiceError;
use dhan_services::itr::{ForeignMarket, ItrArchive, ItrService};
use dhan_store::{Database, SqliteStore};
use dhan_testkit::fakes::FixedClock;
use jiff::ToSpan;
use jiff::civil::{Date, date};
use serde_json::{Value, json};

/// $105 and ₹87 every day, and a dollar a share on 10 June.
struct Flat;

fn every_day<T>(v: T) -> Vec<(Date, T)>
where
    T: Copy,
{
    (0..400)
        .map(|i| {
            let day = date(2024, 12, 20).checked_add(i.days()).expect("day");
            (day, v)
        })
        .collect()
}

impl ForeignMarket for Flat {
    fn history(&self, symbol: &str, _: Date) -> Result<MarketHistory, String> {
        assert_eq!(symbol, "EXMP");
        Ok(MarketHistory {
            closes: every_day(105.0),
            dividends: vec![(date(2025, 6, 10), 1.0)],
            name: "Example Corp".into(),
            address: "1 Example St".into(),
            zip_code: "19801".into(),
            ..MarketHistory::default()
        })
    }
    fn usd_rates(&self) -> Result<BTreeMap<Date, f64>, String> {
        Ok(every_day(87.0).into_iter().collect())
    }
}

fn write<T>(s: &SqliteStore, work: impl FnOnce(&mut dyn Repos) -> Result<T, ServiceError>) -> T {
    s.write(work).expect("write")
}

fn txn(asset_id: i64, id: &str, day: Date, kind: TxnType, units: f64, dollars: f64) -> Txn {
    #[allow(clippy::cast_possible_truncation)]
    let paise = (units * dollars * 80.0 * 100.0) as i64;
    Txn {
        id: 0,
        txn_id: id.into(),
        asset_id,
        kind,
        date: day,
        units: Some(units),
        price_per_unit: Some(dollars),
        forex_rate: Some(80.0),
        amount: Paise(if kind == TxnType::Sell { paise } else { -paise }),
        charges: Paise::ZERO,
        lot_id: None,
        notes: None,
    }
}

/// Asha with two vestings of Example Corp, and her return for 2025-26.
fn asha() -> (ItrService<SqliteStore>, Arc<SqliteStore>, i64, i64) {
    let clock = Arc::new(FixedClock("2026-12-20T06:30:00Z".parse().expect("time")));
    let s = Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        clock.clone(),
    ));
    let (me, asset) = write(&s, |r| {
        let me = r.create_member(&Member {
            id: 0,
            pan: "ABCPE1234F".parse::<Pan>().expect("pan"),
            name: "Asha".into(),
            is_default: true,
        })?;
        let a = r.create_asset(&Asset {
            id: 0,
            member_id: Some(me.id),
            name: "EXMP".into(),
            identifier: Some("EXMP".into()),
            mfapi_scheme_code: None,
            scheme_category: None,
            asset_type: AssetType::StockUs,
            asset_class: AssetClass::Equity,
            currency: "USD".into(),
            is_active: true,
            notes: None,
        })?;
        let id = a.row.id;
        r.create_txn(&txn(
            id,
            "v1",
            date(2025, 3, 15),
            TxnType::Vest,
            10.0,
            100.0,
        ))?;
        r.create_txn(&txn(
            id,
            "v2",
            date(2025, 9, 15),
            TxnType::Vest,
            12.0,
            110.0,
        ))?;
        Ok((me.id, id))
    });
    let itr = ItrService::new(
        Arc::clone(&s),
        clock,
        Some(Arc::new(Flat)),
        ItrArchive::default(),
    );
    let ret = itr.prepare(me, "2025-26").expect("return").row.id;
    (itr, s, ret, asset)
}

fn fill(itr: &ItrService<SqliteStore>, id: i64) -> (Value, Vec<String>) {
    let (inp, notes) = itr.fill_foreign_values(id).expect("filled");
    (serde_json::to_value(inp).expect("json"), notes)
}

fn rows(inp: &Value) -> &Vec<Value> {
    inp["foreign"]["fa_asset_overrides"]
        .as_array()
        .expect("rows")
}

const ACCOUNT: &str = "Sample Brokerage";

fn account() -> Value {
    json!({"foreign_accounts": [{
        "institution": ACCOUNT, "address": "2 Example St", "zip_code": "19801",
        "account_number": "TEST-1", "opened": "2021-02-01"
    }]})
}

#[test]
fn each_vesting_is_a_row_and_the_account_is_filled() {
    let (itr, _, id, _) = asha();
    let (inp, notes) = fill(&itr, id);
    let got: Vec<_> = rows(&inp)
        .iter()
        .map(|r| {
            json!([
                r["entity"],
                r["acquire_date"],
                r["initial"],
                r["peak"],
                r["closing"],
                r["gross_paid"]
            ])
        })
        .collect();
    assert_eq!(
        got,
        [
            json!(["Example Corp", "2025-03-15", 87_000, 91_350, 91_350, 870]),
            // Worth more on the day it vested than at any later close.
            json!(["Example Corp", "2025-09-15", 114_840, 114_840, 109_620, 0]),
        ]
    );
    assert!(notes.iter().any(|n| n.contains("Table A2")), "{notes:?}");

    itr.update_input(id, &account()).expect("account");
    let (inp, _) = fill(&itr, id);
    let a = &inp["foreign_accounts"][0];
    // Best on the day of the second vesting, at what that one cost.
    assert_eq!(a["peak"], json!(91_350.0 + 114_840.0));
    assert_eq!(a["closing"], json!(22.0 * 105.0 * 87.0));
    assert_eq!(
        (&a["gross_paid"], &a["nature"]),
        (&json!(870.0), &json!("D"))
    );

    let draft = itr.assemble(id).expect("draft");
    let about_shares = |b: &&String| b.contains("Schedule FA");
    assert_eq!(draft.blockers.iter().find(about_shares), None);
    assert_eq!(draft.foreign_assets.len(), 2);
    assert_eq!(draft.foreign_accounts[0].institution, ACCOUNT);
}

#[test]
fn working_it_out_again_keeps_what_was_typed() {
    let (itr, s, id, asset) = asha();
    itr.update_input(id, &account()).expect("account");
    let (mut inp, _) = fill(&itr, id);
    // A figure of one vesting, and cash added to the account.
    for (row, key, v) in [
        (0, "closing", json!(99_999)),
        (1, "address", json!("9 Typed Rd")),
    ] {
        let r = &mut inp["foreign"]["fa_asset_overrides"][row];
        r[key] = v;
        let kept: Vec<Value> = r["derived"]
            .as_array()
            .expect("derived")
            .iter()
            .filter(|k| **k != key)
            .cloned()
            .collect();
        r["derived"] = json!(kept);
    }
    inp["foreign_accounts"][0]["peak"] = json!(500_000.0);
    inp["foreign_accounts"][0]["derived"] = json!(["closing", "gross_paid"]);
    itr.update_input(
        id,
        &json!({"foreign": inp["foreign"], "foreign_accounts": inp["foreign_accounts"]}),
    )
    .expect("typed");
    write(&s, |r| {
        r.create_txn(&txn(
            asset,
            "s1",
            date(2025, 11, 3),
            TxnType::Sell,
            10.0,
            105.0,
        ))?;
        r.create_txn(&txn(
            asset,
            "v3",
            date(2025, 12, 1),
            TxnType::Vest,
            1.0,
            105.0,
        ))?;
        Ok(())
    });
    let (inp, _) = fill(&itr, id);
    let r = rows(&inp);
    assert_eq!(r.len(), 3);
    assert_eq!(r[0]["closing"], 99_999);
    // SBI's 87 of that day, not the 80 the sale was recorded at.
    assert_eq!(r[0]["gross_proceeds"], 91_350);
    assert_eq!(r[1]["address"], "9 Typed Rd");
    assert_eq!(r[2]["acquire_date"], "2025-12-01");
    let a = &inp["foreign_accounts"][0];
    assert_eq!(a["peak"], 500_000.0);
    assert_eq!(a["closing"], json!(13.0 * 105.0 * 87.0));
    assert_eq!(
        (&a["gross_paid"], &a["nature"]),
        (&json!(91_350.0), &json!("S"))
    );
}

#[test]
fn one_row_with_the_persons_own_figures_stays_one() {
    let (itr, _, id, _) = asha();
    let own = json!({"foreign": {"fa_asset_overrides": [{"asset": "EXMP", "country": "UNITED STATES OF AMERICA", "peak": 5}]}});
    itr.update_input(id, &own).expect("typed");
    let (inp, _) = fill(&itr, id);
    assert_eq!(rows(&inp).len(), 1);
    assert_eq!(rows(&inp)[0]["peak"], 5);
    // One the app filled whole, before each vesting had its row, becomes a row for each.
    let filled = json!({"foreign": {"fa_asset_overrides": [{
        "asset": "EXMP", "country": "UNITED STATES OF AMERICA", "entity": "My name for it", "peak": 5, "closing": 5,
        "derived": ["peak", "closing"]
    }]}});
    itr.update_input(id, &filled).expect("filled before");
    let (inp, _) = fill(&itr, id);
    assert_eq!(rows(&inp).len(), 2);
    assert_eq!(rows(&inp)[1]["entity"], "My name for it");
}

#[test]
fn the_account_carries_over_without_its_figures() {
    let (itr, s, id, _) = asha();
    let mut with = account();
    with["foreign_accounts"][0]["peak"] = json!(7.0);
    itr.update_input(id, &with).expect("account");
    let me = s
        .read(|r| r.itr_return(id))
        .expect("read")
        .expect("return")
        .row
        .member_id;
    let next = itr.prepare(me, "2026-27").expect("next year").row;
    let inp: Value = serde_json::from_str(&next.input_json.expect("input")).expect("json");
    let a = &inp["foreign_accounts"][0];
    assert_eq!(
        (&a["account_number"], &a["peak"]),
        (&json!("TEST-1"), &json!(0.0))
    );
}
