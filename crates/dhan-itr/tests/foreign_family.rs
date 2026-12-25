//! Ported from the Python unit tests of Schedules FA, FSI and TR1 and of the Family-page
//! figures for Schedule AL. All details are made up.
#![allow(clippy::float_cmp, clippy::unwrap_used)]

use dhan_itr::al::PropertyFound;
use dhan_itr::family::{FamilyCard, amount, family_assets, owed_on};
use dhan_itr::foreign::{
    ForeignAssetRow, ForeignIncomeRow, build_schedule_fa, build_schedule_fsi, build_schedule_tr1,
    calendar_year_window, country_code, relief_for,
};
use jiff::civil::date;
use serde_json::json;

const AY: &str = "2026-27";

#[test]
fn country_codes_come_from_the_schema() {
    assert_eq!(country_code("UNITED STATES OF AMERICA", AY).unwrap(), "2");
    assert_eq!(country_code("united states of america", AY).unwrap(), "2");
    assert_eq!(country_code(" usa ", AY).unwrap(), "2");
    let err = country_code("ATLANTIS", AY).unwrap_err().to_string();
    assert_eq!(
        err,
        "Unsupported foreign country 'ATLANTIS' — use the name from the ITR country list"
    );
    assert_eq!(
        calendar_year_window("2025-26"),
        Some((date(2025, 1, 1), date(2025, 12, 31)))
    );
}

#[test]
fn a_foreign_asset_row_carries_every_field() {
    let row = ForeignAssetRow {
        address: "1 Example St, Wilmington".into(),
        zip_code: "19801".into(),
        acquire_date: "2023-05-10".into(),
        initial: 100_000.0,
        peak: 150_000.0,
        closing: 140_000.0,
        gross_paid: 2_000.0,
        gross_proceeds: 30_000.0,
        ..ForeignAssetRow::new("UNITED STATES OF AMERICA", "Acme Inc")
    };
    let fa = build_schedule_fa(&[row], 2025, AY).unwrap().unwrap();
    assert_eq!(
        fa["DtlsForeignEquityDebtInterest"][0],
        json!({
            "CountryName": "UNITED STATES OF AMERICA", "CountryCodeExcludingIndia": "2", "NameOfEntity": "Acme Inc",
            "AddressOfEntity": "1 Example St, Wilmington", "ZipCode": "19801", "NatureOfEntity": "LISTED FOREIGN COMPANY",
            "InterestAcquiringDate": "2023-05-10", "InitialValOfInvstmnt": 100_000, "PeakBalanceDuringPeriod": 150_000,
            "ClosingBalance": 140_000, "TotGrossAmtPaidCredited": 2_000, "TotGrossProceeds": 30_000,
        })
    );
    let fa = build_schedule_fa(&[ForeignAssetRow::new("SINGAPORE", "Acme Pte")], 2025, AY)
        .unwrap()
        .unwrap();
    assert_eq!(
        fa["DtlsForeignEquityDebtInterest"][0]["InterestAcquiringDate"],
        "2025-01-01"
    );
    assert_eq!(build_schedule_fa(&[], 2025, AY).unwrap(), None);
    for (given, filed) in [
        ("98109-5210", "98109"),
        (" 19801 ", "19801"),
        ("SW1A 2AA", "SW1A 2AA"),
        ("100-0001", "100-0001"),
        ("", "NA"),
    ] {
        let row = ForeignAssetRow {
            zip_code: given.into(),
            ..ForeignAssetRow::new("UNITED STATES OF AMERICA", "Acme Inc")
        };
        let fa = build_schedule_fa(&[row], 2025, AY).unwrap().unwrap();
        assert_eq!(
            fa["DtlsForeignEquityDebtInterest"][0]["ZipCode"], filed,
            "{given}"
        );
    }
}

fn income(country: &str, paid: f64, payable: f64, section: &str) -> ForeignIncomeRow {
    ForeignIncomeRow {
        country: country.into(),
        tin: String::new(),
        dividends: 100_000.0,
        tax_paid_abroad: paid,
        tax_payable_inr: payable,
        relief_section: section.into(),
        relief_inr: None,
    }
}

