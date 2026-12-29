//! What is typed in by hand: the checks the Python app makes, and what it saves.

use std::collections::BTreeMap;
use std::sync::Arc;

use dhan_domain::{AssetClass, AssetType, Compounding, DepositType, Instrument, Paise, TxnType};
use dhan_ports::{Clock, FamilyCategory, Portfolio, Repos, Store};
use dhan_services::ServiceError;
use dhan_services::records::{
    self, AssetChange, CardChange, CardInput, DepositChange, EntryRules, GoalInput, HoldingShares,
    NewAsset, NewDeposit, NewTxn, Patch, RecordsService, TxnChange,
};
use dhan_store::{Database, SqliteStore};
use jiff::Timestamp;
use jiff::civil::{Date, date};

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        // 2026-12-20 20:00 UTC: already the 21st in India.
        "2026-12-20T20:00:00Z".parse().expect("time")
    }
    fn today(&self) -> Date {
        date(2026, 12, 20)
    }
}

fn store() -> Arc<SqliteStore> {
    Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        Arc::new(Fixed),
    ))
}

fn write<T>(
    s: &SqliteStore,
    work: impl FnOnce(&mut dyn Repos) -> Result<T, ServiceError>,
) -> Result<T, ServiceError> {
    s.write(work)
}

fn asset(name: &str, asset_type: AssetType) -> NewAsset {
    NewAsset {
        name: name.into(),
        member_id: None,
        identifier: None,
        mfapi_scheme_code: None,
        asset_type,
        asset_class: AssetClass::Debt,
        currency: "INR".into(),
        is_active: true,
        notes: None,
    }
}

fn txn(kind: TxnType, amount: f64, units: Option<f64>) -> NewTxn {
    NewTxn {
        kind,
        date: date(2024, 3, 1),
        units,
        price_per_unit: None,
        forex_rate: None,
        amount_inr: amount,
        charges_inr: 0.0,
        txn_id: None,
        lot_id: None,
        notes: None,
    }
}

fn deposit(matured: bool) -> NewDeposit {
    NewDeposit {
        bank: "Made-up Co-op Bank".into(),
        fd_type: DepositType::Fd,
        principal_inr: 100_000.0,
        interest_rate_pct: 7.0,
        compounding: Compounding::Quarterly,
        start_date: date(2024, 1, 1),
        maturity_date: date(2025, 1, 1),
        maturity_amount_inr: None,
        is_matured: matured,
        tds_applicable: true,
        notes: None,
    }
}

fn is<T: std::fmt::Debug>(r: &Result<T, ServiceError>, kind: &str) -> bool {
    let got = match r {
        Err(ServiceError::NotFound(_)) => "not found",
        Err(ServiceError::Invalid(_)) => "invalid",
        Err(ServiceError::Conflict(_)) => "conflict",
        Err(ServiceError::Duplicate(_)) => "duplicate",
        Err(ServiceError::Forbidden(_)) => "forbidden",
        Err(ServiceError::NeedsConfirmation(_)) => "confirm",
        _ => "other",
    };
    got == kind
}

#[test]
fn a_member_needs_a_well_formed_pan_of_their_own() {
    let s = store();
    let m = write(&s, |r| records::create_member(r, " abcpa0001a ", "Asha")).expect("member");
    assert_eq!(m.pan.as_str(), "ABCPA0001A");
    assert!(is(
        &write(&s, |r| records::create_member(r, "ABCPA0001A", "Again")),
        "duplicate"
    ));
    for bad in [
        "ABCP0001A",
        "ABCPA0001AA",
        "1BCPA0001A",
        "ABCPA00O1A",
        "ABCPAÖ001A",
    ] {
        assert!(
            is(
                &write(&s, |r| records::create_member(r, bad, "X")),
                "invalid"
            ),
            "{bad}"
        );
    }
}

