//! The repositories on SQLite: the Python suite's repository tests
//! (`test_member_repo`, `test_unit_of_work`, `test_itr_return_repo`,
//! `test_tax_loss_carryforward_repo`, `test_cas_snapshot_repo`) and the orders and
//! behaviours the Python repositories had.

use std::collections::BTreeMap;
use std::sync::Arc;

use dhan_domain::{
    Asset, AssetClass, AssetType, Compounding, DepositType, Instrument, Member, Paise, Txn, TxnType,
};
use dhan_ports::{
    AllocationPlan, AssetFilter, CasSnapshot, Clock, Deposit, FamilyCategory, FamilyInfo, Goal,
    GoalAllocation, InboxFile, JobRun, LossType, PortfolioSnapshot, Price, RepoError, Repos, Store,
    TaxPayment, Valuation,
};
use dhan_store::{Database, SqliteStore};
use jiff::Timestamp;
use jiff::civil::date;

struct Fixed(Timestamp);

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        self.0
    }
}

fn store() -> SqliteStore {
    SqliteStore::new(
        Database::open_in_memory().expect("database"),
        Arc::new(Fixed("2026-12-20T09:30:00.123456Z".parse().expect("time"))),
    )
}

fn write<T>(store: &SqliteStore, work: impl FnOnce(&mut dyn Repos) -> Result<T, RepoError>) -> T {
    store.write(work).expect("written")
}

fn member(pan: &str, name: &str, is_default: bool) -> Member {
    Member {
        id: 0,
        pan: pan.parse().expect("pan"),
        name: name.to_owned(),
        is_default,
    }
}

fn fund(name: &str, member_id: Option<i64>) -> Asset {
    Asset {
        id: 0,
        member_id,
        name: name.to_owned(),
        identifier: Some(format!("ID-{name}")),
        mfapi_scheme_code: None,
        scheme_category: None,
        asset_type: AssetType::Mf,
        asset_class: AssetClass::Equity,
        currency: "INR".to_owned(),
        is_active: true,
        notes: None,
    }
}

fn buy(asset_id: i64, txn_id: &str, day: jiff::civil::Date, paise: i64) -> Txn {
    Txn {
        id: 0,
        txn_id: txn_id.to_owned(),
        asset_id,
        kind: TxnType::Buy,
        date: day,
        units: Some(1.5),
        price_per_unit: Some(10.25),
        forex_rate: None,
        amount: Paise(-paise),
        charges: Paise(0),
        lot_id: None,
        notes: None,
    }
}

// test_member_repo

#[test]
fn members_are_made_listed_and_found() {
    let db = store();
    let made = write(&db, |r| {
        r.create_member(&member("ABCPE1234F", "Asha", false))
    });
    assert!(made.id > 0);
    assert!(!made.is_default);
    assert_eq!(made.created_at.to_string(), "2026-12-20T09:30:00.123456Z");
    write(&db, |r| {
        r.create_member(&member("ABCPF1234G", "Spouse", true))
    });
    let all = write(&db, |r| r.members());
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].pan.as_str(), "ABCPE1234F");
    assert_eq!(
        write(&db, |r| r.member_by_pan("ABCPE1234F"))
            .expect("found")
            .name,
        "Asha"
    );
    assert!(write(&db, |r| r.member_by_pan("ABCPX1234F")).is_none());
    assert_eq!(
        write(&db, |r| r.default_member()).expect("default").name,
        "Spouse"
    );
}

#[test]
fn a_pan_is_one_members_only() {
    let db = store();
    write(&db, |r| {
        r.create_member(&member("ABCPE1234F", "Asha", false))
    });
    let again = db.write(|r| r.create_member(&member("ABCPE1234F", "Again", false)));
    assert!(matches!(again, Err(RepoError::Conflict(m)) if m.contains("members.pan")));
}

