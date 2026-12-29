//! Holdings typed in: the holding with its deposit terms, its transactions and valuations.
//! Every change first asks the entry rules, as the Python routes did.
#![allow(
    unused_qualifications,
    reason = "utoipa writes the query parameters' type out in full"
)]

use dhan_domain::{AssetClass, AssetType, Compounding, DepositType, TxnType};
use dhan_ports::{AssetFilter, Repos, Store, Stored, TrialCopy, Valuation};
use dhan_services::records::{
    self, AssetChange, DepositChange, EntryRules, NewAsset, NewDeposit, NewTxn, TxnChange,
};
use dhan_services::{ServiceError, ServiceResult};
use jiff::civil::Date;
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use super::{Answer, Done, Made, Shared, made, run};
use crate::App;
use crate::extract::{Body, Confirm, Ids, Params, Remove, Settle, member_ids};
use crate::views::{
    AssetDetail, AssetView, DepositView, TxnPage, TxnView, ValuationView, price_json, returns_json,
};

fn inr() -> String {
    "INR".to_owned()
}

const fn yes() -> bool {
    true
}

/// A deposit's terms as typed in.
#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct DepositBody {
    bank: String,
    #[schema(value_type = String)]
    fd_type: DepositType,
    principal_amount: f64,
    interest_rate_pct: f64,
    #[schema(value_type = String)]
    compounding: Compounding,
    #[schema(value_type = String, format = Date)]
    start_date: Date,
    #[schema(value_type = String, format = Date)]
    maturity_date: Date,
    /// Worked out when left out.
    maturity_amount: Option<f64>,
    #[serde(default)]
    is_matured: bool,
    #[serde(default = "yes")]
    tds_applicable: bool,
    notes: Option<String>,
}

impl From<DepositBody> for NewDeposit {
    fn from(d: DepositBody) -> NewDeposit {
        NewDeposit {
            bank: d.bank,
            fd_type: d.fd_type,
            principal_inr: d.principal_amount,
            interest_rate_pct: d.interest_rate_pct,
            compounding: d.compounding,
            start_date: d.start_date,
            maturity_date: d.maturity_date,
            maturity_amount_inr: d.maturity_amount,
            is_matured: d.is_matured,
            tds_applicable: d.tds_applicable,
            notes: d.notes,
        }
    }
}

/// A holding as typed in, with a deposit's terms for a deposit.
#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct AssetBody {
    name: String,
    member_id: Option<i64>,
    identifier: Option<String>,
    mfapi_scheme_code: Option<String>,
    #[schema(value_type = String)]
    asset_type: AssetType,
    #[schema(value_type = String)]
    asset_class: AssetClass,
    #[serde(default = "inr")]
    currency: String,
    #[serde(default = "yes")]
    is_active: bool,
    notes: Option<String>,
    deposit: Option<DepositBody>,
    /// Its first purchase, saved with it.
    first_txn: Option<TxnBody>,
    /// What it is worth, saved with it.
    valuation: Option<ValuationBody>,
}

/// What changes in a deposit's terms: only what is sent. A holding with no terms yet needs
/// all of them.
#[derive(Debug, Default, Deserialize, ToSchema)]
pub(crate) struct DepositPatch {
    bank: Option<String>,
    #[schema(value_type = Option<String>)]
    fd_type: Option<DepositType>,
    principal_amount: Option<f64>,
    interest_rate_pct: Option<f64>,
    #[schema(value_type = Option<String>)]
    compounding: Option<Compounding>,
    #[schema(value_type = Option<String>, format = Date)]
    start_date: Option<Date>,
    #[schema(value_type = Option<String>, format = Date)]
    maturity_date: Option<Date>,
    maturity_amount: Option<f64>,
    is_matured: Option<bool>,
    tds_applicable: Option<bool>,
    notes: Option<String>,
}

impl DepositPatch {
    fn change(self) -> DepositChange {
        DepositChange {
            bank: self.bank,
            fd_type: self.fd_type,
            principal_inr: self.principal_amount,
            interest_rate_pct: self.interest_rate_pct,
            compounding: self.compounding,
            start_date: self.start_date,
            maturity_date: self.maturity_date,
            maturity_amount_inr: self.maturity_amount,
            is_matured: self.is_matured,
            tds_applicable: self.tds_applicable,
            notes: self.notes,
        }
    }