#[test]
fn transactions_get_the_sign_and_id_python_gives_them() {
    let s = store();
    let a = write(&s, |r| {
        records::create_asset(r, &asset("Made-up Fund", AssetType::Mf))
    })
    .expect("asset");
    assert_eq!(a.id, 1);
    // The ID Python's sha256 of "asset|type|date|paise|units" gives.
    assert_eq!(
        records::txn_id_for(
            7,
            TxnType::Buy,
            date(2024, 3, 1),
            Paise(-1_234_550),
            Some(10.5)
        ),
        "1990087a5dac75c41395a62ee6ac69c79576a3d24a5102d34f63fed3361fa24b"
    );
    assert_eq!(
        records::txn_id_for(
            7,
            TxnType::Interest,
            date(2024, 3, 1),
            Paise(100),
            Some(0.0)
        ),
        "112ace4673be497492d3c884d8539110960515050e5f50f6e17099ee2aed4472"
    );

    let buy = write(&s, |r| {
        records::create_txn(r, a.id, &txn(TxnType::Buy, 12_345.5, Some(10.5)))
    })
    .expect("buy");
    assert_eq!(
        buy.amount,
        Paise(-1_234_550),
        "a purchase typed positive is stored negative"
    );
    assert!(
        buy.lot_id.as_deref().is_some_and(|l| l.len() == 36),
        "a purchase starts a lot"
    );
    let sell = write(&s, |r| {
        records::create_txn(r, a.id, &txn(TxnType::Sell, -500.0, Some(1.0)))
    })
    .expect("sell");
    assert_eq!(sell.amount, Paise(50_000));
    assert_eq!(sell.lot_id, None);
    let interest = write(&s, |r| {
        records::create_txn(r, a.id, &txn(TxnType::Interest, -3.0, None))
    })
    .expect("interest");
    assert_eq!(
        interest.amount,
        Paise(-300),
        "interest keeps the sign typed"
    );

    assert!(is(
        &write(&s, |r| records::create_txn(
            r,
            a.id,
            &txn(TxnType::Buy, 12_345.5, Some(10.5))
        )),
        "duplicate"
    ));
    assert!(is(
        &write(&s, |r| records::create_txn(
            r,
            99,
            &txn(TxnType::Buy, 1.0, None)
        )),
        "not found"
    ));
}

#[test]
fn transactions_page_change_and_go() {
    let s = store();
    let a = write(&s, |r| {
        records::create_asset(r, &asset("Made-up Fund", AssetType::Mf))
    })
    .expect("asset");
    write(&s, |r| {
        records::create_txn(r, a.id, &txn(TxnType::Buy, 12_345.5, Some(10.5)))
    })
    .expect("buy");
    let sell = write(&s, |r| {
        records::create_txn(r, a.id, &txn(TxnType::Sell, -500.0, Some(1.0)))
    })
    .expect("sell");
    write(&s, |r| {
        records::create_txn(r, a.id, &txn(TxnType::Interest, -3.0, None))
    })
    .expect("interest");
    let (page, total) = write(&s, |r| records::txns_page(r, a.id, 1, 10)).expect("page");
    assert_eq!((page.len(), total), (3, 3));
    assert!(is(
        &write(&s, |r| records::txns_page(r, a.id, 1, 20)),
        "invalid"
    ));

    // Changing the amount signs it by the kind sent, or else the stored one.
    let changed = write(&s, |r| {
        records::update_txn(
            r,
            a.id,
            sell.id,
            &TxnChange {
                amount_inr: Some(-700.0),
                ..TxnChange::default()
            },
        )
    })
    .expect("update");
    assert_eq!(changed.amount, Paise(70_000));
    let changed = write(&s, |r| {
        records::update_txn(
            r,
            a.id,
            sell.id,
            &TxnChange {
                kind: Some(TxnType::Buy),
                amount_inr: Some(700.0),
                ..TxnChange::default()
            },
        )
    })
    .expect("update");
    assert_eq!(
        (changed.kind, changed.amount),
        (TxnType::Buy, Paise(-70_000))
    );

    let other = write(&s, |r| {
        records::create_asset(r, &asset("Other", AssetType::Mf))
    })
    .expect("asset");
    assert!(
        is(
            &write(&s, |r| records::delete_txn(r, other.id, sell.id)),
            "not found"
        ),
        "not of that holding"
    );
    write(&s, |r| records::delete_txn(r, a.id, sell.id)).expect("deleted");
}