#[test]
fn addresses_are_kept_in_order_and_belong_to_one_member() {
    let db = store();
    let asha = write(&db, |r| {
        r.create_member(&member("ABCPE1234F", "Asha", false))
    })
    .id;
    let ravi = write(&db, |r| {
        r.create_member(&member("ABCPF1234G", "Ravi", false))
    })
    .id;
    let given = BTreeMap::from([
        (
            asha,
            vec!["b@example.com".to_owned(), "a@example.com".to_owned()],
        ),
        (ravi, vec!["r@example.com".to_owned()]),
    ]);
    write(&db, |r| r.replace_addresses(&given));
    assert_eq!(write(&db, |r| r.addresses()), given);
    let taken = BTreeMap::from([(ravi, vec!["a@example.com".to_owned()])]);
    assert!(matches!(
        db.write(|r| r.replace_addresses(&taken)),
        Err(RepoError::Conflict(_))
    ));
    assert_eq!(write(&db, |r| r.addresses()), given, "nothing changed");
}

// test_unit_of_work

#[test]
fn a_unit_of_work_keeps_its_writes_on_success_and_none_on_failure() {
    let db = store();
    write(&db, |r| r.create_asset(&fund("Kept", None)));
    let failed: Result<(), RepoError> = db.write(|r| {
        r.create_asset(&fund("Rolled back", None))?;
        Err(RepoError::Storage("simulated failure".into()))
    });
    assert!(failed.is_err());
    let names: Vec<String> = write(&db, |r| r.assets(&AssetFilter::default()))
        .into_iter()
        .map(|a| a.row.name)
        .collect();
    assert_eq!(names, ["Kept"]);
}

#[test]
fn a_read_never_writes() {
    let db = store();
    db.read(|r| r.create_asset(&fund("Ghost", None)).map(|_| ()))
        .expect("ran");
    assert_eq!(write(&db, |r| r.assets(&AssetFilter::default())).len(), 0);
}

// Assets, transactions, valuations, deposits, prices

#[test]
fn assets_filter_by_member_type_class_and_activity() {
    let db = store();
    let asha = write(&db, |r| {
        r.create_member(&member("ABCPE1234F", "Asha", false))
    })
    .id;
    let a = write(&db, |r| r.create_asset(&fund("A", Some(asha)))).id;
    let mut gold = fund("G", None);
    gold.asset_type = AssetType::Gold;
    gold.asset_class = AssetClass::Gold;
    gold.is_active = false;
    let g = write(&db, |r| r.create_asset(&gold)).id;
    let ids = |f: AssetFilter| -> Vec<i64> {
        write(&db, |r| r.assets(&f))
            .into_iter()
            .map(|x| x.id)
            .collect()
    };
    assert_eq!(ids(AssetFilter::default()), [a, g]);
    assert_eq!(
        ids(AssetFilter {
            member_ids: Some(vec![asha]),
            ..Default::default()
        }),
        [a]
    );
    assert_eq!(
        ids(AssetFilter {
            member_ids: Some(vec![]),
            ..Default::default()
        }),
        Vec::<i64>::new()
    );
    assert_eq!(
        ids(AssetFilter {
            asset_type: Some(AssetType::Gold),
            ..Default::default()
        }),
        [g]
    );
    assert_eq!(
        ids(AssetFilter {
            asset_class: Some(AssetClass::Equity),
            ..Default::default()
        }),
        [a]
    );
    assert_eq!(
        ids(AssetFilter {
            active: Some(true),
            ..Default::default()
        }),
        [a]
    );
    let mut found = write(&db, |r| r.asset_by_identifier("ID-A")).expect("found");
    found.row.notes = Some("noted".into());
    found.row.is_active = false;
    write(&db, |r| r.update_asset(&found.row));
    let back = write(&db, |r| r.asset(a)).expect("there");
    assert_eq!(
        (back.notes.as_deref(), back.is_active),
        (Some("noted"), false)
    );
    assert!(matches!(
        db.write(|r| r.update_asset(&Asset {
            id: 99,
            ..found.row.clone()
        })),
        Err(RepoError::NotFound {
            what: "asset",
            id: 99
        })
    ));
}

