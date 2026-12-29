//! Where prices, NAVs, rates and corporate action notices come from, read through the
//! [`Web`] port. Ported from `app/services/price_feed.py`, `foreign_market_data.py` and
//! `corp_actions_service.py`'s fetcher. A failed lookup gives no price, as in Python.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use dhan_domain::{AssetType, Paise};
use dhan_itr::foreign::{MarketHistory, parse_sbi_rates};
use dhan_ports::{CorpActionFeed, CorpNotice, UsdRates, Web, WebRequest};
pub use dhan_pytext::page_text;
use dhan_pytext::{py_float, py_regex, upper};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde_json::Value;

/// A price looked up.
#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    pub price_inr: f64,
    pub source: &'static str,
}

const BROWSER: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

/// Gold ETFs listed on NSE, whose unit is not a gram: priced as shares.
const GOLD_ETFS: &[&str] = &[
    "GOLDBEES",
    "GOLDSHARE",
    "IPGETF",
    "PGULD",
    "GOLDCASE",
    "BSLGOLDETF",
    "LICMFGOLD",
    "KOTAKGOLD",
    "HDFCGOLD",
    "AXISGOLD",
    "NIPPONIGOLD",
    "SBIGOLD",
    "GOLD1D",
    "MAFANG",
];

/// A path segment or query value written so that it cannot change the address.
fn encoded(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(text.len());
    // A segment of only dots would climb the path.
    let dots_safe = !text.bytes().all(|b| b == b'.');
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_~".contains(&b) || (b == b'.' && dots_safe) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// The outside sources, read through one [`Web`].
#[derive(Clone)]
pub struct Feeds {
    web: Arc<dyn Web>,
    /// Waits Python makes between calls (a second before the gold page, between fund
    /// NAVs); none in tests.
    pub pause: Duration,
}

impl std::fmt::Debug for Feeds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Feeds").finish_non_exhaustive()
    }
}

impl Feeds {
    pub fn new(web: Arc<dyn Web>) -> Feeds {
        Feeds {
            web,
            pause: Duration::from_secs(1),
        }
    }

    fn get(&self, url: &str, headers: &[(&str, &str)], secs: u64) -> Option<(u16, String)> {
        let r = self
            .web
            .get(&WebRequest {
                url,
                headers,
                timeout: Duration::from_secs(secs),
            })
            .ok()?;
        Some((r.status, r.body))
    }

    fn json(&self, url: &str, headers: &[(&str, &str)], secs: u64) -> Option<Value> {
        let (status, body) = self.get(url, headers, secs)?;
        (status == 200)
            .then(|| serde_json::from_str(&body).ok())
            .flatten()
    }

    /// An answer read as JSON whatever its status, as Python reads some.
    fn json_any_status(&self, url: &str, headers: &[(&str, &str)], secs: u64) -> Option<Value> {
        let (_, body) = self.get(url, headers, secs)?;
        serde_json::from_str(&body).ok()
    }

    /// A fund's latest NAV from mfapi.in, which answers within a second or not at all.
    pub fn mf_nav(&self, scheme_code: &str) -> Option<Quote> {
        let data = self.json(
            &format!("https://api.mfapi.in/mf/{}/latest", encoded(scheme_code)),
            &[],
            20,
        )?;
        if data.get("status").and_then(Value::as_str) != Some("SUCCESS") {
            return None;
        }
        let nav = data.get("data")?.as_array()?.first()?.get("nav")?;
        Some(Quote {
            price_inr: number(nav)?,
            source: "mfapi",
        })
    }

