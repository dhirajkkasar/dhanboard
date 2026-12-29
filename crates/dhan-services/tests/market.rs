//! Prices, NAVs, rates and notices read from canned pages, and the price service.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dhan_domain::{Asset, AssetClass, AssetType, Paise};
use dhan_ports::{Clock, CorpActionFeed, Store, UsdRates, Web, WebRequest, WebResponse};
use dhan_services::market::feeds::{fresh_for, nse_date, page_text};
use dhan_services::market::prices::best_nps_match;
use dhan_services::market::{Feeds, NseNotices, PriceService, SbiRates};
use dhan_store::{Database, SqliteStore};
use jiff::Timestamp;
use jiff::civil::{Date, date};

/// Answers by the start of the address; records every address asked for.
#[derive(Default)]
struct Pages {
    pages: Vec<(&'static str, u16, String)>,
    asked: Mutex<Vec<String>>,
}

impl Pages {
    fn with(mut self, prefix: &'static str, status: u16, body: &str) -> Pages {
        self.pages.push((prefix, status, body.to_owned()));
        self
    }
}

impl Web for Pages {
    fn get(&self, request: &WebRequest<'_>) -> Result<WebResponse, String> {
        self.asked
            .lock()
            .expect("lock")
            .push(request.url.to_owned());
        assert!(
            dhan_adapters_hosts(request.url),
            "an address on a listed site: {}",
            request.url
        );
        self.pages
            .iter()
            .find(|(p, _, _)| request.url.starts_with(p))
            .map(|(_, status, body)| WebResponse {
                status: *status,
                body: body.clone(),
            })
            .ok_or_else(|| "no answer".to_owned())
    }
}

/// The adapter's list of sites, kept in step by hand: services may not use the adapter.
fn dhan_adapters_hosts(url: &str) -> bool {
    [
        "https://api.mfapi.in/",
        "https://query1.finance.yahoo.com/",
        "https://www.nseindia.com",
        "https://www.goodreturns.in/",
        "https://npsnav.in/",
        "https://raw.githubusercontent.com/",
    ]
    .iter()
    .any(|h| url.starts_with(h))
}

fn feeds(pages: Pages) -> (Feeds, Arc<Pages>) {
    let pages = Arc::new(pages);
    let mut f = Feeds::new(pages.clone());
    f.pause = Duration::ZERO;
    (f, pages)
}

fn chart(price: f64) -> String {
    format!(r#"{{"chart":{{"result":[{{"meta":{{"regularMarketPrice":{price}}}}}]}}}}"#)
}

#[test]
fn quotes_are_read_from_each_source() {
    let (f, pages) = feeds(
        Pages::default()
            .with("https://api.mfapi.in/mf/120503/latest", 200, r#"{"status":"SUCCESS","data":[{"date":"19-12-2026","nav":"52.3410"}]}"#)
            .with("https://query1.finance.yahoo.com/v8/finance/chart/TCS.NS", 200, &chart(3500.5))
            .with("https://query1.finance.yahoo.com/v8/finance/chart/AMZN", 200, &chart(200.0))
            .with("https://query1.finance.yahoo.com/v8/finance/chart/USDINR%3DX", 200, &chart(85.0))
            .with(
                "https://www.goodreturns.in/",
                200,
                "<html><script>var x='22K Gold /g ₹1';</script><div>22K Gold</div> <span>/g</span> &#8377;7,150 <b>24K Gold /g ₹7,800</b></html>",
            )
            .with(
                "https://www.nseindia.com/api/sovereign-gold-bonds",
                200,
                r#"{"data":[{"symbol":"SGBAUG28","ltP":"-","prevClose":"7,412.50"}]}"#,
            ),
    );
    assert_eq!(f.mf_nav("120503").expect("nav").price_inr, 52.341);
    assert!(f.mf_nav("999").is_none());
    assert_eq!(f.share("TCS", false).expect("share").price_inr, 3500.5);
    assert_eq!(f.share("AMZN", true).expect("share").price_inr, 17000.0);
    let g22 = f.gold("Gold", Some("Gold22k")).expect("22k");
    assert_eq!((g22.price_inr, g22.source), (7150.0, "GoodReturns_22K"));
    assert_eq!(
        f.gold("Gold", Some("Gold24k")).expect("24k").price_inr,
        7800.0
    );
    assert!(f.gold("Gold", Some("Silver")).is_none());
    assert_eq!(f.gold("sgbaug28 ", None).expect("sgb").price_inr, 7412.5);
    assert_eq!(f.gold("GOLDBEES", None), None, "no page for it");
    let asked = pages.asked.lock().expect("lock");
    assert!(asked.iter().any(|u| u.contains("GOLDBEES.NS")));
}

#[test]
fn page_text_leaves_out_scripts_and_reads_entities() {
    assert_eq!(
        page_text("<p>a&amp;b</p><style>x{}</style><!-- c -->d&#x20b9;"),
        "a&bd₹"
    );
}

#[test]
fn nps_schemes_are_matched_by_name() {
    let schemes = vec![
        (
            "SM008001".to_owned(),
            "HDFC Pension Fund Scheme E - Tier I".to_owned(),
        ),
        (
            "SM001003".to_owned(),
            "SBI Pension Fund Scheme C - Tier I".to_owned(),
        ),
    ];
    assert_eq!(
        best_nps_match("HDFC PENSION FUND SCHEME E - TIER I", &schemes).as_deref(),
        Some("SM008001")
    );
    assert_eq!(best_nps_match("Something else entirely", &schemes), None);
}

#[test]
fn notices_dates_and_rates() {
    assert_eq!(nse_date("09-JAN-2020"), Some(date(2020, 1, 9)));
    assert_eq!(nse_date("31-Feb-2020"), None);
    let (f, pages) = feeds(
        Pages::default()
            .with(
                "https://www.nseindia.com/api/corporates-corporateActions",
                200,
                r#"[{"exDate":"15-JUN-2023","subject":"Bonus 1:1"},{"exDate":"bad","subject":"x"},{"ex_date":"01-Jan-2019","purpose":"Dividend - Rs 2"}]"#,
            )
            .with("https://www.nseindia.com", 200, "<html/>")
            .with(
                "https://raw.githubusercontent.com/",
                200,
                "DATE,PDF FILE,TT BUY,TT SELL\n2026-11-28 09:00,x,85.10,86.0\n2026-11-30 09:00,x,85.20,86.1\n",
            ),
    );
    let notices = NseNotices(f.clone()).notices("TCS", date(2020, 1, 1), date(2026, 12, 20));
    assert_eq!(notices.len(), 1, "one within the days asked for");
    assert_eq!(notices[0].subject, "Bonus 1:1");
    assert!(
        pages.asked.lock().expect("lock")[0] == "https://www.nseindia.com",
        "the home page first"
    );
    let rates = SbiRates(f).usd_rates().expect("rates");
    assert_eq!(rates.get(&date(2026, 11, 30)), Some(&85.2));
}

struct Fixed(Timestamp);

impl Clock for Fixed {
    fn now(&self) -> Timestamp {
        self.0
    }
    fn today(&self) -> Date {
        date(2026, 12, 20)
    }
}

fn asset(name: &str, t: AssetType, identifier: Option<&str>, code: Option<&str>) -> Asset {
    Asset {
        id: 0,
        member_id: None,
        name: name.into(),
        identifier: identifier.map(str::to_owned),
        mfapi_scheme_code: code.map(str::to_owned),
        scheme_category: None,
        asset_type: t,
        asset_class: AssetClass::Equity,
        currency: "INR".into(),
        is_active: true,
        notes: None,
    }
}

#[test]
fn prices_are_looked_up_and_saved_and_go_stale() {
    let now: Timestamp = "2026-12-20T06:00:00Z".parse().expect("time");
    let store = Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        Arc::new(Fixed(now)),
    ));
    let ids: HashMap<&str, i64> = store
        .write(|r| {
            let mut ids = HashMap::new();
            for (key, a) in [
                (
                    "fund",
                    asset(
                        "Made-up Fund",
                        AssetType::Mf,
                        Some("INF000A01011"),
                        Some("120503"),
                    ),
                ),
                (
                    "share",
                    asset("TCS", AssetType::StockIn, Some("INE467B01029"), None),
                ),
                (
                    "nps",
                    asset(
                        "HDFC PENSION FUND SCHEME E - TIER I",
                        AssetType::Nps,
                        Some("old"),
                        None,
                    ),
                ),
                ("ppf", asset("PPF", AssetType::Ppf, None, None)),
                ("broken", asset("NOPE", AssetType::StockIn, None, None)),
            ] {
                ids.insert(key, r.create_asset(&a)?.id);
            }
            Ok::<_, dhan_ports::RepoError>(ids)
        })
        .expect("assets");
    let (f, _) = feeds(
        Pages::default()
            .with(
                "https://api.mfapi.in/mf/120503/latest",
                200,
                r#"{"status":"SUCCESS","data":[{"nav":"52.34"}]}"#,
            )
            .with(
                "https://query1.finance.yahoo.com/v8/finance/chart/TCS.NS",
                200,
                &chart(3500.5),
            )
            .with(
                "https://npsnav.in/api/schemes",
                200,
                r#"{"data":[["SM008001","HDFC Pension Fund Scheme E - Tier I"]]}"#,
            )
            .with("https://npsnav.in/api/SM008001", 200, " 41.25\n"),
    );
    let svc = PriceService::new(Arc::clone(&store), Arc::new(Fixed(now)), f.clone());
    let done = svc.refresh_all().expect("refresh");
    assert_eq!((done.refreshed, done.skipped, done.failed), (3, Some(1), 1));
    let p = svc.price(ids["nps"]).expect("read").expect("price");
    assert_eq!(p.price, Paise(4125));
    let nps = store
        .read(|r| r.asset(ids["nps"]))
        .expect("read")
        .expect("nps");
    assert_eq!(
        nps.identifier.as_deref(),
        Some("SM008001"),
        "the code found is kept"
    );
    assert!(svc.refresh(ids["ppf"]).expect("none").is_none());
    assert!(svc.refresh(ids["broken"]).expect("none").is_none());

    // Six hours on, a share's price is old; a fund's is not.
    let later = PriceService::new(
        Arc::clone(&store),
        Arc::new(Fixed(now + jiff::SignedDuration::from_hours(7))),
        f,
    );
    assert!(
        later
            .price(ids["share"])
            .expect("read")
            .expect("price")
            .is_stale
    );
    assert!(
        !later
            .price(ids["fund"])
            .expect("read")
            .expect("price")
            .is_stale
    );
    assert!(fresh_for(AssetType::Ppf).is_none());
    assert_eq!(
        later.refresh_kind(AssetType::Mf).expect("kind").refreshed,
        1
    );
}

/// mfapi.in as it is on a bad day: a fund's first `misses` calls get no answer.
struct Stalls {
    misses: HashMap<&'static str, usize>,
    asked: Mutex<Vec<String>>,
}

impl Web for Stalls {
    fn get(&self, request: &WebRequest<'_>) -> Result<WebResponse, String> {
        let code = request
            .url
            .trim_start_matches("https://api.mfapi.in/mf/")
            .trim_end_matches("/latest")
            .to_owned();
        let mut asked = self.asked.lock().expect("lock");
        let before = asked.iter().filter(|c| **c == code).count();
        asked.push(code.clone());
        if before < self.misses.get(code.as_str()).copied().unwrap_or(0) {
            return Err("api.mfapi.in did not answer.".into());
        }
        Ok(WebResponse {
            status: 200,
            body: r#"{"status":"SUCCESS","data":[{"nav":"12.50"}]}"#.into(),
        })
    }
}

/// Refreshes funds 101, 102 and 103 of a site that stalls; what it did and what it asked.
fn refresh_stalling(misses: &[(&'static str, usize)]) -> (usize, usize, Vec<String>) {
    let clock = Arc::new(Fixed("2026-12-20T06:00:00Z".parse().expect("time")));
    let store = Arc::new(SqliteStore::new(
        Database::open_in_memory().expect("db"),
        clock.clone(),
    ));
    store
        .write(|r| {
            for code in ["101", "102", "103"] {
                r.create_asset(&asset(code, AssetType::Mf, Some(code), Some(code)))?;
            }
            Ok::<_, dhan_ports::RepoError>(())
        })
        .expect("assets");
    let web = Arc::new(Stalls {
        misses: misses.iter().copied().collect(),
        asked: Mutex::default(),
    });
    let mut f = Feeds::new(web.clone());
    f.pause = Duration::ZERO;
    let done = PriceService::new(store, clock, f)
        .refresh_all()
        .expect("refresh");
    let asked = web.asked.lock().expect("lock").clone();
    (done.refreshed, done.failed, asked)
}

#[test]
fn a_fund_whose_lookup_stalled_is_asked_once_more() {
    let (refreshed, failed, asked) = refresh_stalling(&[("101", 1), ("103", 9)]);
    assert_eq!((refreshed, failed), (2, 1));
    assert_eq!(asked, ["101", "102", "103", "101", "103"]);
}

#[test]
fn a_fund_site_that_is_down_is_not_asked_all_over_again() {
    let (refreshed, failed, asked) = refresh_stalling(&[("101", 9), ("102", 9), ("103", 9)]);
    assert_eq!((refreshed, failed), (0, 3));
    assert_eq!(asked, ["101", "102", "103", "101"]);
}

#[test]
fn a_us_share_history_is_read_in_its_exchange_days() {
    let body = r#"{"chart":{"result":[{"meta":{"exchangeTimezoneName":"America/New_York","longName":"Made-up Fund","instrumentType":"ETF"},
        "timestamp":[1735828200,1735914600,1736001000],
        "indicators":{"quote":[{"close":[100.5,null,102.25]}]},
        "events":{"dividends":{"1735914600":{"amount":0.5,"date":1735914600}},"splits":{"1736001000":{"date":1736001000,"numerator":2,"denominator":1}}}}]}}"#;
    let (f, _) = feeds(Pages::default().with(
        "https://query1.finance.yahoo.com/v8/finance/chart/VOO",
        200,
        body,
    ));
    let h = f
        .history(
            "VOO",
            date(2025, 1, 2),
            "2026-12-20T06:00:00Z".parse().expect("now"),
        )
        .expect("history");
    assert_eq!(
        h.closes,
        vec![(date(2025, 1, 2), 100.5), (date(2025, 1, 4), 102.25)]
    );
    assert_eq!(h.dividends, vec![(date(2025, 1, 3), 0.5)]);
    assert_eq!(h.splits, vec![date(2025, 1, 4)]);
    assert!(h.is_fund);
    assert_eq!(h.address, "100 Vanguard Boulevard, Malvern, PA");
    let (none, _) = feeds(Pages::default());
    assert_eq!(
        none.history("VOO", date(2025, 1, 2), Timestamp::UNIX_EPOCH)
            .expect_err("none"),
        "Could not fetch its price history"
    );
}