#[test]
fn holdings_change_partly_and_close_rather_than_go() {
    let s = store();
    let a = write(&s, |r| {
        records::create_asset(r, &asset("Flat", AssetType::RealEstate))
    })
    .expect("asset");
    let a2 = write(&s, |r| {
        records::update_asset(
            r,
            a.id,
            &AssetChange {
                notes: Some("made up".into()),
                ..AssetChange::default()
            },
        )
    })
    .expect("update");
    assert_eq!(
        (a2.name.as_str(), a2.notes.as_deref()),
        ("Flat", Some("made up"))
    );
    let closed = write(&s, |r| records::close_asset(r, a.id)).expect("closed");
    assert!(!closed.is_active);
    assert_eq!(
        write(&s, |r| records::list_assets(
            r,
            &dhan_ports::AssetFilter::default()
        ))
        .expect("list")
        .len(),
        1,
        "a closed holding is still listed"
    );

    let v = write(&s, |r| {
        records::create_valuation(r, a.id, date(2025, 1, 1), 5_000_000.0, "manual", None)
    })
    .expect("value");
    assert_eq!(v.value, Paise(500_000_000));
    assert!(is(
        &write(&s, |r| records::delete_valuation(r, a.id + 1, v.id)),
        "not found"
    ));
    write(&s, |r| records::delete_valuation(r, a.id, v.id)).expect("deleted");
    assert!(
        write(&s, |r| records::valuations(r, a.id))
            .expect("list")
            .is_empty(),
        "the valuation went"
    );
}

#[test]
fn deposit_terms_work_out_maturity_and_open_or_close_the_holding() {
    let s = store();
    let a = write(&s, |r| {
        records::create_asset(r, &asset("Made-up FD", AssetType::Fd))
    })
    .expect("asset");
    let d = write(&s, |r| records::create_deposit(r, a.id, &deposit(false))).expect("terms");
    let first = d.maturity_amount.expect("worked out");
    assert!(
        first > Paise(10_700_000) && first < Paise(10_800_000),
        "{first:?}"
    );
    assert!(is(
        &write(&s, |r| records::create_deposit(r, a.id, &deposit(false))),
        "duplicate"
    ));

    // A new rate works it out again; a bank name alone does not.
    let d = write(&s, |r| {
        records::update_deposit(
            r,
            a.id,
            &DepositChange {
                interest_rate_pct: Some(8.0),
                ..DepositChange::default()
            },
        )
    })
    .expect("update");
    let second = d.maturity_amount.expect("amount");
    assert!(second > first);
    let d = write(&s, |r| {
        records::update_deposit(
            r,
            a.id,
            &DepositChange {
                bank: Some("Other".into()),
                maturity_amount_inr: Some(1.0),
                ..DepositChange::default()
            },
        )
    })
    .expect("update");
    assert_eq!(d.maturity_amount, Some(Paise(100)));

    let d = write(&s, |r| {
        records::update_deposit(
            r,
            a.id,
            &DepositChange {
                is_matured: Some(true),
                ..DepositChange::default()
            },
        )
    })
    .expect("matured");
    assert!(d.is_matured);
    assert!(
        !write(&s, |r| Ok(r.asset(a.id)?.expect("asset")))
            .expect("read")
            .is_active
    );

    // One past maturity is marked by the daily job, its recorded amount kept.
    let b = write(&s, |r| {
        records::create_asset(r, &asset("Made-up FD 2", AssetType::Fd))
    })
    .expect("asset");
    let mut terms = deposit(false);
    terms.maturity_amount_inr = Some(123.0);
    write(&s, |r| records::create_deposit(r, b.id, &terms)).expect("terms");
    let svc = RecordsService::new(Arc::clone(&s), Arc::new(Fixed));
    assert_eq!(svc.mark_matured().expect("job"), 1);
    let after = write(&s, |r| records::deposit(r, b.id)).expect("terms");
    assert_eq!(
        (after.is_matured, after.maturity_amount),
        (true, Some(Paise(12_300)))
    );
    assert_eq!(svc.mark_matured().expect("again"), 0);
}

fn goal(name: &str, target: f64) -> GoalInput {
    GoalInput {
        name: Some(name.into()),
        target_amount_inr: Some(target),
        target_date: Some(date(2030, 1, 1)),
        ..GoalInput::default()
    }
}