    /// A fund's whole NAV history from mfapi.in, oldest first; `None` when it cannot be read.
    /// A row with no readable date or NAV is left out.
    pub fn mf_history(&self, scheme_code: &str) -> Option<Vec<(Date, f64)>> {
        let data = self.json(
            &format!("https://api.mfapi.in/mf/{}", encoded(scheme_code)),
            &[],
            30,
        )?;
        if data.get("status").and_then(Value::as_str) != Some("SUCCESS") {
            return None;
        }
        let mut navs: Vec<(Date, f64)> = data
            .get("data")?
            .as_array()?
            .iter()
            .filter_map(|row| {
                let day = mfapi_date(row.get("date")?.as_str()?)?;
                let nav = number(row.get("nav")?).filter(|n| n.is_finite() && *n > 0.0)?;
                Some((day, nav))
            })
            .collect();
        navs.sort_by_key(|n| n.0);
        Some(navs)
    }

    /// Yahoo Finance's latest price of a symbol, in its own currency.
    fn yahoo_price(&self, symbol: &str) -> Option<f64> {
        let url = format!(
            "https://query1.finance.yahoo.com/v8/finance/chart/{}?range=5d&interval=1d",
            encoded(symbol)
        );
        let data = self.json(&url, &[("User-Agent", BROWSER)], 30)?;
        let result = data.pointer("/chart/result/0")?;
        let price = result
            .pointer("/meta/regularMarketPrice")
            .and_then(Value::as_f64)
            .filter(|p| *p > 0.0);
        price.or_else(|| {
            result
                .pointer("/indicators/quote/0/close")?
                .as_array()?
                .iter()
                .rev()
                .find_map(Value::as_f64)
        })
    }

    /// A listed share's price: an Indian one by its NSE symbol, a US one by its ticker in
    /// dollars turned into rupees at Yahoo's USDINR rate.
    pub fn share(&self, symbol: &str, us: bool) -> Option<Quote> {
        if us {
            let price = self.yahoo_price(symbol)?;
            let rate = self.yahoo_price("USDINR=X")?;
            Some(Quote {
                price_inr: price * rate,
                source: "yfinance",
            })
        } else {
            Some(Quote {
                price_inr: self.yahoo_price(&format!("{symbol}.NS"))?,
                source: "yfinance",
            })
        }
    }

    /// A gold holding: an ETF as a share, an SGB from NSE, physical gold per gram of 22 or
    /// 24 carat from `GoodReturns` (Pune).
    pub fn gold(&self, name: &str, identifier: Option<&str>) -> Option<Quote> {
        let ticker = upper(dhan_pytext::strip(name));
        if GOLD_ETFS.contains(&ticker.as_str()) {
            return self.share(name, false);
        }
        if ticker.contains("SGB") {
            return self.sgb(&ticker);
        }
        std::thread::sleep(self.pause);
        let (pattern, source) = match identifier {
            Some("Gold22k") => (r"22K\s+Gold\s*/g\s*₹([\d,]+)", "GoodReturns_22K"),
            Some("Gold24k") => (r"24K\s+Gold\s*/g\s*₹([\d,]+)", "GoodReturns_24K"),
            // Python fails on any other here, and gives no price.
            _ => return None,
        };
        let (_, page) = self.get(
            "https://www.goodreturns.in/gold-rates/pune.html",
            &[
                ("User-Agent", BROWSER),
                ("Accept-Language", "en-US,en;q=0.9"),
                ("Referer", "https://www.google.com/"),
            ],
            30,
        )?;
        let text = page_text(&page);
        let m = py_regex(pattern).captures(&text)?;
        let price: i64 = m[1].replace(',', "").parse().ok()?;
        #[allow(clippy::cast_precision_loss)]
        Some(Quote {
            price_inr: price as f64,
            source,
        })
    }