#[test]
fn foreign_income_and_the_credit_for_tax_paid_abroad() {
    assert_eq!(
        relief_for(&income(
            "UNITED STATES OF AMERICA",
            15_000.0,
            30_000.0,
            "90"
        )),
        15_000.0
    );
    assert_eq!(
        relief_for(&income(
            "UNITED STATES OF AMERICA",
            45_000.0,
            30_000.0,
            "90"
        )),
        30_000.0
    );
    let fsi = build_schedule_fsi(
        &[ForeignIncomeRow {
            tin: "000-00-0000".into(),
            ..income("UNITED STATES OF AMERICA", 15_000.0, 30_000.0, "90")
        }],
        AY,
    )
    .unwrap()
    .unwrap();
    let row = &fsi["ScheduleFSIDtls"][0];
    assert_eq!(
        (
            row["CountryCodeExcludingIndia"].as_str(),
            row["TaxIdentificationNo"].as_str()
        ),
        (Some("2"), Some("000-00-0000"))
    );
    assert_eq!(
        row["IncOthSrc"],
        json!({"IncFrmOutsideInd": 100_000, "TaxPaidOutsideInd": 15_000, "TaxPayableinInd": 30_000, "TaxReliefinInd": 15_000})
    );
    assert_eq!(
        row["IncFromSal"],
        json!({"IncFrmOutsideInd": 0, "TaxPaidOutsideInd": 0, "TaxPayableinInd": 0, "TaxReliefinInd": 0})
    );
    assert_eq!(row["TotalCountryWise"], row["IncOthSrc"]);
    let tr1 = build_schedule_tr1(
        &[
            income("UNITED STATES OF AMERICA", 15_000.0, 30_000.0, "90"),
            ForeignIncomeRow {
                dividends: 50_000.0,
                ..income("SINGAPORE", 8_000.0, 8_000.0, "91")
            },
        ],
        AY,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        (
            &tr1["TotalTaxPaidOutsideIndia"],
            &tr1["TotalTaxReliefOutsideIndia"],
            &tr1["TaxReliefOutsideIndiaDTAA"],
            &tr1["TaxReliefOutsideIndiaNotDTAA"]
        ),
        (
            &json!(23_000),
            &json!(23_000),
            &json!(15_000),
            &json!(8_000)
        )
    );
    assert_eq!(
        build_schedule_tr1(
            &[income("UNITED STATES OF AMERICA", 0.0, 30_000.0, "90")],
            AY
        )
        .unwrap(),
        None
    );
    assert_eq!(
        build_schedule_tr1(
            &[income("UNITED STATES OF AMERICA", 15_000.0, 0.0, "90")],
            AY
        )
        .unwrap(),
        None
    );
    assert_eq!(build_schedule_fsi(&[], AY).unwrap(), None);
    let err = build_schedule_tr1(&[income("UNITED STATES OF AMERICA", 1.0, 1.0, "89")], AY)
        .unwrap_err()
        .to_string();
    assert_eq!(
        err,
        "Unsupported relief section '89' — expected one of ('90', '90A', '91')"
    );
}

const END: jiff::civil::Date = date(2026, 3, 31);

fn card(category: &str, label: &str, fields: &[(&str, &str)]) -> FamilyCard {
    FamilyCard {
        category: category.into(),
        label: label.into(),
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), json!(v)))
            .collect(),
    }
}

fn tracked(description: &str, amount: f64) -> PropertyFound {
    PropertyFound {
        description: description.into(),
        amount,
        ..PropertyFound::default()
    }
}

#[test]
fn amounts_are_read_as_people_write_them() {
    for (text, value) in [
        ("₹25,00,000", Some(2_500_000.0)),
        ("1 cr", Some(1e7)),
        ("1.5 crore", Some(1.5e7)),
        ("Rs 7 lakh", Some(700_000.0)),
        ("11L", Some(1_100_000.0)),
        ("5000", Some(5000.0)),
        ("", None),
        ("None", None),
    ] {
        assert_eq!(amount(text), value, "{text}");
    }
}

