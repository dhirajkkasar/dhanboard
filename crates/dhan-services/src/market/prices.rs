//! Prices of holdings: looked up outside the store's lock, then saved. Ported from
//! `app/services/price_service.py`.

use std::sync::Arc;

use dhan_domain::{Asset, AssetType};
use dhan_ports::{AssetFilter, Clock, Price, Store, Stored};
use dhan_pytext::{sequence_ratio, upper};
use serde::Serialize;

use super::feeds::{Feeds, Quote, fresh_for, price_paise};
use crate::error::{ServiceError, ServiceResult};

/// What a refresh of many prices did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Refreshed {
    pub refreshed: usize,
    /// Holdings of a kind that has no price feed; `None` where Python leaves it out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<usize>,
    pub failed: usize,
}

/// How many pauses to wait before asking for funds again, in case mfapi.in is throttling.
const PAUSES_BEFORE_RETRY: u32 = 15;

/// The most holdings looked up at once.
const WORKERS: usize = 10;

pub struct PriceService<S> {
    store: Arc<S>,
    clock: Arc<dyn Clock>,
    feeds: Feeds,
}

impl<S> std::fmt::Debug for PriceService<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PriceService").finish_non_exhaustive()
    }
}

/// The best matching scheme on npsnav.in by name, if it is close enough.
pub fn best_nps_match(name: &str, schemes: &[(String, String)]) -> Option<String> {
    let name = upper(name);
    let (mut best, mut score) = (None, 0.0);
    for (code, scheme) in schemes {
        let s = sequence_ratio(&name, &upper(scheme));
        if s > score {
            score = s;
            best = Some(code.clone());
        }
    }
    (score >= 0.6).then_some(best).flatten()
}

fn stored_code(a: &Asset) -> Option<String> {
    a.identifier.clone().filter(|i| i.starts_with("SM"))
}

fn has_feed(t: AssetType) -> bool {
    fresh_for(t).is_some()
}

impl<S: Store> PriceService<S> {
    pub fn new(store: Arc<S>, clock: Arc<dyn Clock>, feeds: Feeds) -> PriceService<S> {
        PriceService {
            store,
            clock,
            feeds,
        }
    }

    /// One holding's price, looked up. An NPS holding needs its scheme code.
    fn look_up(&self, a: &Asset, nps_code: Option<&str>) -> Option<Quote> {
        match a.asset_type {
            AssetType::Mf => {
                if !a.is_active {
                    return None;
                }
                let code = a.mfapi_scheme_code.as_deref().filter(|c| !c.is_empty())?;
                self.feeds.mf_nav(code)
            }
            AssetType::StockIn => self.feeds.share(&a.name, false),
            // Python's f-string prints a missing ticker as None.
            AssetType::StockUs | AssetType::Rsu => self
                .feeds
                .share(a.identifier.as_deref().unwrap_or("None"), true),
            AssetType::Gold | AssetType::Sgb => self.feeds.gold(&a.name, a.identifier.as_deref()),
            AssetType::Nps => self.feeds.nps_nav(nps_code?),
            _ => None,
        }
    }

    /// The NPS scheme codes of holdings: a stored SM code, else the closest name on
    /// npsnav.in, whose list is read once.
    fn nps_codes(&self, assets: &[&Stored<Asset>]) -> Vec<(i64, String)> {
        let mut found = Vec::new();
        // Read once; a failed read is tried again for the next holding, as Python does.
        let mut schemes: Option<Vec<(String, String)>> = None;
        for a in assets.iter().filter(|a| a.asset_type == AssetType::Nps) {
            if let Some(code) = stored_code(a) {
                found.push((a.id, code));
                continue;
            }
            if schemes.is_none() {
                schemes = self.feeds.nps_schemes();
            }
            if let Some(code) = schemes.as_deref().and_then(|l| best_nps_match(&a.name, l)) {
                found.push((a.id, code));
            }
        }
        found
    }

    /// A holding's saved price, and whether it is old by now.
    ///
    /// # Errors
    /// When the store cannot be read.
    pub fn price(&self, asset_id: i64) -> ServiceResult<Option<Price>> {
        let (asset, price) = self
            .store
            .read(|r| -> ServiceResult<_> { Ok((r.asset(asset_id)?, r.price(asset_id)?)) })?;
        let now = self.clock.now();
        Ok(price.map(|mut p| {
            if let Some(a) = asset {
                p.is_stale = fresh_for(a.asset_type)
                    .is_some_and(|fresh| now.duration_since(p.fetched_at) > fresh);
            }
            p
        }))
    }