    /// New terms, for a holding that has none yet.
    fn whole(self) -> ServiceResult<NewDeposit> {
        let (
            Some(bank),
            Some(fd_type),
            Some(principal_inr),
            Some(interest_rate_pct),
            Some(compounding),
            Some(start_date),
            Some(maturity_date),
        ) = (
            self.bank,
            self.fd_type,
            self.principal_amount,
            self.interest_rate_pct,
            self.compounding,
            self.start_date,
            self.maturity_date,
        )
        else {
            return Err(ServiceError::Invalid(
                "body.deposit: this holding has no deposit terms yet, so give the bank, fd_type, principal_amount, interest_rate_pct, compounding, start_date and maturity_date".into(),
            ));
        };
        Ok(NewDeposit {
            bank,
            fd_type,
            principal_inr,
            interest_rate_pct,
            compounding,
            start_date,
            maturity_date,
            maturity_amount_inr: self.maturity_amount,
            is_matured: self.is_matured.unwrap_or(false),
            tds_applicable: self.tds_applicable.unwrap_or(true),
            notes: self.notes,
        })
    }
}

/// What changes in a holding: only what is sent.
#[derive(Debug, Default, Deserialize, ToSchema)]
pub(crate) struct AssetPatch {
    name: Option<String>,
    identifier: Option<String>,
    mfapi_scheme_code: Option<String>,
    #[schema(value_type = Option<String>)]
    asset_type: Option<AssetType>,
    #[schema(value_type = Option<String>)]
    asset_class: Option<AssetClass>,
    currency: Option<String>,
    is_active: Option<bool>,
    notes: Option<String>,
    deposit: Option<DepositPatch>,
}

/// The holding with its deposit terms and valuations, as stored now.
fn detail(r: &mut dyn Repos, id: i64) -> ServiceResult<AssetDetail> {
    let (asset, goals) = records::asset_with_goals(r, id)?;
    let deposit = r.deposit(id)?;
    let valuations = r.valuations_of_asset(id)?;
    Ok(AssetDetail {
        asset: AssetView::new(&asset, &goals),
        deposit: deposit.as_ref().map(DepositView::from),
        valuations: valuations.iter().map(ValuationView::from).collect(),
        returns: None,
        returns_message: None,
        price: None,
    })
}

/// The holding with its returns and price. Neither stops the answer: the holding is saved
/// (or found) whatever they give.
fn complete<S: Store + TrialCopy + 'static>(app: &App<S>, mut d: AssetDetail) -> AssetDetail {
    let id = d.asset.id;
    let returns = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.returns().asset_returns(id)
    }));
    match returns {
        Ok(Ok(r)) => d.returns = Some(returns_json(&r)),
        Ok(Err(ServiceError::Unworkable(why))) => d.returns_message = Some(why),
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "a holding's returns could not be read");
            d.returns_message = Some("The returns could not be worked out just now.".into());
        }
        Err(_) => {
            tracing::error!("a holding's returns stopped unexpectedly");
            d.returns_message = Some("The returns could not be worked out just now.".into());
        }
    }
    match app.prices().price(id) {
        Ok(p) => d.price = p.map(|p| price_json(id, &p)),
        Err(e) => tracing::warn!(error = %e, "a holding's price could not be read"),
    }
    d
}

#[utoipa::path(post, path = "/api/assets", tag = "records", request_body = AssetBody,
    params(("confirm" = Option<bool>, Query, description = "The risk of typing this in was shown and accepted")),
    responses((status = 201, body = AssetDetail),
        (status = 403, description = "A statement has it: import it instead"),
        (status = 409, description = "CONFIRMATION_NEEDED: show the risk, then send again with confirm")))]
pub(crate) async fn create<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(c): Params<Confirm>,
    Body(b): Body<AssetBody>,
) -> Made<AssetDetail> {
    let done = run(app.0, move |app| {
        let bank = b.deposit.as_ref().map(|d| d.bank.as_str());
        let rule = app
            .entry_rules()
            .typed(b.asset_type, b.identifier.as_deref(), bank);
        EntryRules::enforce(&rule, c.confirm)?;
        let new = NewAsset {
            name: b.name,
            member_id: b.member_id,
            identifier: b.identifier,
            mfapi_scheme_code: b.mfapi_scheme_code,
            asset_type: b.asset_type,
            asset_class: b.asset_class,
            currency: b.currency,
            is_active: b.is_active,
            notes: b.notes,
        };
        let deposit = b.deposit.map(NewDeposit::from);
        let (first, value) = (b.first_txn.map(NewTxn::from), b.valuation);
        // The holding and what comes with it are saved together, or not at all.
        let made = app.store.write(|r| {
            let asset = records::create_asset(r, &new)?;
            if let Some(d) = &deposit {
                records::create_deposit(r, asset.id, d)?;
            }
            if let Some(t) = &first {
                records::create_txn(r, asset.id, t)?;
            }
            if let Some(v) = &value {
                v.save(r, asset.id)?;
            }
            detail(r, asset.id)
        })?;
        Ok(complete(app, made))
    })
    .await?;
    Ok(made(done))
}

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct ListQuery {
    /// Comma-separated member IDs; every member's when left out.
    member_ids: Option<String>,
}

