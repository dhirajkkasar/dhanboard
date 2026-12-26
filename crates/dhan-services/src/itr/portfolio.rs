//! What the portfolio knows that a return needs beyond realised gains. Ported from
//! `app/services/itr_portfolio.py`.

use dhan_domain::{AssetType, Txn, TxnType};
use dhan_itr::al::PropertyFound;
use dhan_itr::draft::PortfolioFacts;
use dhan_itr::family::{FamilyCard, family_assets};
use dhan_itr::periods::{cost_held, dividend_period, instalments_paid};
use dhan_ports::{AssetFilter, Repos};
use dhan_pytext::round_to_int;
use indexmap::IndexMap;
use jiff::civil::Date;
use serde_json::{Value, json};

use crate::{ServiceError, ServiceResult};

/// The facts the draft takes, and two it does not: whether shares vested, and which
/// holdings had a sale in the year (by name, sorted).
#[derive(Clone)]
pub struct YearPortfolio {
    pub facts: PortfolioFacts,
    pub vested: bool,
    pub sold: Vec<String>,
}

impl std::fmt::Debug for YearPortfolio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("YearPortfolio").finish_non_exhaustive()
    }
}

const SALES: [TxnType; 3] = [TxnType::Sell, TxnType::Redemption, TxnType::SwitchOut];

fn is_sale(t: &Txn) -> bool {
    SALES.contains(&t.kind)
}

/// `IN` and ten capitals or digits: an ISIN, so a gold fund rather than metal.
fn is_isin(identifier: Option<&str>) -> bool {
    identifier.is_some_and(|i| {
        let b = i.as_bytes();
        b.len() == 12
            && b.starts_with(b"IN")
            && b[2..]
                .iter()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    })
}

/// Python's `round(x)` as a whole number.
fn whole(x: f64) -> Value {
    round_to_int(x)
        .ok()
        .and_then(|s| s.parse::<i64>().ok())
        .map_or(Value::Null, Value::from)
}

#[allow(clippy::cast_precision_loss)]
fn rupees(paise: i64) -> f64 {
    paise as f64 / 100.0
}

