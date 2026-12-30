//! The monthly email read from the tracker and sent, as Python's `test_monthly_summary.py`
//! checks it, on a made-up household.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use dhan_domain::{Asset, AssetClass, AssetType, Compounding, DepositType, Member, Paise, Pan};
use dhan_ports::{
    Clock, Deposit, FamilyCategory, MailSender, MailboxError, Notifier, PortfolioSnapshot, Repos,
    Store,
};
use dhan_services::ServiceError;
use dhan_services::inbox::summary::{SummaryService, inr};
use dhan_services::inbox::{CheckResponse, CheckedFile, SummaryEmail};
use dhan_services::records::{self, CardInput};
use dhan_store::{Database, SqliteStore};
use jiff::Timestamp;
use jiff::civil::{Date, date};

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        "2026-12-22T06:00:00Z".parse().expect("time")
    }
    fn today(&self) -> Date {
        date(2026, 12, 22)
    }
}

#[derive(Default)]
struct Outbox {
    sent: Mutex<Vec<[String; 4]>>,
    broken: bool,
}

impl MailSender for Outbox {
    fn send(&self, to: &str, subject: &str, text: &str, html: &str) -> Result<(), MailboxError> {
        if self.broken {
            return Err(MailboxError("no network".into()));
        }
        self.sent
            .lock()
            .expect("lock")
            .push([to.into(), subject.into(), text.into(), html.into()]);
        Ok(())
    }
}

#[derive(Default)]
struct Notes(Mutex<Vec<String>>);

impl Notifier for Notes {
    fn notify(&self, _title: &str, message: &str) {
        self.0.lock().expect("lock").push(message.into());
    }
}

fn write<T>(s: &SqliteStore, work: impl FnOnce(&mut dyn Repos) -> Result<T, ServiceError>) -> T {
    s.write(work).expect("write")
}

/// Asha (default) and Ravi; an FD of Ravi's maturing in 20 days; the household worth
/// ₹10,00,000 31 days ago.
fn household() -> Arc<SqliteStore> {
    let s = Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        Arc::new(Fixed),
    ));
    write(&s, |r| {
        let member = |pan: &str, name: &str, is_default| Member {
            id: 0,
            pan: pan.parse::<Pan>().expect("pan"),
            name: name.into(),
            is_default,
        };
        let me = r.create_member(&member("ABCDE1234F", "Asha", true))?;
        let other = r.create_member(&member("ABCPE1234F", "Ravi", false))?;
        r.replace_addresses(&BTreeMap::from([
            (me.id, vec!["asha@example.com".to_owned()]),
            (other.id, vec!["ravi@example.com".to_owned()]),
        ]))?;
        let fd = r.create_asset(&Asset {
            id: 0,
            member_id: Some(other.id),
            name: "Made-up Bank FD 50300000007777".into(),
            identifier: Some("MADEUP:50300000007777:2025-12-01".into()),
            mfapi_scheme_code: None,
            scheme_category: None,
            asset_type: AssetType::Fd,
            asset_class: AssetClass::Debt,
            currency: "INR".into(),
            is_active: true,
            notes: None,
        })?;
        r.create_deposit(&Deposit {
            asset_id: fd.row.id,
            bank: "HDFC".into(),
            fd_type: DepositType::Fd,
            principal: Paise(50_000_000),
            interest_rate_pct: 7.0,
            compounding: Compounding::Quarterly,
            start_date: date(2025, 12, 1),
            maturity_date: date(2027, 1, 11),
            maturity_amount: Some(Paise(53_600_000)),
            is_matured: false,
            tds_applicable: false,
            notes: None,
        })?;
        for (member_id, value) in [(me.id, 90_000_000), (other.id, 10_000_000)] {
            r.upsert_snapshot(&PortfolioSnapshot {
                id: 0,
                member_id: Some(member_id),
                date: date(2026, 11, 21),
                total_value: Paise(value),
                breakdown_json: "{}".into(),
            })?;
        }
        Ok(())
    });
    s
}

fn checked(status: &str, kind: &str, member_id: i64, added: i64, reasons: &[&str]) -> CheckedFile {
    CheckedFile {
        id: None,
        filename: "5030XXXXXX7777.pdf".into(),
        sender: "noreply@example.com".into(),
        subject: "Advice for ABCDE1234F".into(),
        received_at: None,
        kind: Some(kind.into()),
        member_id: Some(member_id),
        status: status.into(),
        reasons: reasons.iter().map(|r| (*r).to_owned()).collect(),
        added,
        matched: 0,
        batch_id: None,
        new: Vec::new(),
    }
}