/// Every holding as stored, closed ones and those whose figures cannot be worked out
/// included (the holdings list leaves those out), for the command line to find one by name.
#[utoipa::path(get, path = "/api/assets", tag = "records", params(ListQuery),
    responses((status = 200, body = Vec<AssetView>)))]
pub(crate) async fn list<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Params(q): Params<ListQuery>,
) -> Answer<Vec<AssetView>> {
    let members = member_ids(q.member_ids.as_deref())?;
    let found = run(app.0, move |app| {
        app.store.read(|r| {
            let filter = AssetFilter {
                member_ids: members,
                ..AssetFilter::default()
            };
            records::list_assets(r, &filter)?
                .iter()
                .map(|a| {
                    let (_, goals) = records::asset_with_goals(r, a.id)?;
                    Ok(AssetView::new(a, &goals))
                })
                .collect::<ServiceResult<Vec<_>>>()
        })
    })
    .await?;
    Ok(axum::Json(found))
}

#[utoipa::path(get, path = "/api/assets/{asset_id}", tag = "records",
    params(("asset_id" = i64, Path)), responses((status = 200, body = AssetDetail), (status = 404)))]
pub(crate) async fn get<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
) -> Answer<AssetDetail> {
    let found = run(app.0, move |app| {
        let d = app.store.read(|r| detail(r, id))?;
        Ok(complete(app, d))
    })
    .await?;
    Ok(axum::Json(found))
}

#[utoipa::path(put, path = "/api/assets/{asset_id}", tag = "records", request_body = AssetPatch,
    params(("asset_id" = i64, Path), ("confirm" = Option<bool>, Query)),
    responses((status = 200, body = AssetDetail), (status = 404)))]
pub(crate) async fn update<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
    Params(c): Params<Confirm>,
    Body(b): Body<AssetPatch>,
) -> Answer<AssetDetail> {
    let done = run(app.0, move |app| {
        let rules = app.entry_rules();
        let AssetPatch {
            name,
            identifier,
            mfapi_scheme_code,
            asset_type,
            asset_class,
            currency,
            is_active,
            notes,
            deposit,
        } = b;
        let change = AssetChange {
            name,
            identifier: identifier.clone(),
            mfapi_scheme_code,
            asset_type,
            asset_class,
            currency,
            is_active,
            notes,
        };
        let done = app.store.write(|r| {
            // Python's order: the holding's change is checked against it as stored, a new
            // type against that type; new terms are checked once the change is made, so
            // their bank meets the holding's new type.
            rules.allow_change(r, id, c.confirm, None)?;
            if let Some(t) = asset_type {
                rules.allow_new(t, c.confirm, identifier.as_deref())?;
            }
            records::update_asset(r, id, &change)?;
            match deposit {
                Some(d) if r.deposit(id)?.is_some() => {
                    records::update_deposit(r, id, &d.change())?;
                }
                Some(d) => {
                    rules.allow_change(r, id, c.confirm, d.bank.as_deref())?;
                    records::create_deposit(r, id, &d.whole()?)?;
                }
                None => {}
            }
            // And as it is now: a gold holding given an ETF's ISIN, or a deposit moved to a
            // bank whose advice is imported, is the statement's to bring.
            rules.allow_change(r, id, c.confirm, None)?;
            records::check_stored_terms(r, id)?;
            detail(r, id)
        })?;
        Ok(complete(app, done))
    })
    .await?;
    Ok(axum::Json(done))
}

#[utoipa::path(delete, path = "/api/assets/{asset_id}", tag = "records",
    params(("asset_id" = i64, Path), ("confirm" = Option<bool>, Query),
        ("delete" = Option<bool>, Query, description = "Delete property or gold typed in by mistake, with its entries")),
    responses((status = 200, body = AssetView, description = "Closed: kept with its history, shown as inactive; or as it was, when deleted")))]