#[test]
fn answers_read_as_python_reads_them() {
    let (f, _) = feeds(
        Pages::default()
            .with(
                "https://www.nseindia.com/api/sovereign-gold-bonds",
                503,
                r#"{"data":[{"symbol":"SGBA","ltP":"N/A","prevClose":"6,100.50"},{"symbol":"SGBB","ltP":0,"prevClose":"6,100.50"}]}"#,
            )
            .with(
                "https://www.nseindia.com/api/corporates-corporateActions",
                200,
                r#"[{"exDate":"","ex_date":"09-JAN-2020","subject":null,"purpose":"Bonus 1:1"}]"#,
            )
            .with("https://www.nseindia.com", 200, "")
            .with("https://query1.finance.yahoo.com/v8/finance/chart/NOPE", 404, r#"{"chart":{"result":null,"error":{"code":"Not Found"}}}"#)
            .with(
                "https://www.goodreturns.in/",
                200,
                "<script>var x=\"</style>\"; 22K Gold /g ₹1</script><template>22K Gold /g ₹2</template><td>1g<22K&ensp;Gold&thinsp;/g&nbsp;&#X20B9;6,500</td>",
            ),
    );
    assert_eq!(
        f.gold("SGBA", None),
        None,
        "a last price that is not a number gives none"
    );
    assert_eq!(
        f.gold("SGBB", None).expect("previous close").price_inr,
        6100.5
    );
    let n = NseNotices(f.clone()).notices("TCS", date(2019, 1, 1), date(2021, 1, 1));
    assert_eq!(
        (n[0].ex_date, n[0].subject.as_str()),
        (date(2020, 1, 9), "Bonus 1:1")
    );
    assert_eq!(
        f.history("NOPE", date(2025, 1, 2), Timestamp::UNIX_EPOCH)
            .expect_err("none"),
        "No price history found"
    );
    assert_eq!(
        f.gold("Gold", Some("Gold22k")).expect("22k").price_inr,
        6500.0
    );
}

#[test]
fn a_funds_whole_price_history_is_read_newest_first_or_not_at_all() {
    let (f, _) = feeds(
        Pages::default()
            .with(
                "https://api.mfapi.in/mf/120716",
                200,
                r#"{"meta":{"scheme_name":"Made-up Index Fund"},"status":"SUCCESS","data":[
                    {"date":"03-01-2025","nav":"12.5000"},{"date":"02-01-2025","nav":"bad"},
                    {"date":"31-02-2025","nav":"11.0000"},{"date":"01-01-2025","nav":"12.0000"}]}"#,
            )
            .with(
                "https://api.mfapi.in/mf/1",
                200,
                r#"{"status":"FAIL","data":[]}"#,
            )
            .with("https://api.mfapi.in/mf/2", 503, "busy"),
    );
    // A row it cannot read is left out; the rest are kept, oldest first.
    assert_eq!(
        f.mf_history("120716"),
        Some(vec![(date(2025, 1, 1), 12.0), (date(2025, 1, 3), 12.5)])
    );
    assert_eq!(f.mf_history("1"), None);
    assert_eq!(f.mf_history("2"), None);
}