#[test]
fn homes_at_the_owners_share_and_once_with_the_tracker() {
    let found = family_assets(
        &[card(
            "PROPERTY",
            "Lake View",
            &[
                ("Cost", "1 cr"),
                ("Share", "40%"),
                ("Owners", "A / B"),
                ("Date Acquired", "09/11/2020"),
                ("Address", "A-1, Lake Road, Baner, Pune 411045"),
            ],
        )],
        END,
        &[],
    );
    assert_eq!(
        serde_json::to_value(&found.immovable).unwrap(),
        json!([{"description": "Lake View", "amount": 4_000_000.0,
        "line1": "A-1", "area": "Lake Road, Baner", "city": "Pune", "pin": 411045}])
    );
    assert!(found.sources["immovable"][0].contains("40%"));
    let found = family_assets(
        &[card(
            "PROPERTY",
            "Lake View",
            &[("Cost", "1 cr"), ("Owners", "A / B")],
        )],
        END,
        &[],
    );
    assert!(found.immovable.is_empty() && found.notes[0].contains("more than one owner"));
    assert!(
        family_assets(&[card("PROPERTY", "Lake View", &[])], END, &[]).notes[0]
            .contains("Lake View")
    );
    let later = family_assets(
        &[card(
            "PROPERTY",
            "Lake View",
            &[("Cost", "1 cr"), ("Date Acquired", "01/04/2026")],
        )],
        END,
        &[],
    );
    assert!(later.immovable.is_empty() && later.notes.is_empty());
    let tracker = [
        tracked("Lake View Flat 1", 9_000_000.0),
        tracked("Plot", 5.0),
    ];
    let found = family_assets(
        &[card("PROPERTY", "Lake View", &[("Cost", "1 cr")])],
        END,
        &tracker,
    );
    let listed: Vec<_> = found
        .immovable
        .iter()
        .map(|p| (p.description.as_str(), p.amount))
        .collect();
    assert_eq!(listed, [("Lake View", 1e7), ("Plot", 5.0)]);
    let found = family_assets(
        &[card(
            "PROPERTY",
            "Lake View",
            &[("Address", "A-1, Baner, Pune 411045")],
        )],
        END,
        &tracker,
    );
    assert_eq!(
        (found.immovable[0].amount, found.immovable[0].pin),
        (9_000_000.0, Some(411045))
    );
}

#[test]
fn loans_on_31_march() {
    assert!((owed_on(100_000.0, date(2026, 4, 30), 12.0, 11_000.0, END) - 109_900.99).abs() < 0.01);
    assert!((owed_on(109_900.99, date(2026, 2, 28), 12.0, 11_000.0, END) - 100_000.0).abs() < 0.01);
    assert_eq!(
        owed_on(10_000.0, date(2026, 1, 31), 12.0, 11_000.0, END),
        0.0
    );
    let loan = [
        ("Amount", "₹25,00,000"),
        ("EMI", "11,000"),
        ("Interest Rate", "12%"),
        ("Balance Owed", "1,00,000"),
        ("Balance As Of", "30/04/2026"),
    ];
    let open = [&loan[..], &[("Status", "Open")]].concat();
    let closed = [&loan[..], &[("Status", "Closed")]].concat();
    let found = family_assets(
        &[card("LOAN", "Top-up", &open), card("LOAN", "Old", &closed)],
        END,
        &[],
    );
    assert_eq!(found.amounts["liabilities"], 109_901);
    assert!(found.sources["liabilities"][0].contains("100,000 on 30/04/2026"));
    let car = [
        ("Amount", "1,05,000"),
        ("EMI", "11,000"),
        ("Interest Rate", "12"),
        ("Balance Owed", "1,00,000"),
        ("Balance As Of", "30/04/2026"),
    ];
    assert_eq!(
        family_assets(&[card("LOAN", "Car", &car)], END, &[]).amounts["liabilities"],
        105_000
    );
    let found = family_assets(
        &[card(
            "LOAN",
            "Top-up",
            &[("Status", "Open"), ("Amount", "25,00,000")],
        )],
        END,
        &[],
    );
    assert!(!found.amounts.contains_key("liabilities") && found.notes[0].contains("Top-up"));
    let all_closed = family_assets(&[card("LOAN", "Old", &[("Status", "Closed")])], END, &[]);
    assert_eq!(
        all_closed.amounts.into_iter().collect::<Vec<_>>(),
        [("liabilities".to_owned(), 0)]
    );
}

#[test]
fn vehicles_and_life_insurance() {
    let found = family_assets(
        &[
            card("VEHICLE", "Car", &[("Cost", "6 lakh")]),
            card("VEHICLE", "Scooter", &[("Cost", "1,00,000")]),
            card(
                "VEHICLE",
                "New",
                &[("Cost", "9 lakh"), ("Bought On", "2026-05-01")],
            ),
        ],
        END,
        &[],
    );
    assert_eq!(found.amounts["vehicles"], 700_000);
    let policy = card(
        "INSURANCE",
        "Term plan",
        &[
            ("Type", "Life Insurance"),
            ("Annual Premium", "14,000"),
            ("Sum Assured", "1 cr"),
            ("Started On", "04/11/2023"),
        ],
    );
    assert_eq!(
        family_assets(&[policy], END, &[]).amounts["insurance"],
        42_000
    );
    assert!(
        family_assets(
            &[card(
                "INSURANCE",
                "Health",
                &[("Type", "Health Insurance"), ("Annual Premium", "14,000")]
            )],
            END,
            &[]
        )
        .amounts
        .is_empty()
    );
    let unknown = family_assets(
        &[card(
            "INSURANCE",
            "Term plan",
            &[("Type", "Life Insurance"), ("Annual Premium", "14,000")],
        )],
        END,
        &[],
    );
    assert!(!unknown.amounts.contains_key("insurance"));
    assert!(
        unknown.notes[0].contains("Started On") && !unknown.notes[0].contains("Annual Premium")
    );
}