pub(crate) async fn close<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
    Params(c): Params<Remove>,
) -> Answer<AssetView> {
    let done = run(app.0, move |app| {
        let rules = app.entry_rules();
        app.store.write(|r| {
            rules.allow_change(r, id, c.confirm, None)?;
            if c.delete {
                let (asset, goals) = records::asset_with_goals(r, id)?;
                records::delete_asset(r, id)?;
                return Ok(AssetView::new(&asset, &goals));
            }
            let asset = records::close_asset(r, id)?;
            let (_, goals) = records::asset_with_goals(r, id)?;
            Ok(AssetView::new(&asset, &goals))
        })
    })
    .await?;
    Ok(axum::Json(done))
}

// ── Transactions ─────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize, IntoParams)]
pub(crate) struct Page {
    #[serde(default = "first")]
    page: u32,
    #[serde(default = "ten")]
    page_size: u32,
}

const fn first() -> u32 {
    1
}

const fn ten() -> u32 {
    10
}

#[utoipa::path(get, path = "/api/assets/{asset_id}/transactions", tag = "records",
    params(("asset_id" = i64, Path), Page), responses((status = 200, body = TxnPage)))]
pub(crate) async fn txns<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(id): Ids<i64>,
    Params(p): Params<Page>,
) -> Answer<TxnPage> {
    let (items, total) = run(app.0, move |app| {
        // An unknown holding has no transactions, as in Python.
        app.store
            .read(|r| records::txns_page(r, id, p.page, p.page_size))
    })
    .await?;
    let size = i64::from(p.page_size);
    Ok(axum::Json(TxnPage {
        items: items.iter().map(TxnView::from).collect(),
        total,
        page: p.page,
        page_size: p.page_size,
        total_pages: if total > 0 {
            (total + size - 1) / size
        } else {
            1
        },
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct TxnBody {
    #[serde(rename = "type")]
    #[schema(value_type = String)]
    kind: TxnType,
    #[schema(value_type = String, format = Date)]
    date: Date,
    units: Option<f64>,
    price_per_unit: Option<f64>,
    forex_rate: Option<f64>,
    amount_inr: f64,
    #[serde(default)]
    charges_inr: f64,
    txn_id: Option<String>,
    lot_id: Option<String>,
    notes: Option<String>,
}

impl From<TxnBody> for NewTxn {
    fn from(t: TxnBody) -> NewTxn {
        NewTxn {
            kind: t.kind,
            date: t.date,
            units: t.units,
            price_per_unit: t.price_per_unit,
            forex_rate: t.forex_rate,
            amount_inr: t.amount_inr,
            charges_inr: t.charges_inr,
            txn_id: t.txn_id,
            lot_id: t.lot_id,
            notes: t.notes,
        }
    }
}

/// Runs a change to a holding's transactions, then closes or opens the holding if asked.
fn txn_change<T>(
    r: &mut dyn Repos,
    rules: EntryRules,
    asset_id: i64,
    c: &Settle,
    work: impl FnOnce(&mut dyn Repos) -> ServiceResult<T>,
) -> ServiceResult<T> {
    rules.allow_change(r, asset_id, c.confirm, None)?;
    let done = work(r)?;
    if c.settle {
        records::settle(r, asset_id)?;
    }
    Ok(done)
}

#[utoipa::path(post, path = "/api/assets/{asset_id}/transactions", tag = "records", request_body = TxnBody,
    params(("asset_id" = i64, Path), ("confirm" = Option<bool>, Query),
        ("settle" = Option<bool>, Query, description = "Close property or gold once all is sold, open it when some is left")),
    responses((status = 201, body = TxnView), (status = 409, description = "DUPLICATE or CONFIRMATION_NEEDED")))]
pub(crate) async fn add_txn<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(asset_id): Ids<i64>,
    Params(c): Params<Settle>,
    Body(t): Body<TxnBody>,
) -> Made<TxnView> {
    let new = NewTxn::from(t);
    let done = run(app.0, move |app| {
        let rules = app.entry_rules();
        app.store.write(|r| {
            txn_change(r, rules, asset_id, &c, |r| {
                records::create_txn(r, asset_id, &new)
            })
        })
    })
    .await?;
    Ok(made(TxnView::from(&done)))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub(crate) struct TxnPatch {
    #[serde(rename = "type")]
    #[schema(value_type = Option<String>)]
    kind: Option<TxnType>,
    #[schema(value_type = Option<String>, format = Date)]
    date: Option<Date>,
    units: Option<f64>,
    price_per_unit: Option<f64>,
    forex_rate: Option<f64>,
    amount_inr: Option<f64>,
    charges_inr: Option<f64>,
    notes: Option<String>,
}

#[utoipa::path(put, path = "/api/assets/{asset_id}/transactions/{txn_id}", tag = "records", request_body = TxnPatch,
    params(("asset_id" = i64, Path), ("txn_id" = i64, Path), ("confirm" = Option<bool>, Query),
        ("settle" = Option<bool>, Query, description = "Close property or gold once all is sold, open it when some is left")),
    responses((status = 200, body = TxnView), (status = 404)))]
