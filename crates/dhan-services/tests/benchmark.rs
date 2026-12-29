//! The same money in a Nifty 50 index fund, beside the holdings' own.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use dhan_domain::{AssetClass, AssetType, Paise, TxnType};
use dhan_ports::{Clock, Price, Repos, Store, Web, WebRequest, WebResponse};
use dhan_services::ServiceError;
use dhan_services::market::Feeds;
use dhan_services::records::{self, NewAsset, NewTxn};
use dhan_services::returns::{BenchmarkService, INDEX_FUND, ReturnsService};
use dhan_store::{Database, SqliteStore};
use jiff::Timestamp;
use jiff::civil::{Date, date};

struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        "2026-12-20T06:30:00Z".parse().expect("time")
    }
    fn today(&self) -> Date {
        date(2026, 12, 20)
    }
}

/// mfapi.in with one made-up fund history; counts the calls.
struct Mfapi {
    body: Option<String>,
    calls: Mutex<u32>,
}

impl Web for Mfapi {
    fn get(&self, request: &WebRequest<'_>) -> Result<WebResponse, String> {
        *self.calls.lock().expect("lock") += 1;
        assert_eq!(
            request.url,
            format!("https://api.mfapi.in/mf/{}", INDEX_FUND.scheme_code)
        );
        self.body
            .clone()
            .map(|body| WebResponse { status: 200, body })
            .ok_or_else(|| "offline".into())
    }
}

fn history() -> String {
    r#"{"status":"SUCCESS","data":[{"date":"18-12-2026","nav":"20.0000"},{"date":"01-07-2025","nav":"15.0000"},{"date":"01-01-2025","nav":"10.0000"}]}"#.into()
}

fn write<T>(s: &SqliteStore, work: impl FnOnce(&mut dyn Repos) -> Result<T, ServiceError>) -> T {
    s.write(work).expect("write")
}

fn fund(s: &SqliteStore, member: i64, name: &str) -> i64 {
    write(s, |r| {
        records::create_asset(
            r,
            &NewAsset {
                name: name.into(),
                member_id: Some(member),
                identifier: None,
                mfapi_scheme_code: None,
                asset_type: AssetType::Mf,
                asset_class: AssetClass::Equity,
                currency: "INR".into(),
                is_active: true,
                notes: None,
            },
        )
    })
    .id
}

fn buy(s: &SqliteStore, asset: i64, on: Date, amount: f64, units: f64) {
    write(s, |r| {
        records::create_txn(
            r,
            asset,
            &NewTxn {
                kind: TxnType::Buy,
                date: on,
                units: Some(units),
                price_per_unit: None,
                forex_rate: None,
                amount_inr: amount,
                charges_inr: 0.0,
                txn_id: None,
                lot_id: None,
                notes: None,
            },
        )
    });
}

fn priced(s: &SqliteStore, asset: i64, rupees: i64) {
    write(s, |r| {
        r.set_price(
            asset,
            &Price {
                price: Paise(rupees * 100),
                fetched_at: Fixed.now(),
                source: Some("made up".into()),
                is_stale: false,
            },
        )?;
        Ok(())
    });
}

/// Asha and Ravi (made up), each with one fund bought on 1 January 2025.
fn household(body: Option<String>) -> (BenchmarkService<SqliteStore>, Arc<Mfapi>, i64) {
    let s = Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        Arc::new(Fixed),
    ));
    write(&s, |r| records::create_member(r, "ABCPE1234F", "Asha"));
    write(&s, |r| records::create_member(r, "ABCPF1234G", "Ravi"));
    let a = fund(&s, 1, "Made-up Flexi Cap Fund");
    buy(&s, a, date(2025, 1, 1), 1000.0, 100.0);
    priced(&s, a, 25);
    let b = fund(&s, 2, "Made-up Midcap Fund");
    buy(&s, b, date(2025, 7, 1), 3000.0, 300.0);
    priced(&s, b, 9);
    let web = Arc::new(Mfapi {
        body,
        calls: Mutex::new(0),
    });
    let mut feeds = Feeds::new(web.clone());
    feeds.pause = Duration::ZERO;
    let returns = ReturnsService::new(s, Arc::new(Fixed));
    (
        BenchmarkService::new(returns, feeds, Arc::new(Fixed), Arc::default()),
        web,
        a,
    )
}

#[test]
fn the_households_money_is_put_in_the_fund_on_the_same_days() {
    let (svc, web, _) = household(Some(history()));
    let b = svc.compare(None, None).expect("compared");
    assert_eq!(b.fund, INDEX_FUND.name);
    assert!(b.dividends_included);
    let c = b.compared.expect("figures");
    assert_eq!(c.from, date(2025, 1, 1));
    assert_eq!(c.priced_on, date(2026, 12, 18));
    // 1,000 at 10 and 3,000 at 15: 300 units at 20.
    assert!((c.fund_value - 6000.0).abs() < 1e-6);
    // 100 units at 25 and 300 at 9.
    assert!((c.your_value - 5200.0).abs() < 1e-6);
    assert!(c.fund_xirr.expect("rate") > c.your_xirr.expect("rate"));
    // The prices are read once a day.
    svc.compare(None, None).expect("again");
    assert_eq!(*web.calls.lock().expect("lock"), 1);
}

#[test]
fn one_person_or_one_holding_is_compared_alone() {
    let (svc, _, asha_fund) = household(Some(history()));
    let asha = svc
        .compare(Some(&[1]), None)
        .expect("Asha")
        .compared
        .expect("figures");
    assert!((asha.fund_value - 2000.0).abs() < 1e-6);
    assert!((asha.your_value - 2500.0).abs() < 1e-6);
    let one = svc
        .compare(None, Some(asha_fund))
        .expect("one")
        .compared
        .expect("figures");
    assert_eq!(one, asha);
    assert!(matches!(
        svc.compare(None, Some(99)),
        Err(ServiceError::NotFound(_))
    ));
}

#[test]
fn without_the_funds_prices_it_says_why_and_shows_no_figures() {
    let (svc, web, _) = household(None);
    let b = svc.compare(None, None).expect("an answer");
    assert!(b.compared.is_none());
    assert_eq!(
        b.message.as_deref(),
        Some("The index fund's prices could not be fetched. Try again later.")
    );
    // A failed fetch is not tried again at once, so pages do not each wait for it.
    svc.compare(None, None).expect("again");
    assert_eq!(*web.calls.lock().expect("lock"), 1);
    let (svc, _, _) = household(Some(
        r#"{"status":"SUCCESS","data":[{"date":"18-12-2026","nav":"20.0000"},{"date":"01-02-2025","nav":"10.0000"}]}"#.into(),
    ));
    let b = svc.compare(None, None).expect("an answer");
    assert!(b.compared.is_none());
    assert_eq!(
        b.message.as_deref(),
        Some("The first payment is from before 1 Feb 2025, when the index fund's prices start.")
    );
}

#[test]
fn nobody_with_nothing_to_compare_gets_a_message() {
    let (svc, _, _) = household(Some(history()));
    let b = svc.compare(Some(&[7]), None).expect("an answer");
    assert!(b.compared.is_none());
    assert_eq!(
        b.message.as_deref(),
        Some("There is nothing to compare yet.")
    );
}