#[test]
fn goals_are_checked_as_python_checks_them() {
    let s = store();
    let g = write(&s, |r| records::create_goal(r, &goal("  House  ", 100.0))).expect("goal");
    assert_eq!((g.name.as_str(), g.assumed_return_pct), ("House", 12.0));
    for bad in [
        GoalInput {
            name: Some("   ".into()),
            ..goal("x", 1.0)
        },
        GoalInput {
            name: Some("x".repeat(256)),
            ..goal("x", 1.0)
        },
        goal("x", 0.0),
        goal("x", f64::NAN),
        GoalInput {
            target_date: Some(date(2101, 1, 1)),
            ..goal("x", 1.0)
        },
        GoalInput {
            monthly_contribution_inr: Some(-1.0),
            ..goal("x", 1.0)
        },
        GoalInput {
            assumed_return_pct: Some(30.5),
            ..goal("x", 1.0)
        },
    ] {
        assert!(
            is(&write(&s, |r| records::create_goal(r, &bad)), "invalid"),
            "{bad:?}"
        );
    }
    let g = write(&s, |r| {
        records::update_goal(
            r,
            g.id,
            &GoalInput {
                monthly_contribution_inr: Some(10.0),
                ..GoalInput::default()
            },
        )
    })
    .expect("update");
    assert_eq!(
        (g.name.as_str(), g.monthly_contribution),
        ("House", Paise(1000))
    );
    assert!(is(
        &write(&s, |r| records::update_goal(r, 99, &GoalInput::default())),
        "not found"
    ));
}

fn shares(asset_id: i64, s: &[(i64, i64)]) -> HoldingShares {
    HoldingShares {
        asset_id,
        shares: s.iter().copied().collect::<BTreeMap<_, _>>(),
    }
}

#[test]
fn shares_add_up_to_all_or_nothing_and_goals_go_cleanly() {
    let s = store();
    let house = write(&s, |r| records::create_goal(r, &goal("House", 1000.0))).expect("goal");
    let car = write(&s, |r| records::create_goal(r, &goal("Car", 1000.0))).expect("goal");
    let flat = write(&s, |r| {
        records::create_asset(r, &asset("Flat", AssetType::RealEstate))
    })
    .expect("asset");
    write(&s, |r| {
        records::create_valuation(r, flat.id, date(2026, 1, 1), 1000.0, "manual", None)
    })
    .expect("value");
    let fd = write(&s, |r| {
        records::create_asset(r, &asset("Old FD", AssetType::RealEstate))
    })
    .expect("asset");

    assert!(is(
        &write(&s, |r| records::share_out(
            r,
            &[shares(flat.id, &[(house.id, 50)])]
        )),
        "invalid"
    ));
    assert!(is(
        &write(&s, |r| records::share_out(
            r,
            &[shares(flat.id, &[(house.id, 55), (car.id, 45)])]
        )),
        "invalid"
    ));
    assert!(is(
        &write(&s, |r| records::share_out(
            r,
            &[shares(flat.id, &[(99, 100)])]
        )),
        "not found"
    ));
    assert!(is(
        &write(&s, |r| records::share_out(r, &[shares(99, &[])])),
        "not found"
    ));
    write(&s, |r| {
        records::share_out(
            r,
            &[
                shares(flat.id, &[(house.id, 60), (car.id, 40)]),
                shares(fd.id, &[(house.id, 100)]),
            ],
        )
    })
    .expect("shared");

    let svc = RecordsService::new(Arc::clone(&s), Arc::new(Fixed));
    let views = svc.goals().expect("goals");
    assert_eq!(views[0].current_value_inr, 600.0);
    assert_eq!(views[0].remaining_inr, 400.0);
    assert_eq!(views[0].progress_pct, 60.0);
    assert_eq!(views[0].allocations.len(), 2);
    assert_eq!(views[1].current_value_inr, 400.0);
    let p = svc.try_projection(house.id, 0.0, 0.0).expect("projection");
    assert_eq!(p.projected_inr, 600.0);
    assert!(is(&svc.try_projection(99, 0.0, 0.0), "not found"));

    // A closed holding counts towards nothing, and cannot be given a share.
    write(&s, |r| records::close_asset(r, fd.id)).expect("closed");
    assert_eq!(svc.goal(house.id).expect("goal").allocations.len(), 1);
    assert!(is(
        &write(&s, |r| records::share_out(
            r,
            &[shares(fd.id, &[(car.id, 100)])]
        )),
        "invalid"
    ));

    // The flat is shared with the car, so the house cannot go yet.
    assert!(is(
        &write(&s, |r| records::delete_goal(r, house.id)),
        "invalid"
    ));
    write(&s, |r| {
        records::share_out(r, &[shares(flat.id, &[(car.id, 100)])])
    })
    .expect("moved");
    write(&s, |r| records::delete_goal(r, house.id)).expect("deleted");
    let left: Vec<_> = write(&s, |r| Ok(r.allocations_of_asset(fd.id)?)).expect("read");
    assert!(left.is_empty(), "the closed holding's shares went with it");
    assert_eq!(svc.goals().expect("goals").len(), 1);
}