    fn save(
        &self,
        asset_id: i64,
        quote: Option<&Quote>,
        code: Option<&str>,
    ) -> ServiceResult<Option<Price>> {
        let now = self.clock.now();
        self.store.write(|r| {
            // Deleted while its price was looked up.
            if r.asset(asset_id)?.is_none() {
                return Ok(None);
            }
            let Some((q, paise)) = quote.and_then(|q| price_paise(q).map(|p| (q, p))) else {
                // Mark the old price as stale, if there is one.
                if let Some(mut old) = r.price(asset_id)? {
                    old.is_stale = true;
                    r.set_price(asset_id, &old)?;
                }
                return Ok(None);
            };
            if let Some(code) = code
                && let Some(mut a) = r.asset(asset_id)?
                && a.identifier.as_deref() != Some(code)
            {
                a.row.identifier = Some(code.to_owned());
                r.update_asset(&a)?;
            }
            let price = Price {
                price: paise,
                fetched_at: now,
                source: Some(q.source.to_owned()),
                is_stale: false,
            };
            r.set_price(asset_id, &price)?;
            Ok::<_, ServiceError>(Some(price))
        })
    }

    /// Looks a holding's price up and saves it; `None` for a closed holding, a kind with no
    /// price feed, or a lookup that failed (an old price is then marked stale).
    ///
    /// # Errors
    /// `NotFound` for an unknown holding.
    pub fn refresh(&self, asset_id: i64) -> ServiceResult<Option<Price>> {
        let asset = self
            .store
            .read(|r| r.asset(asset_id))?
            .ok_or_else(|| ServiceError::NotFound(format!("Asset {asset_id} not found")))?;
        if !asset.is_active || !has_feed(asset.asset_type) {
            return Ok(None);
        }
        let code = self.nps_codes(&[&asset]).pop().map(|c| c.1);
        let quote = self.look_up(&asset, code.as_deref());
        self.save(asset_id, quote.as_ref(), code.as_deref())
    }

    /// Funds' prices, one after another with a pause (mfapi.in throttles). The site leaves a
    /// call unanswered now and then, so a fund that got no price is asked once more; not when
    /// the site is down, which would only double the wait.
    fn look_up_funds(&self, funds: &[&Stored<Asset>]) -> Vec<(i64, Option<Quote>)> {
        let mut results = Vec::with_capacity(funds.len());
        for (i, a) in funds.iter().enumerate() {
            if i > 0 {
                std::thread::sleep(self.feeds.pause);
            }
            results.push((a.id, self.look_up(a, None)));
        }
        let mut answered = results.iter().any(|(_, quote)| quote.is_some());
        let mut wait = self.feeds.pause * PAUSES_BEFORE_RETRY;
        for (a, (_, quote)) in funds.iter().zip(&mut results) {
            // A fund with no scheme code has nothing to ask for.
            if quote.is_some() || a.mfapi_scheme_code.as_deref().is_none_or(str::is_empty) {
                continue;
            }
            std::thread::sleep(wait);
            wait = self.feeds.pause;
            *quote = self.look_up(a, None);
            answered |= quote.is_some();
            if !answered {
                break;
            }
        }
        results
    }