#[test]
fn transactions_list_newest_first_and_the_last_saved_first_on_a_day() {
    let db = store();
    let a = write(&db, |r| r.create_asset(&fund("A", None))).id;
    let day = date(2025, 4, 1);
    let first = write(&db, |r| r.create_txn(&buy(a, "t1", day, 100))).id;
    let second = write(&db, |r| r.create_txn(&buy(a, "t2", day, 200))).id;
    let later = write(&db, |r| r.create_txn(&buy(a, "t3", date(2025, 5, 1), 300))).id;
    let ids =
        |list: Vec<dhan_ports::Stored<Txn>>| list.into_iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(
        ids(write(&db, |r| r.txns_of_asset(a))),
        [later, second, first]
    );
    assert_eq!(ids(write(&db, |r| r.txns_page(a, 2, 2))), [first]);
    assert_eq!(write(&db, |r| r.count_txns(a)), 3);
    let t = write(&db, |r| r.txn_by_txn_id("t2")).expect("found");
    assert_eq!(
        (t.amount, t.units, t.kind),
        (Paise(-200), Some(1.5), TxnType::Buy)
    );
    assert!(matches!(
        db.write(|r| r.create_txn(&buy(a, "t2", day, 1))),
        Err(RepoError::Conflict(m)) if m.contains("txn_id")
    ));
    write(&db, |r| r.delete_txn(first));
    assert_eq!(ids(write(&db, |r| r.all_txns())), [later, second]);
}

#[test]
fn valuations_deposits_and_prices_read_back() {
    let db = store();
    let a = write(&db, |r| r.create_asset(&fund("FD", None))).id;
    let v = |day, value| Valuation {
        id: 0,
        asset_id: a,
        date: day,
        value: Paise(value),
        source: "manual".into(),
        notes: None,
    };
    let early = write(&db, |r| r.create_valuation(&v(date(2025, 1, 1), 1))).id;
    let same_day = write(&db, |r| r.create_valuation(&v(date(2025, 6, 1), 2))).id;
    let same_day_later = write(&db, |r| r.create_valuation(&v(date(2025, 6, 1), 3))).id;
    let order: Vec<i64> = write(&db, |r| r.valuations_of_asset(a))
        .into_iter()
        .map(|x| x.id)
        .collect();
    assert_eq!(order, [same_day, same_day_later, early]);
    let d = Deposit {
        asset_id: a,
        bank: "SBI".into(),
        fd_type: DepositType::Fd,
        principal: Paise(50_000_000),
        interest_rate_pct: 7.5,
        compounding: Compounding::Quarterly,
        start_date: date(2022, 6, 1),
        maturity_date: date(2025, 6, 1),
        maturity_amount: None,
        is_matured: false,
        tds_applicable: true,
        notes: None,
    };
    write(&db, |r| r.create_deposit(&d));
    let mut fd = fund("FD2", None);
    fd.asset_type = AssetType::Fd;
    let fd_id = write(&db, |r| r.create_asset(&fd)).id;
    write(&db, |r| {
        r.create_deposit(&Deposit {
            asset_id: fd_id,
            ..d.clone()
        })
    });
    // Only an active FD or RD past its date and not yet marked matured.
    let due: Vec<i64> = write(&db, |r| r.unmatured_past_maturity(date(2025, 6, 1)))
        .into_iter()
        .map(|x| x.id)
        .collect();
    assert_eq!(due, [fd_id]);
    assert_eq!(
        write(&db, |r| r.unmatured_past_maturity(date(2025, 5, 31))).len(),
        0
    );
    assert_eq!(write(&db, |r| r.deposit(a)).expect("terms").row, d);
    assert_eq!(write(&db, |r| r.price(a)), None);
    let p = Price {
        price: Paise(200_000),
        fetched_at: "2026-12-20T10:00:00Z".parse().expect("time"),
        source: Some("mfapi".into()),
        is_stale: true,
    };
    write(&db, |r| r.set_price(a, &p));
    assert_eq!(write(&db, |r| r.price(a)), Some(p));
}

// test_cas_snapshot_repo