#[test]
fn cards_change_only_what_is_sent() {
    let s = store();
    let m = write(&s, |r| records::create_member(r, "ABCPA0001A", "Asha")).expect("member");
    let mut fields = serde_json::Map::new();
    fields.insert("Bank".into(), serde_json::Value::from("Ünïcode"));
    let c = write(&s, |r| {
        records::create_card(
            r,
            &CardInput {
                category: FamilyCategory::Bank,
                label: "  Savings ".into(),
                member_id: Some(m.id),
                fields: Some(fields),
                notes: Some("made up".into()),
            },
        )
    })
    .expect("card");
    assert_eq!(c.label, "Savings");
    let stored = write(&s, |r| Ok(r.family_info(c.id)?.expect("card"))).expect("read");
    assert_eq!(
        stored.fields_json.as_deref(),
        Some(r#"{"Bank": "\u00dcn\u00efcode"}"#),
        "as Python's json.dumps"
    );

    let c = write(&s, |r| {
        records::update_card(
            r,
            c.id,
            &CardChange {
                notes: Patch::Clear,
                ..CardChange::default()
            },
        )
    })
    .expect("update");
    assert_eq!(
        (c.member_id, c.notes.clone(), c.label.as_str()),
        (Some(m.id), None, "Savings")
    );
    assert!(c.fields.is_some());
    let c = write(&s, |r| {
        records::update_card(
            r,
            c.id,
            &CardChange {
                member_id: Patch::Clear,
                ..CardChange::default()
            },
        )
    })
    .expect("shared");
    assert_eq!(c.member_id, None);
    assert!(is(
        &write(&s, |r| records::update_card(
            r,
            c.id,
            &CardChange {
                label: Some(" ".into()),
                ..CardChange::default()
            }
        )),
        "invalid"
    ));
    assert!(is(
        &write(&s, |r| records::update_card(
            r,
            c.id,
            &CardChange {
                member_id: Patch::Set(9),
                ..CardChange::default()
            }
        )),
        "not found"
    ));
    assert_eq!(
        write(&s, |r| records::cards(r, None, None))
            .expect("list")
            .len(),
        1
    );
    write(&s, |r| records::delete_card(r, c.id)).expect("deleted");
    assert!(is(&write(&s, |r| records::card(r, c.id)), "not found"));
}

#[test]
fn entry_rules_send_statements_to_their_importer() {
    let rules = EntryRules {
        mailbox_ready: false,
        off: false,
    };
    let mf = rules.typed(AssetType::Mf, None, None);
    assert_eq!(mf.status, "blocked");
    assert_eq!(
        mf.message,
        "This is not typed in, because a statement has it. Import the CDSL, MF Central or CAMS statement instead."
    );
    assert_eq!(
        rules
            .typed(AssetType::Gold, Some("INF000000000"), None)
            .status,
        "blocked",
        "a gold ETF"
    );
    assert_eq!(
        rules
            .typed(AssetType::Gold, Some("inf000000000"), None)
            .status,
        "confirm"
    );
    assert_eq!(
        rules
            .typed(AssetType::Fd, None, Some("State Bank of India"))
            .status,
        "blocked"
    );
    assert_eq!(
        rules
            .typed(AssetType::Fd, None, Some("Sbiland Bank"))
            .status,
        "confirm"
    );
    let fd = rules.typed(AssetType::Fd, None, None);
    assert!(is(&EntryRules::enforce(&fd, false), "confirm"));
    assert!(EntryRules::enforce(&fd, true).is_ok());
    assert!(is(
        &rules.allow_new(AssetType::Ppf, true, None),
        "forbidden"
    ));

    let mailbox = EntryRules {
        mailbox_ready: true,
        off: false,
    };
    assert!(
        mailbox
            .typed(AssetType::Mf, None, None)
            .message
            .starts_with("This is not typed in, because a statement has it. Email")
    );
    let off = EntryRules {
        mailbox_ready: true,
        off: true,
    };
    assert_eq!(off.typed(AssetType::Mf, None, None).status, "open");
}

#[test]
fn rates_list_by_instrument_latest_first() {
    let p = Portfolio::default();
    let all = records::interest_rates(&p, None);
    let first_ppf = all
        .iter()
        .position(|r| r.instrument == Instrument::Ppf)
        .expect("ppf");
    assert!(
        all[..first_ppf]
            .iter()
            .all(|r| r.instrument == Instrument::Epf)
    );
    assert!(
        all.windows(2).all(
            |w| w[0].instrument != w[1].instrument || w[0].effective_from > w[1].effective_from
        )
    );
    assert!(
        records::interest_rates(&p, Some(Instrument::Ppf))
            .iter()
            .all(|r| r.instrument == Instrument::Ppf)
    );
    assert!(records::interest_rate_on(&p, Instrument::Ppf, date(2025, 6, 1)).is_ok());
    assert!(is(
        &records::interest_rate_on(&p, Instrument::Ppf, date(1900, 1, 1)),
        "not found"
    ));
}

#[test]
fn snapshots_are_taken_on_indias_date_per_member() {
    let s = store();
    let svc = RecordsService::new(Arc::clone(&s), Arc::new(Fixed));
    // No members: one for the household.
    let rows = svc.take_snapshot().expect("snapshot");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].member_id, rows[0].date),
        (None, date(2026, 12, 21))
    );

    let m = write(&s, |r| records::create_member(r, "ABCPA0001A", "Asha")).expect("member");
    let mut flat = asset("Flat", AssetType::RealEstate);
    flat.member_id = Some(m.id);
    let a = write(&s, |r| records::create_asset(r, &flat)).expect("asset");
    write(&s, |r| {
        records::create_valuation(r, a.id, date(2026, 1, 1), 1000.25, "manual", None)
    })
    .expect("value");
    let rows = svc.take_snapshot().expect("snapshot");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].member_id, rows[0].total_value),
        (Some(m.id), Paise(100_025))
    );
    assert_eq!(rows[0].breakdown_json, r#"{"REAL_ESTATE": 100025}"#);
    let again = svc.take_snapshot().expect("again");
    assert_eq!(again.len(), 1, "today's is replaced");

    let days = svc.net_worth(None, None, None).expect("history");
    assert_eq!(days.len(), 1);
    assert_eq!(days[0].total_value_inr, 1000.25);
    assert!(
        svc.net_worth(Some(date(2027, 1, 1)), None, None)
            .expect("none")
            .is_empty(),
        "no snapshot that late"
    );
}