pub(crate) async fn change_txn<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids((asset_id, id)): Ids<(i64, i64)>,
    Params(c): Params<Settle>,
    Body(t): Body<TxnPatch>,
) -> Answer<TxnView> {
    let change = TxnChange {
        kind: t.kind,
        date: t.date,
        units: t.units,
        price_per_unit: t.price_per_unit,
        forex_rate: t.forex_rate,
        amount_inr: t.amount_inr,
        charges_inr: t.charges_inr,
        notes: t.notes,
    };
    let done = run(app.0, move |app| {
        let rules = app.entry_rules();
        app.store.write(|r| {
            txn_change(r, rules, asset_id, &c, |r| {
                records::update_txn(r, asset_id, id, &change)
            })
        })
    })
    .await?;
    Ok(axum::Json(TxnView::from(&done)))
}

#[utoipa::path(delete, path = "/api/assets/{asset_id}/transactions/{txn_id}", tag = "records",
    params(("asset_id" = i64, Path), ("txn_id" = i64, Path), ("confirm" = Option<bool>, Query),
        ("settle" = Option<bool>, Query, description = "Close property or gold once all is sold, open it when some is left")),
    responses((status = 204), (status = 404)))]
pub(crate) async fn delete_txn<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids((asset_id, id)): Ids<(i64, i64)>,
    Params(c): Params<Settle>,
) -> Done {
    run(app.0, move |app| {
        let rules = app.entry_rules();
        app.store.write(|r| {
            txn_change(r, rules, asset_id, &c, |r| {
                records::delete_txn(r, asset_id, id)
            })
        })
    })
    .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

// ── Valuations ───────────────────────────────────────────────────────────────

fn manual() -> String {
    "manual".to_owned()
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct ValuationBody {
    #[schema(value_type = String, format = Date)]
    date: Date,
    value_inr: f64,
    #[serde(default = "manual")]
    source: String,
    notes: Option<String>,
}

impl ValuationBody {
    fn save(&self, r: &mut dyn Repos, asset_id: i64) -> ServiceResult<Stored<Valuation>> {
        let notes = self.notes.as_deref();
        records::create_valuation(r, asset_id, self.date, self.value_inr, &self.source, notes)
    }
}

#[utoipa::path(post, path = "/api/assets/{asset_id}/valuations", tag = "records", request_body = ValuationBody,
    params(("asset_id" = i64, Path), ("confirm" = Option<bool>, Query)),
    responses((status = 201, body = ValuationView), (status = 404)))]
pub(crate) async fn add_valuation<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids(asset_id): Ids<i64>,
    Params(c): Params<Confirm>,
    Body(v): Body<ValuationBody>,
) -> Made<ValuationView> {
    let done = run(app.0, move |app| {
        let rules = app.entry_rules();
        app.store.write(|r| {
            rules.allow_change(r, asset_id, c.confirm, None)?;
            v.save(r, asset_id)
        })
    })
    .await?;
    Ok(made(ValuationView::from(&done)))
}

#[utoipa::path(delete, path = "/api/assets/{asset_id}/valuations/{valuation_id}", tag = "records",
    params(("asset_id" = i64, Path), ("valuation_id" = i64, Path), ("confirm" = Option<bool>, Query)),
    responses((status = 204), (status = 404)))]
pub(crate) async fn delete_valuation<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Ids((asset_id, id)): Ids<(i64, i64)>,
    Params(c): Params<Confirm>,
) -> Done {
    run(app.0, move |app| {
        let rules = app.entry_rules();
        app.store.write(|r| {
            rules.allow_change(r, asset_id, c.confirm, None)?;
            records::delete_valuation(r, asset_id, id)
        })
    })
    .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
