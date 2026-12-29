//! What the same money would have made in a Nifty 50 index fund: every payment into the
//! holdings buys the fund's units on the same day, and every payment out sells them.

use std::sync::{Arc, Mutex};

use dhan_engine::{MirrorError, compute_xirr, mirror};
use dhan_ports::{Clock, Store};
use jiff::civil::Date;
use serde::Serialize;

use super::ReturnsService;
use crate::error::ServiceResult;
use crate::market::Feeds;

/// The fund the holdings are compared with.
#[derive(Clone, Copy, Debug)]
pub struct IndexFund {
    pub name: &'static str,
    /// Its AMFI scheme code, as mfapi.in knows it.
    pub scheme_code: &'static str,
}

/// A Nifty 50 index fund's direct plan, growth option: its price has the dividends of the
/// index's shares reinvested, and its running costs taken off.
pub const INDEX_FUND: IndexFund = IndexFund {
    name: "UTI Nifty 50 Index Fund, Direct Plan, Growth",
    scheme_code: "120716",
};

/// The holdings beside the fund.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Comparison {
    /// The first payment.
    pub from: Date,
    /// The day of the fund's price that `fund_value` is at.
    pub priced_on: Date,
    /// What the holdings are worth today, in rupees.
    pub your_value: f64,
    /// Their XIRR, as a fraction.
    pub your_xirr: Option<f64>,
    /// What the fund would be worth today, in rupees; below zero when more was taken out than
    /// the fund would have held.
    pub fund_value: f64,
    /// The fund's XIRR on the same payments, as a fraction.
    pub fund_xirr: Option<f64>,
}

/// The answer: the figures, or why there are none.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Benchmark {
    pub fund: String,
    pub scheme_code: String,
    /// Whether the fund's price includes the dividends of its shares.
    pub dividends_included: bool,
    pub compared: Option<Comparison>,
    /// Why nothing was compared.
    pub message: Option<String>,
}

/// The fund's prices and the day they were read, kept by the app so that they are read from
/// the web once a day.
#[derive(Debug, Default)]
pub struct FundPrices(Mutex<Option<Fetched>>);

/// The last fetch: its prices, or none when it failed.
#[derive(Debug)]
struct Fetched {
    on: Date,
    at: jiff::Timestamp,
    navs: Option<Navs>,
}

/// How long a failed fetch is answered from memory before it is tried again, so that pages
/// opened meanwhile do not each wait for the web.
const RETRY_AFTER: jiff::SignedDuration = jiff::SignedDuration::from_mins(15);

/// A fund's prices, oldest first.
type Navs = Arc<Vec<(Date, f64)>>;

pub struct BenchmarkService<S> {
    returns: ReturnsService<S>,
    feeds: Feeds,
    clock: Arc<dyn Clock>,
    prices: Arc<FundPrices>,
}

impl<S> std::fmt::Debug for BenchmarkService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BenchmarkService").finish_non_exhaustive()
    }
}

impl<S: Store> BenchmarkService<S> {
    pub fn new(
        returns: ReturnsService<S>,
        feeds: Feeds,
        clock: Arc<dyn Clock>,
        prices: Arc<FundPrices>,
    ) -> Self {
        BenchmarkService {
            returns,
            feeds,
            clock,
            prices,
        }
    }

    /// The fund's prices, from the web once a day; `None` when they cannot be fetched, and
    /// for a while after.
    fn prices(&self, today: Date) -> Option<Navs> {
        let now = self.clock.now();
        if let Ok(kept) = self.prices.0.lock()
            && let Some(last) = kept.as_ref()
            && last.on == today
            && (last.navs.is_some() || now.duration_since(last.at) < RETRY_AFTER)
        {
            return last.navs.clone();
        }
        let navs = self.feeds.mf_history(INDEX_FUND.scheme_code).map(Arc::new);
        if let Ok(mut kept) = self.prices.0.lock() {
            *kept = Some(Fetched {
                on: today,
                at: now,
                navs: navs.clone(),
            });
        }
        navs
    }

    /// These members' holdings (everyone's with `None`), or one holding, beside the fund.
    ///
    /// # Errors
    /// `NotFound` for an unknown holding; `Unworkable` when its figures have no answer.
    pub fn compare(
        &self,
        member_ids: Option<&[i64]>,
        asset_id: Option<i64>,
    ) -> ServiceResult<Benchmark> {
        let today = self.clock.today();
        let (flows, value) = self.returns.money_moved(member_ids, asset_id)?;
        let answer = |compared: Option<Comparison>, message: Option<String>| Benchmark {
            fund: INDEX_FUND.name.into(),
            scheme_code: INDEX_FUND.scheme_code.into(),
            dividends_included: true,
            compared,
            message,
        };
        if flows.is_empty() {
            return Ok(answer(None, Some(NOTHING.into())));
        }
        let Some(prices) = self.prices(today) else {
            return Ok(answer(None, Some(NO_PRICES.into())));
        };
        let fund = match mirror(&flows, &prices, today) {
            Ok(m) => m,
            Err(MirrorError::NoPayments) => return Ok(answer(None, Some(NOTHING.into()))),
            Err(MirrorError::NoPrices) => return Ok(answer(None, Some(NO_PRICES.into()))),
            Err(MirrorError::BeforePrices { first }) => {
                return Ok(answer(
                    None,
                    Some(format!(
                        "The first payment is from before {}, when the index fund's prices start.",
                        first.strftime("%-d %b %Y")
                    )),
                ));
            }
        };
        // As the overview's XIRR: today's value is a payment only when there is one.
        let mut yours = flows.clone();
        if value > 0.0 {
            yours.push((today, value));
        }
        let from = flows.iter().map(|f| f.0).min().unwrap_or(today);
        Ok(answer(
            Some(Comparison {
                from,
                priced_on: fund.priced_on,
                your_value: value,
                your_xirr: compute_xirr(&yours),
                fund_value: fund.value,
                fund_xirr: fund.xirr,
            }),
            None,
        ))
    }
}

const NOTHING: &str = "There is nothing to compare yet.";
const NO_PRICES: &str = "The index fund's prices could not be fetched. Try again later.";