    fn sgb(&self, symbol: &str) -> Option<Quote> {
        let data = self.json_any_status(
            "https://www.nseindia.com/api/sovereign-gold-bonds",
            &[
                ("User-Agent", BROWSER),
                ("Accept-Language", "en-US,en;q=0.9"),
                ("Referer", "https://www.nseindia.com/"),
                ("Accept", "application/json"),
            ],
            10,
        )?;
        let row = data
            .get("data")?
            .as_array()?
            .iter()
            .find(|r| r.get("symbol").and_then(Value::as_str) == Some(symbol))?;
        // A bond that has not traded today has no last price. As in Python, a figure that
        // is not a number gives no price at all.
        for field in ["ltP", "prevClose"] {
            let text = match row.get(field) {
                None | Some(Value::Null | Value::Bool(false)) => String::new(),
                Some(Value::String(s)) => s.replace(',', ""),
                Some(Value::Number(n)) if n.as_f64() == Some(0.0) => String::new(),
                Some(Value::Number(n)) => n.to_string(),
                Some(_) => return None,
            };
            let text = text.trim();
            if text.is_empty() || text == "-" {
                continue;
            }
            let price = py_float(text)?;
            if price > 0.0 {
                return Some(Quote {
                    price_inr: price,
                    source: "NSE_SGB",
                });
            }
        }
        None
    }

    /// NPS schemes as npsnav.in lists them: (code, name).
    pub fn nps_schemes(&self) -> Option<Vec<(String, String)>> {
        let data = self.json("https://npsnav.in/api/schemes", &[], 10)?;
        let list = match &data {
            Value::Array(a) => a,
            Value::Object(o) => o.get("data")?.as_array()?,
            _ => return None,
        };
        // Codes are kept as identifiers, so only PFRDA's shape is taken; long names are left
        // out, since matching costs grow with their length.
        Some(
            list.iter()
                .take(5000)
                .filter_map(|e| {
                    let code = e.get(0)?.as_str()?;
                    let name = e.get(1)?.as_str()?;
                    (is_nps_code(code) && name.chars().count() <= 200)
                        .then(|| (code.to_owned(), name.to_owned()))
                })
                .collect(),
        )
    }

    /// An NPS scheme's NAV by its PFRDA code.
    pub fn nps_nav(&self, code: &str) -> Option<Quote> {
        let (status, body) =
            self.get(&format!("https://npsnav.in/api/{}", encoded(code)), &[], 10)?;
        if status != 200 {
            return None;
        }
        Some(Quote {
            price_inr: py_float(body.trim())?,
            source: "npsnav.in",
        })
    }

