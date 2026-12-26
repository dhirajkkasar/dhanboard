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
