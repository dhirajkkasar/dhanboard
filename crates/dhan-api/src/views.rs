//! Responses, in the Python app's JSON: money in rupees, times as UTC without a zone (as
//! SQLite's `CURRENT_TIMESTAMP` gave them).

use dhan_domain::{
    Asset, AssetClass, AssetType, Compounding, DepositType, Member, Paise, Txn, TxnType,
};
use dhan_ports::{Deposit, Stored, Valuation};
use dhan_services::records::GoalRef;
use jiff::Timestamp;
use jiff::civil::Date;
use serde::Serialize;
use utoipa::ToSchema;

/// A stored time as Python's `isoformat()` showed it: `2026-12-20T06:30:00`, with the
/// microseconds when there are any.
pub(crate) fn when(t: Timestamp) -> String {
    let base = t
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .strftime("%Y-%m-%dT%H:%M:%S")
        .to_string();
    match t.subsec_microsecond() {
        0 => base,
        micros => format!("{base}.{micros:06}"),
    }
}

/// Paise as rupees, as Python's `/ 100.0`.
#[allow(clippy::cast_precision_loss)] // paise of any real amount fit a double exactly
pub(crate) fn rupees(p: Paise) -> f64 {
    p.0 as f64 / 100.0
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct MemberView {
    pub id: i64,
    pub pan: String,
    pub name: String,
    pub is_default: bool,
    pub created_at: String,
}

impl From<&Stored<Member>> for MemberView {
    fn from(m: &Stored<Member>) -> MemberView {
        MemberView {
            id: m.id,
            pan: m.pan.as_str().to_owned(),
            name: m.name.clone(),
            is_default: m.is_default,
            created_at: when(m.created_at),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct GoalRefView {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AssetView {
    pub id: i64,
    pub member_id: Option<i64>,
    pub name: String,
    pub identifier: Option<String>,
    pub mfapi_scheme_code: Option<String>,
    #[schema(value_type = String)]
    pub asset_type: AssetType,
    #[schema(value_type = String)]
    pub asset_class: AssetClass,
    pub currency: String,
    pub is_active: bool,
    pub notes: Option<String>,
    pub scheme_category: Option<String>,
    pub created_at: String,
    pub goals: Vec<GoalRefView>,
}

impl AssetView {
    pub(crate) fn new(a: &Stored<Asset>, goals: &[GoalRef]) -> AssetView {
        AssetView {
            id: a.id,
            member_id: a.member_id,
            name: a.name.clone(),
            identifier: a.identifier.clone(),
            mfapi_scheme_code: a.mfapi_scheme_code.clone(),
            asset_type: a.asset_type,
            asset_class: a.asset_class,
            currency: a.currency.clone(),
            is_active: a.is_active,
            notes: a.notes.clone(),
            scheme_category: a.scheme_category.clone(),
            created_at: when(a.created_at),
            goals: goals
                .iter()
                .map(|g| GoalRefView {
                    id: g.id,
                    name: g.name.clone(),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct TxnView {
    pub id: i64,
    pub txn_id: String,
    pub asset_id: i64,
    #[serde(rename = "type")]
    #[schema(value_type = String)]
    pub kind: TxnType,
    #[schema(value_type = String, format = Date)]
    pub date: Date,
    pub units: Option<f64>,
    pub price_per_unit: Option<f64>,
    pub forex_rate: Option<f64>,
    pub amount_inr: f64,
    pub charges_inr: f64,
    pub lot_id: Option<String>,
    pub notes: Option<String>,
    pub created_at: String,
}

impl From<&Stored<Txn>> for TxnView {
    fn from(t: &Stored<Txn>) -> TxnView {
        TxnView {
            id: t.id,
            txn_id: t.txn_id.clone(),
            asset_id: t.asset_id,
            kind: t.kind,
            date: t.date,
            units: t.units,
            price_per_unit: t.price_per_unit,
            forex_rate: t.forex_rate,
            amount_inr: rupees(t.amount),
            charges_inr: rupees(t.charges),
            lot_id: t.lot_id.clone(),
            notes: t.notes.clone(),
            created_at: when(t.created_at),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct TxnPage {
    pub items: Vec<TxnView>,
    pub total: i64,
    pub page: u32,
    pub page_size: u32,
    pub total_pages: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct ValuationView {
    pub id: i64,
    pub asset_id: i64,
    #[schema(value_type = String, format = Date)]
    pub date: Date,
    pub value_inr: f64,
    pub source: String,
    pub notes: Option<String>,
    pub created_at: String,
}

impl From<&Stored<Valuation>> for ValuationView {
    fn from(v: &Stored<Valuation>) -> ValuationView {
        ValuationView {
            id: v.id,
            asset_id: v.asset_id,
            date: v.date,
            value_inr: rupees(v.value),
            source: v.source.clone(),
            notes: v.notes.clone(),
            created_at: when(v.created_at),
        }
    }
}

/// A deposit's terms: Python's FD detail, which is one row per holding (so no ID of its own).
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct DepositView {
    pub asset_id: i64,
    pub bank: String,
    #[schema(value_type = String)]
    pub fd_type: DepositType,
    pub principal_amount: f64,
    pub interest_rate_pct: f64,
    #[schema(value_type = String)]
    pub compounding: Compounding,
    #[schema(value_type = String, format = Date)]
    pub start_date: Date,
    #[schema(value_type = String, format = Date)]
    pub maturity_date: Date,
    pub maturity_amount: Option<f64>,
    pub is_matured: bool,
    pub tds_applicable: bool,
    pub notes: Option<String>,
    pub created_at: String,
}

impl From<&Stored<Deposit>> for DepositView {
    fn from(d: &Stored<Deposit>) -> DepositView {
        DepositView {
            asset_id: d.asset_id,
            bank: d.bank.clone(),
            fd_type: d.fd_type,
            principal_amount: rupees(d.principal),
            interest_rate_pct: d.interest_rate_pct,
            compounding: d.compounding,
            start_date: d.start_date,
            maturity_date: d.maturity_date,
            maturity_amount: d.maturity_amount.map(rupees),
            is_matured: d.is_matured,
            tds_applicable: d.tds_applicable,
            notes: d.notes.clone(),
            created_at: when(d.created_at),
        }
    }
}

/// A holding with what is kept beside it.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct AssetDetail {
    #[serde(flatten)]
    pub asset: AssetView,
    pub deposit: Option<DepositView>,
    pub valuations: Vec<ValuationView>,
    /// Its returns, as `GET /assets/{id}/returns` gave them in Python; null when they cannot
    /// be worked out, with the reason in `returns_message`.
    #[schema(value_type = Option<Object>)]
    pub returns: Option<serde_json::Value>,
    pub returns_message: Option<String>,
    /// The last price looked up, if any.
    #[schema(value_type = Option<Object>)]
    pub price: Option<serde_json::Value>,
}

/// A service's view as JSON, its `created_at` shown as the other records show it.
pub(crate) fn shown<T: Serialize>(view: &T, created_at: Timestamp) -> serde_json::Value {
    let mut v = serde_json::to_value(view).unwrap_or(serde_json::Value::Null);
    if let Some(o) = v.as_object_mut()
        && o.contains_key("created_at")
    {
        o.insert(
            "created_at".into(),
            serde_json::Value::String(when(created_at)),
        );
    }
    v
}

/// A service's answer as JSON; it cannot fail for the app's own types, and is an internal
/// error if it ever does.
pub(crate) fn shown_as_json<T: Serialize>(
    value: &T,
) -> dhan_services::ServiceResult<serde_json::Value> {
    serde_json::to_value(value)
        .map_err(|_| dhan_services::ServiceError::Failed("The answer could not be written.".into()))
}

/// A holding's last price, as Python's price route answered it.
pub(crate) fn price_json(asset_id: i64, p: &dhan_ports::Price) -> serde_json::Value {
    serde_json::json!({
        "asset_id": asset_id,
        "price_inr": rupees(p.price),
        "fetched_at": when(p.fetched_at),
        "source": p.source,
        "is_stale": p.is_stale,
    })
}

/// A holding's returns as Python's returns route answered them.
pub(crate) fn returns_json(r: &dhan_services::returns::AssetReturns) -> serde_json::Value {
    serde_json::json!({
        "asset_id": r.asset_id, "asset_type": r.asset_type, "total_invested": r.invested,
        "current_value": r.current_value, "xirr": r.xirr, "cagr": r.cagr,
        "absolute_return": r.current_pnl, "alltime_pnl": r.alltime_pnl, "message": r.message,
        "maturity_amount": r.maturity_amount, "accrued_value_today": r.accrued_value_today,
        "days_to_maturity": r.days_to_maturity, "total_units": r.total_units,
        "avg_price": r.avg_price, "current_price": r.current_price,
        "st_unrealised_gain": r.st_unrealised_gain, "lt_unrealised_gain": r.lt_unrealised_gain,
        "st_realised_gain": r.st_realised_gain, "lt_realised_gain": r.lt_realised_gain,
        "taxable_interest": r.taxable_interest, "potential_tax_30pct": r.potential_tax_30pct,
        "pension_contributed": r.pension_contributed, "price_is_stale": r.price_is_stale,
        "price_fetched_at": r.price_fetched_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_money_as_python_showed_them() {
        let t: Timestamp = "2026-12-20T06:30:05.1234567Z".parse().unwrap();
        assert_eq!(when(t), "2026-12-20T06:30:05.123456");
        let t: Timestamp = "2026-12-20T06:30:05Z".parse().unwrap();
        assert_eq!(when(t), "2026-12-20T06:30:05");
        assert!((rupees(Paise(12_345)) - 123.45).abs() < f64::EPSILON);
        assert!((rupees(Paise(-5)) + 0.05).abs() < f64::EPSILON);
    }
}