/// Cases the reviews found, with Python 3.13's answers.
#[test]
fn text_follows_pythons_unicode() {
    // Digits and letters added after Unicode 15.1 are none of these to Python.
    assert_eq!(amount("13\u{16130} lakh"), Some(13.0));
    assert_eq!(amount("\u{10d45} 5 lakh"), Some(500_000.0));
    let row = ForeignAssetRow {
        zip_code: "9810\u{10d40}-5210".into(),
        ..ForeignAssetRow::new("USA", "Acme Inc")
    };
    let fa = build_schedule_fa(&[row], 2025, AY).unwrap().unwrap();
    assert_eq!(
        fa["DtlsForeignEquityDebtInterest"][0]["ZipCode"],
        "9810\u{10d40}-5210"
    );
    let found = family_assets(
        &[card(
            "PROPERTY",
            "Lake View",
            &[("Cost", "1 cr"), ("Owners", "\u{10d50}and")],
        )],
        END,
        &[],
    );
    assert!(found.notes[0].contains("more than one owner"));
    // Python's repr escapes private-use characters; long text is cut short.
    let err = country_code("\u{e000}", AY).unwrap_err().to_string();
    assert!(err.contains(r"'\ue000'"), "{err}");
    let err = country_code(&"X".repeat(10_000), AY)
        .unwrap_err()
        .to_string();
    assert!(err.len() < 200, "{err}");
    // Python reads a field that is not text with str().
    let fields = [("Cost".to_owned(), json!(["1 cr"]))].into_iter().collect();
    let listed = FamilyCard {
        category: "VEHICLE".into(),
        label: "Car".into(),
        fields,
    };
    assert_eq!(listed.get("cost"), "['1 cr']");
    assert_eq!(
        family_assets(&[listed], END, &[]).amounts["vehicles"],
        10_000_000
    );
}

#[test]
fn figures_no_return_can_hold_are_noted_not_filed() {
    let huge = family_assets(
        &[card("VEHICLE", "Car", &[("Cost", &"9".repeat(400))])],
        END,
        &[],
    );
    assert!(huge.amounts.is_empty() && huge.notes[0].contains("without a cost"));
    let loan = [
        ("Amount", ""),
        ("EMI", "1"),
        ("Interest Rate", "850"),
        ("Balance Owed", "1,00,000"),
        ("Balance As Of", "30/04/2020"),
    ];
    let found = family_assets(&[card("LOAN", "Top-up", &loan)], END, &[]);
    assert!(
        !found.amounts.contains_key("liabilities")
            && found.notes[0].contains("more than a return can hold"),
        "{:?}",
        found.notes
    );
    assert!(dhan_itr::foreign::parse_sbi_rates("\nDATE,TT BUY\n2025-01-07,83.33\n").is_err());
    assert!(
        dhan_itr::foreign::parse_sbi_rates(&"x".repeat(dhan_itr::foreign::MAX_SBI_BYTES + 1))
            .is_err()
    );
    let rows = dhan_itr::foreign::parse_sbi_rates("DATE,TT BUY\n2025-01-01,inf\n2025-01-02,inf\n")
        .unwrap_err()
        .to_string();
    assert!(rows.contains("Could not read"), "{rows}");
}

#[test]
fn private_details_stay_out_of_debug_output() {
    let row = ForeignIncomeRow {
        tin: "000-11-2222".into(),
        ..income("SINGAPORE", 1.0, 1.0, "91")
    };
    assert!(!format!("{row:?}").contains("000-11-2222"));
    let home = PropertyFound {
        line1: Some("Flat 9".into()),
        pin: Some(411_045),
        ..tracked("Lake View", 1.0)
    };
    assert!(!format!("{home:?}").contains("Flat 9") && !format!("{home:?}").contains("411045"));
    let c = card("LOAN", "Top-up", &[("Account", "1234")]);
    assert!(!format!("{c:?}").contains("1234"));
}