    /// A US share's daily closes, dividends and splits from ten days before `start`, for
    /// Schedule FA. Yahoo's chart gives no address; a known fund house's is used.
    ///
    /// # Errors
    /// Python's messages: no history could be fetched, or none was found.
    pub fn history(
        &self,
        symbol: &str,
        start: Date,
        now: Timestamp,
    ) -> Result<MarketHistory, String> {
        let from = start
            .checked_sub(jiff::Span::new().days(10))
            .unwrap_or(start);
        let from_secs = i64::from((from - jiff::civil::date(1970, 1, 1)).get_days()) * 86_400;
        let url = format!(
            "https://query1.finance.yahoo.com/v8/finance/chart/{}?period1={}&period2={}&interval=1d&events=div%2Csplit",
            encoded(symbol),
            from_secs,
            now.as_second()
        );
        // Yahoo answers an unknown symbol with a 404 and an empty result.
        let data = self
            .json_any_status(&url, &[("User-Agent", BROWSER)], 30)
            .ok_or("Could not fetch its price history")?;
        let result = data
            .pointer("/chart/result/0")
            .ok_or("No price history found")?;
        let tz = result
            .pointer("/meta/exchangeTimezoneName")
            .and_then(Value::as_str)
            .and_then(|n| TimeZone::get(n).ok())
            .unwrap_or(TimeZone::UTC);
        let day = |secs: i64| {
            Timestamp::from_second(secs)
                .ok()
                .map(|t| t.to_zoned_datetime(tz.clone()).date())
        };
        let stamps = result
            .get("timestamp")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let closes = result
            .pointer("/indicators/quote/0/close")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let closes: Vec<(Date, f64)> = stamps
            .iter()
            .zip(&closes)
            .filter_map(|(t, c)| Some((day(t.as_i64()?)?, c.as_f64().filter(|v| *v > 0.0)?)))
            .collect();
        if closes.is_empty() {
            return Err("No price history found".into());
        }
        let events = |kind: &str, field: &str| -> Vec<(Date, f64)> {
            let mut out: Vec<(Date, f64)> = result
                .pointer(&format!("/events/{kind}"))
                .and_then(Value::as_object)
                .map_or_else(Vec::new, |o| {
                    o.values()
                        .filter_map(|e| {
                            Some((
                                day(e.get("date")?.as_i64()?)?,
                                e.get(field)?.as_f64().filter(|v| *v > 0.0)?,
                            ))
                        })
                        .collect()
                });
            out.sort_by_key(|e| e.0);
            out
        };
        let meta = result.get("meta");
        let text = |k: &str| {
            meta.and_then(|m| m.get(k))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        let (address, zip_code) = fund_address(&upper(symbol)).unwrap_or(("", ""));
        Ok(MarketHistory {
            closes,
            dividends: events("dividends", "amount"),
            splits: events("splits", "numerator")
                .into_iter()
                .map(|e| e.0)
                .collect(),
            name: text("longName"),
            address: address.to_owned(),
            zip_code: zip_code.to_owned(),
            is_fund: text("instrumentType") == "ETF",
        })
    }
}

/// The fund house's address for the funds Yahoo gives none for.
fn fund_address(symbol: &str) -> Option<(&'static str, &'static str)> {
    const VANGUARD: (&str, &str) = ("100 Vanguard Boulevard, Malvern, PA", "19355");
    const ISHARES: (&str, &str) = ("400 Howard Street, San Francisco, CA", "94105");
    const INVESCO: (&str, &str) = ("3500 Lacey Road, Downers Grove, IL", "60515");
    const STATE_STREET: (&str, &str) = ("One Congress Street, Boston, MA", "02114");
    Some(match symbol {
        "VOO" | "VTI" | "VT" | "VXUS" | "VUG" | "VTV" | "VGT" | "VYM" | "VIG" | "VEA" | "VWO"
        | "BND" => VANGUARD,
        "IVV" | "IJH" | "IJR" | "IWM" | "IEFA" | "AGG" | "SOXX" => ISHARES,
        "QQQ" | "QQQM" => INVESCO,
        "SPY" | "SPYM" | "XLK" => STATE_STREET,
        _ => return None,
    })
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => py_float(s),
        _ => None,
    }
}

/// A PFRDA scheme code: `SM` and six digits.
pub fn is_nps_code(code: &str) -> bool {
    code.len() == 8 && code.starts_with("SM") && code[2..].bytes().all(|b| b.is_ascii_digit())
}

/// SBI's USD rates, from a public archive of its daily sheets.
#[derive(Clone, Debug)]
pub struct SbiRates(pub Feeds);

impl UsdRates for SbiRates {
    fn usd_rates(&self) -> Result<BTreeMap<Date, f64>, String> {
        let (status, body) = self
            .0
            .get(
                "https://raw.githubusercontent.com/sahilgupta/sbi-fx-ratekeeper/main/csv_files/SBI_REFERENCE_RATES_USD.csv",
                &[],
                30,
            )
            .ok_or("Could not fetch the SBI exchange rates")?;
        if status != 200 {
            return Err("Could not fetch the SBI exchange rates".into());
        }
        Ok(parse_sbi_rates(&body)
            .map_err(|e| e.to_string())?
            .into_iter()
            .collect())
    }
}

/// NSE's corporate action notices. NSE answers only with the cookies its home page sets,
/// so the home page is read first, as Python does.
#[derive(Clone, Debug)]
pub struct NseNotices(pub Feeds);

/// mfapi.in's `31-12-2024`, within the years the app takes.
fn mfapi_date(text: &str) -> Option<Date> {
    let mut parts = text.trim().split('-');
    let (d, m, y) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let day = Date::new(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?).ok()?;
    dhan_domain::check_date(day).ok()
}