#[test]
fn what_python_refuses_before_looking_anything_up() {
    let s = store();
    let a = write(&s, |r| {
        records::create_asset(r, &asset("Made-up Fund", AssetType::Mf))
    })
    .expect("asset");
    let mut unnamed = txn(TxnType::Buy, 10.0, None);
    unnamed.txn_id = Some(String::new());
    let t = write(&s, |r| records::create_txn(r, a.id, &unnamed)).expect("saved");
    assert_eq!(
        t.txn_id.len(),
        64,
        "an empty ID is worked out, as Python's `or`"
    );
    assert!(is(
        &write(&s, |r| records::txns_page(r, a.id, 0, 10)),
        "invalid"
    ));
    let mut ancient = txn(TxnType::Buy, 10.0, None);
    ancient.date = date(1066, 10, 14);
    assert!(is(
        &write(&s, |r| records::create_txn(r, a.id, &ancient)),
        "invalid"
    ));
    let mut orphan = asset("Orphan", AssetType::Mf);
    orphan.member_id = Some(42);
    assert!(is(
        &write(&s, |r| records::create_asset(r, &orphan)),
        "not found"
    ));
    assert!(is(
        &write(&s, |r| records::update_card(
            r,
            999,
            &CardChange {
                label: Some(" ".into()),
                ..CardChange::default()
            }
        )),
        "invalid"
    ));
    let svc = RecordsService::new(Arc::clone(&s), Arc::new(Fixed));
    assert!(is(&svc.try_projection(999, f64::NAN, 10.0), "invalid"));
    assert!(is(&svc.try_projection(999, 0.0, 31.0), "invalid"));
}