#[test]
fn the_latest_statement_snapshot_is_per_holding() {
    let db = store();
    let a = write(&db, |r| r.create_asset(&fund("PPFAS", None))).id;
    let other = write(&db, |r| r.create_asset(&fund("Other", None))).id;
    assert!(write(&db, |r| r.latest_cas_snapshot(a, None)).is_none());
    let snap = |asset_id, day, units| CasSnapshot {
        id: 0,
        asset_id,
        date: day,
        closing_units: units,
        nav_price: Paise(8937),
        market_value: Paise(4_468_780),
        total_cost: Paise(3_000_000),
    };
    write(&db, |r| {
        r.create_cas_snapshot(&snap(other, date(2026, 3, 18), 1000.0))
    });
    assert!(write(&db, |r| r.latest_cas_snapshot(a, None)).is_none());
    write(&db, |r| {
        r.create_cas_snapshot(&snap(a, date(2026, 1, 31), 25_000.0))
    });
    let made = write(&db, |r| {
        r.create_cas_snapshot(&snap(a, date(2026, 3, 18), 500.0))
    });
    assert_eq!(
        made.row,
        CasSnapshot {
            id: made.id,
            ..snap(a, date(2026, 3, 18), 500.0)
        }
    );
    assert_eq!(
        write(&db, |r| r.latest_cas_snapshot(a, None))
            .expect("latest")
            .date,
        date(2026, 3, 18)
    );
    let before =
        write(&db, |r| r.latest_cas_snapshot(a, Some(date(2026, 3, 18)))).expect("earlier");
    assert_eq!(before.date, date(2026, 1, 31));
}

// Goals, snapshots, family information

#[test]
fn goals_and_their_shares_go_with_them() {
    let db = store();
    let a = write(&db, |r| r.create_asset(&fund("A", None))).id;
    let g = Goal {
        id: 0,
        name: "House".into(),
        target_amount: Paise(1_000_000),
        target_date: date(2030, 1, 1),
        assumed_return_pct: 12.0,
        monthly_contribution: Paise(0),
        notes: None,
    };
    let goal = write(&db, |r| r.create_goal(&g)).id;
    let share = write(&db, |r| {
        r.create_allocation(&GoalAllocation {
            id: 0,
            goal_id: goal,
            asset_id: a,
            allocation_pct: 40,
        })
    });
    assert!(matches!(
        db.write(|r| r.create_allocation(&GoalAllocation {
            id: 0,
            goal_id: goal,
            asset_id: a,
            allocation_pct: 10
        })),
        Err(RepoError::Conflict(_))
    ));
    write(&db, |r| r.update_allocation(share.id, 60));
    assert_eq!(
        write(&db, |r| r.allocation_of(goal, a))
            .expect("share")
            .allocation_pct,
        60
    );
    assert_eq!(write(&db, |r| r.allocations_of_asset(a)).len(), 1);
    write(&db, |r| r.delete_goal(goal));
    assert_eq!(write(&db, |r| r.allocations_of_asset(a)).len(), 0);
}

#[test]
fn snapshots_are_one_per_member_and_day() {
    let db = store();
    let asha = write(&db, |r| {
        r.create_member(&member("ABCPE1234F", "Asha", false))
    })
    .id;
    let ravi = write(&db, |r| {
        r.create_member(&member("ABCPF1234G", "Ravi", false))
    })
    .id;
    let snap = |member_id, day, value| PortfolioSnapshot {
        id: 0,
        member_id,
        date: day,
        total_value: Paise(value),
        breakdown_json: "{}".into(),
    };
    let first = write(&db, |r| {
        r.upsert_snapshot(&snap(Some(asha), date(2026, 1, 1), 100))
    });
    let again = write(&db, |r| {
        r.upsert_snapshot(&snap(Some(asha), date(2026, 1, 1), 150))
    });
    assert_eq!((again.id, again.total_value), (first.id, Paise(150)));
    write(&db, |r| {
        r.upsert_snapshot(&snap(Some(ravi), date(2026, 1, 1), 50))
    });
    write(&db, |r| {
        r.upsert_snapshot(&snap(Some(ravi), date(2026, 2, 1), 70))
    });
    let totals = write(&db, |r| r.snapshot_totals(None, None, None));
    assert_eq!(
        totals.iter().map(|t| t.total_value.0).collect::<Vec<_>>(),
        [200, 70]
    );
    let only_asha = write(&db, |r| {
        r.snapshots(None, Some(date(2026, 1, 31)), Some(&[asha]))
    });
    assert_eq!(only_asha.len(), 1);
    assert_eq!(
        write(&db, |r| r.snapshot_on(date(2026, 1, 1)))
            .expect("one")
            .id,
        first.id
    );
}