/// NSE's `09-JAN-2020`.
pub fn nse_date(text: &str) -> Option<Date> {
    let mut parts = text.trim().split('-');
    let (d, m, y) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let month = [
        "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
    ]
    .iter()
    .position(|n| n.eq_ignore_ascii_case(m))?;
    let day: i8 = d.parse().ok()?;
    let year: i16 = y.parse().ok()?;
    Date::new(year, i8::try_from(month + 1).ok()?, day).ok()
}

impl CorpActionFeed for NseNotices {
    fn notices(&self, symbol: &str, from: Date, to: Date) -> Vec<CorpNotice> {
        let headers = [
            ("User-Agent", BROWSER),
            ("Accept", "application/json, text/plain, */*"),
            ("Accept-Language", "en-US,en;q=0.9"),
            ("Referer", "https://www.nseindia.com/"),
        ];
        let _ = self.0.get("https://www.nseindia.com", &headers, 10);
        let url = format!(
            "https://www.nseindia.com/api/corporates-corporateActions?index=equities&symbol={}&from_date={}&to_date={}",
            encoded(symbol),
            from.strftime("%d-%m-%Y"),
            to.strftime("%d-%m-%Y")
        );
        let Some(Value::Array(rows)) = self.0.json(&url, &headers, 15) else {
            return Vec::new();
        };
        rows.iter()
            .filter_map(|a| {
                let ex = truthy(a, "exDate")
                    .or_else(|| truthy(a, "ex_date"))?
                    .as_str()?;
                let ex_date = nse_date(ex).filter(|d| from <= *d && *d <= to)?;
                let subject = truthy(a, "subject")
                    .or_else(|| truthy(a, "purpose"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .chars()
                    .take(500)
                    .collect();
                Some(CorpNotice { ex_date, subject })
            })
            .take(1000)
            .collect()
    }
}

/// A field, if Python's `or` would take it: not missing, null, false, zero or empty.
fn truthy<'a>(row: &'a Value, key: &str) -> Option<&'a Value> {
    row.get(key).filter(|v| match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    })
}

/// How long a holding's price stays fresh: a day for funds and NPS, six hours for shares
/// and gold. `None` for kinds that have no price feed.
pub fn fresh_for(t: AssetType) -> Option<jiff::SignedDuration> {
    match t {
        AssetType::Mf | AssetType::Nps => Some(jiff::SignedDuration::from_hours(24)),
        AssetType::StockIn
        | AssetType::StockUs
        | AssetType::Rsu
        | AssetType::Gold
        | AssetType::Sgb => Some(jiff::SignedDuration::from_hours(6)),
        _ => None,
    }
}

/// Rupees as paise, as Python's `round(price * 100)`; `None` for a figure past the limit or not
/// above zero.
pub fn price_paise(q: &Quote) -> Option<Paise> {
    // A price of zero or below is a feed's mistake, not a price: it counts as no answer, so
    // the holding keeps its value (owner's decision, migration log item 13; Python saved it).
    Paise::from_rupees_f64(q.price_inr).ok().filter(|p| p.0 > 0)
}

/// Prices and dividends of US shares from Yahoo, and SBI's USD rates, for Schedule FA.
pub struct ForeignFeeds {
    pub feeds: Feeds,
    pub clock: Arc<dyn dhan_ports::Clock>,
}

impl std::fmt::Debug for ForeignFeeds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ForeignFeeds").finish_non_exhaustive()
    }
}

impl crate::itr::ForeignMarket for ForeignFeeds {
    fn history(&self, symbol: &str, start: Date) -> Result<MarketHistory, String> {
        self.feeds.history(symbol, start, self.clock.now())
    }

    fn usd_rates(&self) -> Result<BTreeMap<Date, f64>, String> {
        SbiRates(self.feeds.clone()).usd_rates()
    }
}