#[test]
fn the_email_goes_to_the_default_member_with_the_month_in_figures() {
    let s = household();
    let outbox = Arc::new(Outbox::default());
    let summary = SummaryService::new(Arc::clone(&s), Arc::new(Fixed), outbox.clone());
    let check = CheckResponse {
        dry_run: false,
        ignored: 3,
        ignored_by: Vec::new(),
        ignored_emails: Vec::new(),
        files: vec![
            checked("saved", "hdfc_fd", 2, 2, &[]),
            checked(
                "waiting",
                "cdsl",
                1,
                0,
                &["Units do not reach the closing balance of ABCDE1234F"],
            ),
        ],
    };
    assert_eq!(
        summary.send(&check).expect("sent").as_deref(),
        Some("asha@example.com")
    );
    let sent = outbox.sent.lock().expect("lock");
    let [to, subject, body, html] = &sent[0];
    assert_eq!(to, "asha@example.com");
    assert_eq!(subject, "Dhanboard: your portfolio for December 2026");
    // The FD is the only holding with a value: the principal and its interest so far.
    assert!(
        body.starts_with("Dhanboard, 22 Dec 2026\n\nNet worth ₹"),
        "{body}"
    );
    assert!(body.contains("since 21 Nov 2026"), "{body}");
    for part in [body, html] {
        assert!(part.contains("HDFC FD advice for Ravi: 2 added"));
        assert!(part.contains("CDSL eCAS for Asha is waiting for you"));
        assert!(part.contains("HDFC FD of Ravi, ₹5,00,000, matures on 11 Jan 2027: ₹5,36,000"));
        assert!(part.contains("Fixed Deposits"));
        for secret in ["ABCDE1234F", "7777", ".pdf"] {
            assert!(
                !part.contains(secret) && !subject.contains(secret),
                "{secret}"
            );
        }
    }
}

#[test]
fn an_open_loan_on_the_family_page_is_in_the_email() {
    let s = household();
    let outbox = Arc::new(Outbox::default());
    let summary = SummaryService::new(Arc::clone(&s), Arc::new(Fixed), outbox.clone());
    let holdings = summary.facts().expect("facts").total;
    write(&s, |r| {
        let fields = serde_json::json!({"Balance Owed": "1,00,000", "Balance As Of": "05/12/2026", "Interest Rate": "12", "EMI": "10,000"});
        records::create_card(
            r,
            &CardInput {
                category: FamilyCategory::Loan,
                label: "Home Loan".into(),
                member_id: Some(1),
                fields: fields.as_object().cloned(),
                notes: None,
            },
        )
    });
    let check = CheckResponse {
        dry_run: false,
        ignored: 0,
        ignored_by: Vec::new(),
        ignored_emails: Vec::new(),
        files: Vec::new(),
    };
    assert_eq!(
        summary.send(&check).expect("sent").as_deref(),
        Some("asha@example.com")
    );
    let sent = outbox.sent.lock().expect("lock");
    let body = &sent[0][2];
    assert!(
        body.contains(&format!("Net worth {}.", inr(holdings - 100_000.0))),
        "{body}"
    );
    assert!(body.contains("less ₹1,00,000 owed on loans."), "{body}");
    assert!(body.contains("Home Loan, Asha: ₹1,00,000 · "), "{body}");
}

/// People added in the app: none of them is the default.
#[test]
fn with_no_default_member_the_first_with_an_address_gets_the_email() {
    let s = household();
    write(&s, |r| {
        for mut m in r.members()? {
            m.row.is_default = false;
            r.update_member(&m.row)?;
        }
        Ok(())
    });
    let summary = SummaryService::new(Arc::clone(&s), Arc::new(Fixed), Arc::new(Outbox::default()));
    let to = || summary.recipient().expect("read");
    assert_eq!(to().as_deref(), Some("asha@example.com"));
    write(&s, |r| {
        Ok(r.replace_addresses(&BTreeMap::from([(1, Vec::new())]))?)
    });
    assert_eq!(to().as_deref(), Some("ravi@example.com"));
    write(&s, |r| {
        Ok(r.replace_addresses(&BTreeMap::from([(2, Vec::new())]))?)
    });
    assert_eq!(to(), None);
}

#[test]
fn without_an_address_nothing_is_sent_and_a_failed_send_is_told() {
    let s = household();
    let outbox = Arc::new(Outbox::default());
    let summary = SummaryService::new(Arc::clone(&s), Arc::new(Fixed), outbox.clone());
    write(&s, |r| {
        Ok(r.replace_addresses(&BTreeMap::from([(1, Vec::new())]))?)
    });
    let check = CheckResponse {
        dry_run: false,
        ignored: 0,
        ignored_by: Vec::new(),
        ignored_emails: Vec::new(),
        files: Vec::new(),
    };
    assert_eq!(summary.send(&check).expect("nothing to send"), None);
    let said = summary.report(&check, &Notes::default());
    assert_eq!(said, SummaryEmail::NoAddress);
    assert!(outbox.sent.lock().expect("lock").is_empty());

    let s = household();
    let broken = Arc::new(Outbox {
        broken: true,
        ..Outbox::default()
    });
    let notes = Notes::default();
    let said = SummaryService::new(s, Arc::new(Fixed), broken).report(&check, &notes);
    assert_eq!(said, SummaryEmail::NotSent("no network".into()));
    let sent = SummaryEmail::SentTo("asha@example.com".into());
    assert!(!format!("{sent:?}").contains('@'), "no address in a log");
    assert_eq!(
        *notes.0.lock().expect("lock"),
        ["The summary email could not be sent: no network"]
    );
}