#[test]
fn debug_output_leaves_out_what_a_card_says() {
    let c = CardInput {
        category: FamilyCategory::Bank,
        label: "Savings".into(),
        member_id: None,
        fields: None,
        notes: Some("made-up secret note".into()),
    };
    assert!(!format!("{c:?}").contains("secret"));
}

// ── The first-time setup ─────────────────────────────────────────────────────

#[test]
fn the_setup_says_what_is_still_missing() {
    use dhan_services::setup::{self, Change, Owned};
    let s = store();
    let me = write(&s, |r| records::create_member(r, "ABCPE1234F", "Asha"))
        .expect("member")
        .id;
    let change = |c: Change| write(&s, |r| setup::change(r, &c));
    let tick = |kind, on| Change {
        tick: Some((
            Owned {
                member_id: me,
                kind,
            },
            on,
        )),
        ..Change::default()
    };
    // Untouched: nothing to say, for a household from before the setup too.
    let fresh = write(&s, |r| setup::state(r)).expect("state");
    assert!(!fresh.incomplete && !fresh.banner && fresh.owned.is_empty());

    let ticked = change(tick(AssetType::Nps, true)).expect("tick");
    assert!(ticked.incomplete && ticked.banner);
    assert_eq!(ticked.missing.len(), 1);
    // Ticked twice is once.
    let again = change(tick(AssetType::Nps, true)).expect("tick");
    assert_eq!(again.owned.len(), 1);

    // Accepting the risk closes the banner, not the gap.
    let accept = change(Change {
        accepted: Some(true),
        ..Change::default()
    })
    .expect("accept");
    assert!(accept.incomplete && !accept.banner && accept.accepted);
    // Something new to bring in is worth a new word.
    assert!(change(tick(AssetType::Epf, true)).expect("tick").banner);
    change(tick(AssetType::Epf, false)).expect("untick");

    // A holding of that kind, closed or not, settles it; another member's does not.
    let mut nps = asset("NPS Tier I", AssetType::Nps);
    write(&s, |r| records::create_asset(r, &nps)).expect("nobody's");
    assert!(write(&s, |r| setup::state(r)).expect("state").incomplete);
    nps.member_id = Some(me);
    nps.name = "NPS Tier I of Asha".into();
    write(&s, |r| records::create_asset(r, &nps)).expect("hers");
    let done = write(&s, |r| setup::state(r)).expect("state");
    assert!(!done.incomplete && !done.banner && done.missing.is_empty());

    // Refused: a person who is not there, and a kind no statement brings.
    let stranger = Change {
        tick: Some((
            Owned {
                member_id: 99,
                kind: AssetType::Mf,
            },
            true,
        )),
        ..Change::default()
    };
    assert!(matches!(change(stranger), Err(ServiceError::NotFound(_))));
    assert!(matches!(
        change(tick(AssetType::RealEstate, true)),
        Err(ServiceError::Invalid(_))
    ));
}

#[test]
fn a_skipped_setup_is_incomplete_until_something_is_in() {
    use dhan_services::setup::{self, Change};
    let s = store();
    let me = write(&s, |r| records::create_member(r, "ABCPE1234F", "Asha"))
        .expect("member")
        .id;
    let skip = Change {
        skipped: Some(true),
        ..Change::default()
    };
    let skipped = write(&s, |r| setup::change(r, &skip)).expect("skip");
    assert!(skipped.incomplete && skipped.banner && skipped.missing.is_empty());
    let mut fund = asset("A fund", AssetType::Mf);
    fund.member_id = Some(me);
    write(&s, |r| records::create_asset(r, &fund)).expect("fund");
    assert!(!write(&s, |r| setup::state(r)).expect("state").incomplete);
}