/// Dividends by period, vests, assets at cost on 31 March, and holdings sold, for one
/// member's financial year.
///
/// # Errors
/// When the store cannot be read, the year label is not one, or a holding's transactions
/// cannot be matched into lots.
#[allow(clippy::too_many_lines)] // one pass over the holdings, as Python's
pub fn portfolio_facts(
    r: &mut dyn Repos,
    member_id: i64,
    fy_label: &str,
) -> ServiceResult<YearPortfolio> {
    let year: i16 = fy_label
        .get(..4)
        .and_then(|y| y.parse().ok())
        .ok_or_else(|| ServiceError::Invalid(format!("Invalid year label {fy_label}")))?;
    let bad_year = || ServiceError::Invalid(format!("Invalid year label {fy_label}"));
    let start = Date::new(year, 4, 1).map_err(|_| bad_year())?;
    let end =
        Date::new(year.checked_add(1).ok_or_else(bad_year)?, 3, 31).map_err(|_| bad_year())?;
    let unworkable = |e: dhan_engine::LotError| ServiceError::Unworkable(e.to_string());

    let mut dividends: IndexMap<String, f64> = IndexMap::new();
    let (mut vests, mut vested) = (0.0, false);
    let mut held: IndexMap<&str, f64> =
        IndexMap::from([("deposits", 0.0), ("shares", 0.0), ("jewellery", 0.0)]);
    let mut immovable: Vec<PropertyFound> = Vec::new();
    let mut sold: Vec<String> = Vec::new();
    let assets = r.assets(&AssetFilter {
        member_ids: Some(vec![member_id]),
        ..AssetFilter::default()
    })?;
    for a in assets {
        let a = a.row;
        let kind = a.asset_type;
        let txns: Vec<Txn> = r
            .txns_of_asset(a.id)?
            .into_iter()
            .map(|t| t.row)
            .filter(|t| t.date <= end)
            .collect();
        let this_year: Vec<&Txn> = txns.iter().filter(|t| t.date >= start).collect();
        for t in &this_year {
            if t.kind == TxnType::Dividend && matches!(kind, AssetType::StockIn | AssetType::Mf) {
                let cell = dividend_period(t.date, i32::from(year)).ok_or_else(|| {
                    ServiceError::Unworkable(format!("{} is outside the financial year", t.date))
                })?;
                *dividends.entry(cell.to_owned()).or_insert(0.0) += rupees(t.amount.0);
            } else if t.kind == TxnType::Vest {
                vested = true;
                vests += t.units.unwrap_or(0.0)
                    * t.price_per_unit.unwrap_or(0.0)
                    * t.forex_rate.unwrap_or(0.0);
            }
        }
        if this_year.iter().any(|t| is_sale(t)) {
            sold.push(a.name.clone());
        }

        // A gold fund is a security; only metal is jewellery or bullion.
        let shares = matches!(
            kind,
            AssetType::StockIn
                | AssetType::StockUs
                | AssetType::Rsu
                | AssetType::Mf
                | AssetType::Sgb
        ) || (kind == AssetType::Gold && is_isin(a.identifier.as_deref()));
        if shares {
            held["shares"] += cost_held(&txns).map_err(unworkable)?;
        } else if kind == AssetType::Gold {
            held["jewellery"] += cost_held(&txns).map_err(unworkable)?;
        } else if kind == AssetType::RealEstate {
            let paid: i64 = txns
                .iter()
                .filter(|t| t.amount.0 < 0)
                .map(|t| -t.amount.0)
                .sum();
            let cost = rupees(paid);
            if cost != 0.0 && !txns.iter().any(is_sale) {
                immovable.push(PropertyFound {
                    description: a.name.chars().take(25).collect(),
                    amount: whole(cost).as_f64().unwrap_or(cost),
                    ..PropertyFound::default()
                });
            }
        } else if matches!(kind, AssetType::Fd | AssetType::Rd)
            && let Some(fd) = r.deposit(a.id)?
        {
            let fd = fd.row;
            let open = fd.start_date <= end
                && end < fd.maturity_date
                && !txns
                    .iter()
                    .any(|t| matches!(t.kind, TxnType::Withdrawal | TxnType::Redemption));
            if open {
                let count = if kind == AssetType::Rd {
                    instalments_paid(fd.start_date, end)
                } else {
                    1
                };
                // As Python: the instalments times the paise, then to rupees.
                held["deposits"] += rupees(i64::from(count).saturating_mul(fd.principal.0));
            }
        }
    }

    let cards: Vec<FamilyCard> = r
        .family_infos(None, Some(&[member_id]))?
        .into_iter()
        .map(|c| {
            let c = c.row;
            // `json.loads(fields or "{}") or {}`: an empty value is no fields; anything else
            // that is not an object fails, as it does in Python.
            let unreadable = || {
                ServiceError::Unworkable(format!("The Family page card {} cannot be read", c.id))
            };
            let fields = match c.fields_json.as_deref().filter(|f| !f.is_empty()) {
                None => IndexMap::new(),
                Some(text) => {
                    match serde_json::from_str::<Value>(text).map_err(|_| unreadable())? {
                        Value::Object(m) => m.into_iter().collect(),
                        v if !dhan_itr::al::truthy(&v) => IndexMap::new(),
                        _ => return Err(unreadable()),
                    }
                }
            };
            Ok(FamilyCard {
                category: c.category.as_str().to_owned(),
                label: c.label,
                fields,
            })
        })
        .collect::<ServiceResult<_>>()?;
    let family = family_assets(&cards, end, &immovable);

    let mut assets = serde_json::Map::new();
    for (k, v) in &held {
        assets.insert((*k).to_owned(), whole(*v));
    }
    for (k, v) in &family.amounts {
        assets.insert(k.clone(), json!(v));
    }
    assets.insert("immovable".into(), json!(family.immovable));
    let mut sources = serde_json::Map::new();
    sources.insert(
        "deposits".into(),
        json!(["Fixed and recurring deposits in the tracker"]),
    );
    sources.insert(
        "shares".into(),
        json!(["Shares, funds and bonds in the tracker, at cost"]),
    );
    sources.insert(
        "jewellery".into(),
        json!(["Gold in the tracker, funds left out"]),
    );
    for (k, v) in &family.sources {
        sources.insert(k.clone(), json!(v));
    }
    assets.insert("sources".into(), Value::Object(sources));

    let facts: PortfolioFacts = serde_json::from_value(json!({
        "dividends": dividends,
        "vests": vests,
        "assets": assets,
        "asset_notes": family.notes,
    }))
    .map_err(|e| ServiceError::Unworkable(e.to_string()))?;
    sold.sort();
    sold.dedup();
    Ok(YearPortfolio {
        facts,
        vested,
        sold,
    })
}
