//! The open loans on the Family page, today.

use std::sync::Arc;

use dhan_ports::{Clock, FamilyCategory, Store};
use dhan_services::records::{self, CardInput, LoanRow};
use dhan_store::{Database, SqliteStore};
use jiff::Timestamp;
use jiff::civil::{Date, date};
use serde_json::json;

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        "2026-12-20T06:30:00Z".parse().expect("time")
    }
    fn today(&self) -> Date {
        date(2026, 12, 20)
    }
}

fn card(s: &SqliteStore, category: FamilyCategory, label: &str, fields: &serde_json::Value) -> i64 {
    s.write(|r| {
        records::create_card(
            r,
            &CardInput {
                category,
                label: label.into(),
                member_id: Some(1),
                fields: fields.as_object().cloned(),
                notes: None,
            },
        )
    })
    .expect("card")
    .id
}

#[test]
fn each_open_loan_says_what_is_owed_and_when_it_ends() {
    let s = SqliteStore::new(Database::open_in_memory().expect("db"), Arc::new(Fixed));
    s.write(|r| records::create_member(r, "ABCPE1234F", "Asha"))
        .expect("member");
    let home = card(
        &s,
        FamilyCategory::Loan,
        "Home Loan",
        &json!({"Lender": "Made-up Bank", "Balance Owed": "1,00,000", "Balance As Of": "05/12/2026", "Interest Rate": "12", "EMI": "10,000"}),
    );
    let car = card(
        &s,
        FamilyCategory::Loan,
        "Car Loan",
        &json!({"Lender": "Made-up Finance"}),
    );
    card(
        &s,
        FamilyCategory::Loan,
        "Old Loan",
        &json!({"Status": "Closed"}),
    );
    card(
        &s,
        FamilyCategory::Bank,
        "Savings",
        &json!({"Balance Owed": "5"}),
    );
    let loans: Vec<LoanRow> = s
        .read(|r| records::loans(r, date(2026, 12, 20)))
        .expect("loans");
    assert_eq!(loans.len(), 2, "closed loans and other cards are left out");
    assert_eq!(
        (
            loans[0].card_id,
            loans[0].member_id,
            loans[0].label.as_str()
        ),
        (home, Some(1), "Home Loan")
    );
    assert_eq!(loans[0].owed, Some(100_000.0));
    assert_eq!(loans[0].paid_off, Some(date(2027, 11, 1)));
    assert_eq!(loans[0].note, None);
    assert_eq!(loans[1].card_id, car);
    assert_eq!(loans[1].owed, None);
    assert!(
        loans[1]
            .note
            .as_deref()
            .is_some_and(|n| n.contains("Balance Owed"))
    );
}
