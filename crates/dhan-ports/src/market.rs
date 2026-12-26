//! Prices and rates fetched from outside, behind traits so that tests and the trial copy can
//! give fixed ones.

use std::collections::BTreeMap;

use jiff::civil::Date;

/// SBI's published USD to INR TT buying rates by day.
pub trait UsdRates: Send + Sync {
    /// # Errors
    /// Why the rates could not be read, safe to show.
    fn usd_rates(&self) -> Result<BTreeMap<Date, f64>, String>;
}

/// A corporate action notice of a listed share: its ex-date and what it announces, as NSE
/// words it ("Bonus 1:1", "Interim Dividend - Rs 3 Per Share").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorpNotice {
    pub ex_date: Date,
    pub subject: String,
}

/// Corporate action notices of a share by its NSE symbol.
pub trait CorpActionFeed: Send + Sync {
    /// Notices with an ex-date from `from` to `to`; none when they cannot be read (Python
    /// logs that and goes on).
    fn notices(&self, symbol: &str, from: Date, to: Date) -> Vec<CorpNotice>;
}

/// No notices: for tests, and where no network is wanted.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoCorpActions;

impl CorpActionFeed for NoCorpActions {
    fn notices(&self, _symbol: &str, _from: Date, _to: Date) -> Vec<CorpNotice> {
        Vec::new()
    }
}

/// One page asked for from a site the app reads prices or rates from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebRequest<'a> {
    pub url: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub timeout: std::time::Duration,
}

/// What a site answered.
#[derive(Clone, PartialEq, Eq)]
pub struct WebResponse {
    pub status: u16,
    pub body: String,
}

impl std::fmt::Debug for WebResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebResponse")
            .field("status", &self.status)
            .field("bytes", &self.body.len())
            .finish()
    }
}

/// Reads pages from the sites the app knows (prices, NAVs, rates, corporate actions); no
/// other site is reached. Cookies a site sets are kept for its later pages.
pub trait Web: Send + Sync {
    /// # Errors
    /// Why there is no answer (the site is unknown or did not answer), safe to show.
    fn get(&self, request: &WebRequest<'_>) -> Result<WebResponse, String>;
}