    /// Every open holding's price: looked up in parallel, funds one after another, then
    /// saved in one go.
    ///
    /// # Errors
    /// When the store refuses it.
    pub fn refresh_all(&self) -> ServiceResult<Refreshed> {
        let assets = self.open_holdings(None)?;
        let refs: Vec<&Stored<Asset>> = assets.iter().collect();
        let codes = self.nps_codes(&refs);
        self.save_codes(&codes)?;
        let fetchable: Vec<&Stored<Asset>> = refs
            .iter()
            .copied()
            .filter(|a| has_feed(a.asset_type))
            .collect();
        let skipped = refs.len() - fetchable.len();
        let code_of = |id: i64| codes.iter().find(|c| c.0 == id).map(|c| c.1.as_str());
        let (funds, others): (Vec<&Stored<Asset>>, Vec<&Stored<Asset>>) = fetchable
            .iter()
            .partition(|a| a.asset_type == AssetType::Mf);
        let mut results: Vec<(i64, Option<Quote>)> = Vec::new();
        std::thread::scope(|scope| {
            let per = others.len().div_ceil(WORKERS).max(1);
            let handles: Vec<_> = others
                .chunks(per)
                .map(|chunk| {
                    let ids: Vec<i64> = chunk.iter().map(|a| a.id).collect();
                    let handle = scope.spawn(move || {
                        chunk
                            .iter()
                            .map(|a| (a.id, self.look_up(a, code_of(a.id))))
                            .collect::<Vec<_>>()
                    });
                    (ids, handle)
                })
                .collect();
            for (ids, h) in handles {
                // A lookup that panicked counts as failed for every holding it had.
                results.extend(
                    h.join()
                        .unwrap_or_else(|_| ids.into_iter().map(|id| (id, None)).collect()),
                );
            }
        });
        results.extend(self.look_up_funds(&funds));
        let now = self.clock.now();
        self.store.write(|r| {
            let mut done = Refreshed {
                skipped: Some(skipped),
                ..Refreshed::default()
            };
            for (id, quote) in &results {
                if r.asset(*id)?.is_none() {
                    continue;
                }
                if let Some((q, paise)) =
                    quote.as_ref().and_then(|q| price_paise(q).map(|p| (q, p)))
                {
                    r.set_price(
                        *id,
                        &Price {
                            price: paise,
                            fetched_at: now,
                            source: Some(q.source.to_owned()),
                            is_stale: false,
                        },
                    )?;
                    done.refreshed += 1;
                } else {
                    if let Some(mut old) = r.price(*id)? {
                        old.is_stale = true;
                        r.set_price(*id, &old)?;
                    }
                    done.failed += 1;
                }
            }
            Ok::<_, ServiceError>(done)
        })
    }

    /// The prices of every open holding of one kind, one after another.
    ///
    /// # Errors
    /// When the store refuses it.
    pub fn refresh_kind(&self, kind: AssetType) -> ServiceResult<Refreshed> {
        let assets = self.open_holdings(Some(kind))?;
        if assets.is_empty() || !has_feed(kind) {
            return Ok(Refreshed::default());
        }
        let refs: Vec<&Stored<Asset>> = assets.iter().collect();
        let codes = self.nps_codes(&refs);
        self.save_codes(&codes)?;
        let found: Vec<(i64, Option<Quote>)> = assets
            .iter()
            .map(|a| {
                (
                    a.id,
                    self.look_up(a, codes.iter().find(|c| c.0 == a.id).map(|c| c.1.as_str())),
                )
            })
            .collect();
        let now = self.clock.now();
        self.store.write(|r| {
            let mut done = Refreshed::default();
            for (id, quote) in &found {
                if r.asset(*id)?.is_none() {
                    continue;
                }
                // Unlike a refresh of all prices, a failure leaves the old price as it is.
                let Some((q, paise)) = quote.as_ref().and_then(|q| price_paise(q).map(|p| (q, p)))
                else {
                    done.failed += 1;
                    continue;
                };
                r.set_price(
                    *id,
                    &Price {
                        price: paise,
                        fetched_at: now,
                        source: Some(q.source.to_owned()),
                        is_stale: false,
                    },
                )?;
                done.refreshed += 1;
            }
            Ok::<_, ServiceError>(done)
        })
    }

    fn open_holdings(&self, kind: Option<AssetType>) -> ServiceResult<Vec<Stored<Asset>>> {
        Ok(self.store.read(|r| {
            r.assets(&AssetFilter {
                asset_type: kind,
                active: Some(true),
                ..AssetFilter::default()
            })
        })?)
    }

    /// Keeps the NPS scheme codes found as the holdings' identifiers.
    fn save_codes(&self, codes: &[(i64, String)]) -> ServiceResult<()> {
        if codes.is_empty() {
            return Ok(());
        }
        self.store.write(|r| {
            for (id, code) in codes {
                if let Some(mut a) = r.asset(*id)?
                    && a.identifier.as_deref() != Some(code.as_str())
                {
                    a.row.identifier = Some(code.clone());
                    r.update_asset(&a)?;
                }
            }
            Ok::<_, ServiceError>(())
        })
    }
}
