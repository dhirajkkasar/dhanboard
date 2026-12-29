//! A loan on the Family page, today: about what is owed, and the month it would be paid off.

use dhan_itr::family::{FamilyCard, LoanToday, loan_today};
use jiff::civil::{Date, date};
use serde_json::{Value, json};

fn loan(fields: Value) -> FamilyCard {
    let Value::Object(fields) = fields else {
        panic!("an object");
    };
    FamilyCard {
        category: "LOAN".into(),
        label: "Home Loan".into(),
        fields: fields.into_iter().collect(),
    }
}

const TODAY: Date = date(2026, 12, 20);

#[test]
fn a_balance_from_this_month_is_owed_as_it_is_and_paid_off_by_the_emi() {
    // 1,00,000 at 1% a month, 10,000 a month: ten payments and a part.
    let l = loan(
        json!({"Balance Owed": "1,00,000", "Balance As Of": "05/12/2026", "Interest Rate": "12", "EMI": "10,000"}),
    );
    let t = loan_today(&l, TODAY).expect("open");
    assert_eq!(t.owed, Some(100_000.0));
    assert_eq!(t.paid_off, Some(date(2027, 11, 1)));
    assert_eq!(t.note, None);
}

#[test]
fn an_older_balance_is_brought_to_this_month_as_the_return_does() {
    let l = loan(
        json!({"Balance Owed": "100000", "Balance As Of": "5 Oct 2026", "Interest Rate": "12%", "EMI": "10000"}),
    );
    let t = loan_today(&l, TODAY).expect("open");
    let owed = t.owed.expect("owed");
    assert!((owed - 81_910.0).abs() < 1e-6, "{owed}");
    assert_eq!(t.paid_off, Some(date(2027, 9, 1)));
    // Never more than was borrowed.
    let l = loan(
        json!({"Amount": "50000", "Balance Owed": "100000", "Balance As Of": "5 Oct 2026", "Interest Rate": "12", "EMI": "1"}),
    );
    assert_eq!(loan_today(&l, TODAY).expect("open").owed, Some(50_000.0));
}

#[test]
fn what_a_card_lacks_is_said_and_nothing_is_guessed() {
    let t = loan_today(&loan(json!({"Lender": "Made-up Bank"})), TODAY).expect("open");
    assert_eq!((t.owed, t.paid_off), (None, None));
    assert_eq!(
        t.note.as_deref(),
        Some("Add \"Balance Owed\" and \"Balance As Of\" to work out what is owed")
    );
    let t = loan_today(
        &loan(json!({"Balance Owed": "100000", "Balance As Of": "05/10/2026"})),
        TODAY,
    )
    .expect("open");
    assert_eq!((t.owed, t.paid_off), (None, None));
    assert_eq!(
        t.note.as_deref(),
        Some("Add \"Interest Rate\" and \"EMI\" to work out what is owed now")
    );
    let t = loan_today(
        &loan(json!({"Balance Owed": "100000", "Balance As Of": "05/12/2026"})),
        TODAY,
    )
    .expect("open");
    assert_eq!((t.owed, t.paid_off), (Some(100_000.0), None));
    assert_eq!(
        t.note.as_deref(),
        Some("Add \"Interest Rate\" and \"EMI\" to work out when it ends")
    );
}

#[test]
fn an_emi_below_the_interest_never_pays_it_off() {
    let l = loan(
        json!({"Balance Owed": "100000", "Balance As Of": "05/12/2026", "Interest Rate": "12", "EMI": "1000"}),
    );
    let t = loan_today(&l, TODAY).expect("open");
    assert_eq!(t.owed, Some(100_000.0));
    assert_eq!(t.paid_off, None);
    assert_eq!(
        t.note.as_deref(),
        Some("At this EMI the loan is not paid off within a hundred years")
    );
}

#[test]
fn a_closed_or_finished_loan_is_left_out() {
    for status in ["Closed", "paid", "Repaid"] {
        assert_eq!(
            loan_today(&loan(json!({"Status": status, "Balance Owed": "1"})), TODAY),
            None
        );
    }
    let l = loan(
        json!({"Balance Owed": "0", "Balance As Of": "05/12/2026", "Interest Rate": "9", "EMI": "5000"}),
    );
    let t = loan_today(&l, TODAY).expect("open");
    assert_eq!((t.owed, t.paid_off), (Some(0.0), None));
    assert_eq!(t.note.as_deref(), Some("Nothing is owed"));
}

#[test]
fn the_answer_is_a_plain_value() {
    let t = LoanToday {
        owed: None,
        paid_off: None,
        note: None,
    };
    assert_eq!(t.clone(), t);
}