#[test]
fn family_cards_filter_by_category_and_member() {
    let db = store();
    let asha = write(&db, |r| {
        r.create_member(&member("ABCPE1234F", "Asha", false))
    })
    .id;
    let card = |member_id, category| FamilyInfo {
        id: 0,
        member_id,
        category,
        label: "Card".into(),
        fields_json: Some(r#"{"a": 1}"#.into()),
        notes: None,
    };
    let bank = write(&db, |r| {
        r.create_family_info(&card(Some(asha), FamilyCategory::Bank))
    })
    .id;
    write(&db, |r| {
        r.create_family_info(&card(None, FamilyCategory::Contact))
    });
    let banks = write(&db, |r| r.family_infos(Some(FamilyCategory::Bank), None));
    assert_eq!(banks.iter().map(|c| c.id).collect::<Vec<_>>(), [bank]);
    assert_eq!(write(&db, |r| r.family_infos(None, Some(&[asha]))).len(), 1);
    write(&db, |r| r.delete_family_info(bank));
    assert_eq!(write(&db, |r| r.family_infos(None, None)).len(), 1);
}

// Tax years, payments, losses (test_tax_loss_carryforward_repo), returns (test_itr_return_repo)

#[test]
fn a_tax_year_holds_a_typed_total_or_income_by_kind_or_both() {
    let db = store();
    let m = write(&db, |r| {
        r.create_member(&member("ABCPE1234F", "Asha", false))
    })
    .id;
    write(&db, |r| r.set_total_income(m, "2025-26", Some(1_850_000.5)));
    write(&db, |r| {
        r.replace_income(
            m,
            "2025-26",
            &[("SALARY".into(), 150_000_000), ("RENT".into(), 24_000_000)],
        )
    });
    let year = write(&db, |r| r.tax_year(m, "2025-26")).expect("year");
    assert_eq!(year.total_income_inr, Some(1_850_000.5));
    assert_eq!(year.income.keys().collect::<Vec<_>>(), ["SALARY", "RENT"]);
    write(&db, |r| r.set_total_income(m, "2025-26", None));
    assert_eq!(
        write(&db, |r| r.tax_year(m, "2025-26"))
            .expect("income left")
            .total_income_inr,
        None
    );
    write(&db, |r| r.replace_income(m, "2025-26", &[]));
    assert!(
        write(&db, |r| r.tax_year(m, "2025-26")).is_none(),
        "an empty year is gone"
    );
}

#[test]
fn tax_payments_list_undated_first_then_by_date() {
    let db = store();
    let m = write(&db, |r| {
        r.create_member(&member("ABCPE1234F", "Asha", false))
    })
    .id;
    let pay = |paid_on| TaxPayment {
        id: 0,
        member_id: m,
        fy_label: "2025-26".into(),
        kind: "ADVANCE".into(),
        description: None,
        paid_on,
        reference: None,
        amount: Paise(100),
    };
    let late = write(&db, |r| r.create_tax_payment(&pay(Some(date(2026, 3, 15))))).id;
    let early = write(&db, |r| r.create_tax_payment(&pay(Some(date(2025, 6, 15))))).id;
    let undated = write(&db, |r| r.create_tax_payment(&pay(None))).id;
    let order: Vec<i64> = write(&db, |r| r.tax_payments(m, "2025-26"))
        .into_iter()
        .map(|p| p.id)
        .collect();
    assert_eq!(order, [undated, early, late]);
}

#[test]
fn a_loss_set_twice_is_one_row_and_added_losses_accumulate() {
    let db = store();
    let asha = write(&db, |r| {
        r.create_member(&member("ABCPE1234F", "Asha", false))
    })
    .id;
    let a = write(&db, |r| {
        r.set_loss(
            asha,
            "2025-26",
            LossType::Stcl,
            25_000.0,
            "2033-34",
            Some("2026-07-31"),
        )
    });
    let b = write(&db, |r| {
        r.set_loss(
            asha,
            "2025-26",
            LossType::Stcl,
            25_000.0,
            "2033-34",
            Some("2026-07-31"),
        )
    });
    assert_eq!(a.id, b.id);
    assert_eq!(
        (b.amount_inr, b.remaining_inr, b.date_of_filing.as_deref()),
        (25_000.0, 25_000.0, Some("2026-07-31"))
    );
    let c = write(&db, |r| {
        r.set_loss(asha, "2025-26", LossType::Stcl, 10_000.0, "2033-34", None)
    });
    assert_eq!(
        (c.amount_inr, c.remaining_inr, c.date_of_filing.as_deref()),
        (10_000.0, 10_000.0, Some("2026-07-31"))
    );
    write(&db, |r| {
        r.add_loss(asha, "2025-26", LossType::Ltcl, 5_000.0, "2033-34")
    });
    let d = write(&db, |r| {
        r.add_loss(asha, "2025-26", LossType::Ltcl, 5_000.0, "2033-34")
    });
    assert_eq!(d.amount_inr, 10_000.0);
    write(&db, |r| {
        r.set_loss(asha, "2024-25", LossType::Stcl, 2_000.0, "2032-33", None)
    });
    write(&db, |r| r.delete_loss(asha, "2025-26", LossType::Stcl));
    assert!(write(&db, |r| r.loss(asha, "2025-26", LossType::Stcl)).is_none());
    assert!(write(&db, |r| r.loss(asha, "2024-25", LossType::Stcl)).is_some());
}

#[test]
fn a_return_is_made_once_per_member_and_year_and_revised_beside_it() {
    let db = store();
    let one = write(&db, |r| {
        r.create_member(&member("ABCPE1234F", "Asha", false))
    })
    .id;
    let two = write(&db, |r| {
        r.create_member(&member("ABCPF1234G", "Ravi", false))
    })
    .id;
    assert!(write(&db, |r| r.latest_itr_return(one, "2026-27")).is_none());
    let a = write(&db, |r| r.itr_return_or_new(one, "2025-26", "2026-27"));
    let b = write(&db, |r| r.itr_return_or_new(one, "2025-26", "2026-27"));
    assert_eq!(a.id, b.id);
    assert_eq!((a.form_type.as_str(), a.status.as_str()), ("ITR2", "draft"));
    assert_ne!(
        write(&db, |r| r.itr_return_or_new(two, "2025-26", "2026-27")).id,
        a.id
    );
    write(&db, |r| r.itr_return_or_new(one, "2024-25", "2025-26"));
    let ays: Vec<String> = write(&db, |r| r.itr_returns(one))
        .into_iter()
        .map(|x| x.row.ay_label)
        .collect();
    assert_eq!(ays, ["2025-26", "2026-27"]);
    write(&db, |r| r.save_itr_input(a.id, r#"{"regime": "new"}"#));
    assert_eq!(
        write(&db, |r| r.itr_return(a.id))
            .expect("there")
            .input_json
            .as_deref(),
        Some(r#"{"regime": "new"}"#)
    );
    let generated = write(&db, |r| r.save_itr_output(a.id, "{}", Some("Ver1.0")));
    assert_eq!(
        (generated.status.as_str(), generated.generated_at.is_some()),
        ("generated", true)
    );
    // The same draft keeps the generated file; another makes it a draft again.
    let same = write(&db, |r| r.save_itr_draft(a.id, "{}", None));
    assert_eq!(same.status, "draft", "the first draft differs from none");
    write(&db, |r| r.save_itr_output(a.id, "{}", None));
    assert_eq!(
        write(&db, |r| r.save_itr_draft(a.id, "{}", Some(""))).status,
        "generated"
    );
    let filed = write(&db, |r| r.save_itr_filed(a.id, "{}", "{}", "ITR1"));
    assert_eq!(
        (
            filed.status.as_str(),
            filed.form_type.as_str(),
            filed.draft_json.clone()
        ),
        ("filed", "ITR1", None)
    );
    let revision = write(&db, |r| r.add_revision(&filed.row));
    assert_eq!(
        (revision.revision, revision.form_type.as_str()),
        (1, "ITR1")
    );
    assert_eq!(
        write(&db, |r| r.latest_itr_return(one, "2026-27"))
            .expect("latest")
            .id,
        revision.id
    );
    assert_eq!(
        write(&db, |r| r.filed_through(one)).as_deref(),
        Some("2025-26")
    );
}

// Inbox and settings

#[test]
fn an_inbox_file_is_one_row_per_email_and_file() {
    let db = store();
    let f = InboxFile {
        id: 0,
        message_key: "<m1@example.com>".into(),
        digest: "ab".repeat(32),
        filename: "cas.pdf".into(),
        sender: "statements@example.com".into(),
        subject: "Statement".into(),
        received_at: None,
        kind: Some("cas".into()),
        member_id: None,
        status: "waiting".into(),
        reasons: vec!["Not checked yet".into()],
        added: 0,
        matched: 0,
        batch_id: None,
        updated_at: Timestamp::UNIX_EPOCH,
    };
    let first = write(&db, |r| r.save_inbox_file(&f));
    let again = write(&db, |r| {
        r.save_inbox_file(&InboxFile {
            status: "saved".into(),
            reasons: vec![],
            ..f.clone()
        })
    });
    assert_eq!(
        (again.id, again.status.as_str(), again.reasons.len()),
        (first.id, "saved", 0)
    );
    assert_eq!(write(&db, |r| r.inbox_files(Some("saved"))).len(), 1);
    write(&db, |r| r.add_message("<m1@example.com>", "done", None));
    write(&db, |r| {
        r.add_message("<m1@example.com>", "skipped", Some("again"))
    });
    assert_eq!(write(&db, |r| r.message_keys()), ["<m1@example.com>"]);
}

#[test]
fn settings_keep_the_plan_job_runs_and_reminders() {
    let db = store();
    assert_eq!(
        write(&db, |r| r.allocation_plan()),
        AllocationPlan::default()
    );
    let mut plan = AllocationPlan::default();
    plan.targets.insert("EQUITY".into(), 60);
    plan.targets.insert("GOLD".into(), 10);
    plan.band_pts = 3;
    write(&db, |r| r.save_allocation_plan(&plan));
    assert_eq!(write(&db, |r| r.allocation_plan()), plan);
    let run = |hour, ok| JobRun {
        started_at: date(2026, 12, 21).at(hour, 0, 0, 0),
        finished_at: date(2026, 12, 21).at(hour, 1, 0, 0),
        ok,
        detail: (!ok).then(|| "failed".to_owned()),
    };
    write(&db, |r| r.record_job_run("prices", &run(9, true)));
    write(&db, |r| r.record_job_run("prices", &run(10, false)));
    assert_eq!(
        write(&db, |r| r.last_job_run("prices", false)),
        Some(run(10, false))
    );
    assert_eq!(
        write(&db, |r| r.last_job_run("prices", true)),
        Some(run(9, true))
    );
    assert_eq!(write(&db, |r| r.last_job_run("backup", false)), None);
    write(&db, |r| r.hide_reminder(1, "cas", date(2027, 1, 15)));
    write(&db, |r| r.hide_reminder(1, "cas", date(2027, 2, 15)));
    assert_eq!(
        write(&db, |r| r.reminders_hidden_on(date(2027, 2, 14))),
        [(1, "cas".to_owned())]
    );
    assert_eq!(
        write(&db, |r| r.reminders_hidden_on(date(2027, 2, 15))).len(),
        0
    );
    assert_eq!(
        write(&db, |r| r.stored_interest_rates(Instrument::Ppf)),
        None
    );
}
