//! Members, holdings, transactions, valuations and deposit terms, as typed in. Ported from
//! `member_service.py`, `asset_service.py`, `transaction_service.py`,
//! `valuation_service.py`, `fd_detail_service.py` and `deposits_service.py`.

use dhan_domain::{
    Asset, AssetClass, AssetType, Compounding, DepositType, Member, Paise, Pan, Txn, TxnType,
    py_float_str, sha256_hex,
};
use dhan_engine::deposit_maturity;
use dhan_ports::{AssetFilter, Deposit, Repos, Stored, Valuation};
use jiff::civil::Date;

use crate::error::{ServiceError, ServiceResult};

fn not_found(what: &str, id: i64) -> ServiceError {
    ServiceError::NotFound(format!("{what} {id} not found"))
}

/// A date typed in, within the years the app works with.
pub(crate) fn day(d: Date) -> ServiceResult<Date> {
    dhan_domain::check_date(d).map_err(|_| {
        ServiceError::Invalid("A date is outside the years the app works with.".into())
    })
}

/// Paise from rupees typed in, as Python's `round(rupees * 100)`.
pub(crate) fn paise(rupees: f64) -> ServiceResult<Paise> {
    Paise::from_rupees_f64(rupees)
        .map_err(|_| ServiceError::Invalid("An amount is not a sensible number of rupees.".into()))
}

// ── Members ──────────────────────────────────────────────────────────────────

/// Adds a member; a PAN can belong to one member only.
///
/// # Errors
/// `Invalid` for a malformed PAN; `Conflict` for a PAN already there.
pub fn create_member(r: &mut dyn Repos, pan: &str, name: &str) -> ServiceResult<Stored<Member>> {
    let pan = dhan_pytext::upper(dhan_pytext::strip(pan));
    let valid = pan.len() == 10
        && pan.bytes().enumerate().all(|(i, b)| match i {
            0..=4 | 9 => b.is_ascii_uppercase(),
            _ => b.is_ascii_digit(),
        });
    let pan: Pan =
        pan.parse().ok().filter(|_| valid).ok_or_else(|| {
            ServiceError::Invalid("Invalid PAN format. Expected: ABCDE1234F".into())
        })?;
    if r.member_by_pan(pan.as_str())?.is_some() {
        return Err(ServiceError::Duplicate(
            "A member with this PAN already exists".into(),
        ));
    }
    Ok(r.create_member(&Member {
        id: 0,
        pan,
        name: name.to_owned(),
        is_default: false,
    })?)
}

// ── Holdings ─────────────────────────────────────────────────────────────────

/// A holding as typed in.
#[derive(Clone, Debug, PartialEq)]
pub struct NewAsset {
    pub name: String,
    pub member_id: Option<i64>,
    pub identifier: Option<String>,
    pub mfapi_scheme_code: Option<String>,
    pub asset_type: AssetType,
    pub asset_class: AssetClass,
    pub currency: String,
    pub is_active: bool,
    pub notes: Option<String>,
}

/// # Errors
/// When the store refuses it.
pub fn create_asset(r: &mut dyn Repos, a: &NewAsset) -> ServiceResult<Stored<Asset>> {
    if let Some(m) = a.member_id
        && r.member(m)?.is_none()
    {
        return Err(ServiceError::NotFound(format!("Member {m} not found")));
    }
    Ok(r.create_asset(&Asset {
        id: 0,
        member_id: a.member_id,
        name: a.name.clone(),
        identifier: a.identifier.clone(),
        mfapi_scheme_code: a.mfapi_scheme_code.clone(),
        scheme_category: None,
        asset_type: a.asset_type,
        asset_class: a.asset_class,
        currency: a.currency.clone(),
        is_active: a.is_active,
        notes: a.notes.clone(),
    })?)
}

/// What changes in a holding; `None` keeps the stored value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssetChange {
    pub name: Option<String>,
    pub identifier: Option<String>,
    pub mfapi_scheme_code: Option<String>,
    pub asset_type: Option<AssetType>,
    pub asset_class: Option<AssetClass>,
    pub currency: Option<String>,
    pub is_active: Option<bool>,
    pub notes: Option<String>,
}

/// # Errors
/// `NotFound` for an unknown holding.
pub fn update_asset(r: &mut dyn Repos, id: i64, c: &AssetChange) -> ServiceResult<Stored<Asset>> {
    let mut a = r.asset(id)?.ok_or_else(|| not_found("Asset", id))?;
    let row = &mut a.row;
    if let Some(v) = &c.name {
        row.name.clone_from(v);
    }
    if let Some(v) = &c.identifier {
        row.identifier = Some(v.clone());
    }
    if let Some(v) = &c.mfapi_scheme_code {
        row.mfapi_scheme_code = Some(v.clone());
    }
    if let Some(v) = c.asset_type {
        row.asset_type = v;
    }
    if let Some(v) = c.asset_class {
        row.asset_class = v;
    }
    if let Some(v) = &c.currency {
        row.currency.clone_from(v);
    }
    if let Some(v) = c.is_active {
        row.is_active = v;
    }
    if let Some(v) = &c.notes {
        row.notes = Some(v.clone());
    }
    r.update_asset(row)?;
    Ok(a)
}

/// Check a deposit's stored terms against its holding, as the holding is now: a fixed deposit
/// made a recurring one keeps terms that no longer fit (migration log item 9).
///
/// # Errors
/// `NotFound` for an unknown holding; `Invalid` when the terms do not fit.
pub fn check_stored_terms(r: &mut dyn Repos, id: i64) -> ServiceResult<()> {
    let asset = r.asset(id)?.ok_or_else(|| not_found("Asset", id))?;
    if !matches!(asset.asset_type, AssetType::Fd | AssetType::Rd) {
        return Ok(());
    }
    match r.deposit(id)? {
        Some(d) => check_terms(&asset, &d.row),
        None => Ok(()),
    }
}

/// Removing a holding closes it; its history stays.
///
/// # Errors
/// `NotFound` for an unknown holding.
pub fn close_asset(r: &mut dyn Repos, id: i64) -> ServiceResult<Stored<Asset>> {
    update_asset(
        r,
        id,
        &AssetChange {
            is_active: Some(false),
            ..AssetChange::default()
        },
    )
}

/// The kinds no statement brings, so the browser has forms for them.
const fn typed_in(kind: AssetType) -> bool {
    matches!(kind, AssetType::RealEstate | AssetType::Gold)
}

/// Deletes a holding typed in by mistake, with its entries. Any other is closed instead:
/// its history counts for tax.
///
/// # Errors
/// `NotFound` for an unknown holding, `Invalid` for a kind that statements bring.
pub fn delete_asset(r: &mut dyn Repos, id: i64) -> ServiceResult<()> {
    let a = r.asset(id)?.ok_or_else(|| not_found("Asset", id))?;
    if !typed_in(a.asset_type) {
        return Err(ServiceError::Invalid(
            "Only property and physical gold can be deleted. Undo the import instead.".into(),
        ));
    }
    Ok(r.delete_asset(id)?)
}

/// Marks property or gold closed once all of it is sold, and open again when a corrected
/// entry leaves some.
///
/// # Errors
/// `NotFound` for an unknown holding.
pub fn settle(r: &mut dyn Repos, id: i64) -> ServiceResult<()> {
    /// Less than this is what rounding leaves, not gold.
    const NOTHING: f64 = 1e-6;
    let mut a = r.asset(id)?.ok_or_else(|| not_found("Asset", id))?;
    if !typed_in(a.asset_type) {
        return Ok(());
    }
    let txns = r.txns_of_asset(id)?;
    let is_sale = |k: TxnType| {
        matches!(
            k,
            TxnType::Sell | TxnType::Redemption | TxnType::Withdrawal | TxnType::SwitchOut
        )
    };
    let sold = txns.iter().any(|t| is_sale(t.kind));
    let mut left = 0.0;
    for t in &txns {
        let units = t.units.unwrap_or(0.0).abs();
        left += if is_sale(t.kind) { -units } else { units };
    }
    // A property is sold whole.
    let open = !sold || (a.asset_type == AssetType::Gold && left > NOTHING);
    if a.is_active != open {
        a.row.is_active = open;
        r.update_asset(&a.row)?;
    }
    Ok(())
}

/// A goal a holding counts towards.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct GoalRef {
    pub id: i64,
    pub name: String,
}

/// A holding, and the goals it counts towards (none once it is closed).
///
/// # Errors
/// `NotFound` for an unknown holding.
pub fn asset_with_goals(
    r: &mut dyn Repos,
    id: i64,
) -> ServiceResult<(Stored<Asset>, Vec<GoalRef>)> {
    let a = r.asset(id)?.ok_or_else(|| not_found("Asset", id))?;
    let mut goals = Vec::new();
    if a.is_active {
        for alloc in r.allocations_of_asset(id)? {
            if let Some(g) = r.goal(alloc.goal_id)? {
                goals.push(GoalRef {
                    id: g.id,
                    name: g.name.clone(),
                });
            }
        }
    }
    Ok((a, goals))
}

/// # Errors
/// When the store cannot be read.
pub fn list_assets(r: &mut dyn Repos, filter: &AssetFilter) -> ServiceResult<Vec<Stored<Asset>>> {
    Ok(r.assets(filter)?)
}

// ── Transactions ─────────────────────────────────────────────────────────────

/// Page sizes the transactions list offers.
pub const PAGE_SIZES: [u32; 3] = [10, 25, 50];

/// Paise with the sign the kind implies: purchases negative, proceeds positive. Interest,
/// billing and bonuses keep the sign typed: corrections and TDS go either way.
pub fn signed_paise(kind: TxnType, rupees: f64) -> ServiceResult<Paise> {
    Ok(signed(kind, paise(rupees)?))
}

/// `amount` with the sign `kind` gives it: paid in negative, received positive.
fn signed(kind: TxnType, amount: Paise) -> Paise {
    if kind.is_money_in() {
        Paise(-amount.0.abs())
    } else if kind.is_money_out() {
        amount.abs()
    } else {
        amount
    }
}

/// The ID a typed transaction gets: the same row typed twice is refused.
pub fn txn_id_for(
    asset_id: i64,
    kind: TxnType,
    date: Date,
    amount: Paise,
    units: Option<f64>,
) -> String {
    // Python's `units or ''`: none, or 0, leaves the place empty.
    let units = units
        .filter(|u| *u != 0.0)
        .map_or_else(String::new, py_float_str);
    sha256_hex(&format!(
        "{asset_id}|{}|{date}|{}|{units}",
        kind.as_str(),
        amount.0
    ))
}

/// A transaction as typed in, in rupees.
#[derive(Clone, Debug, PartialEq)]
pub struct NewTxn {
    pub kind: TxnType,
    pub date: Date,
    pub units: Option<f64>,
    pub price_per_unit: Option<f64>,
    pub forex_rate: Option<f64>,
    pub amount_inr: f64,
    pub charges_inr: f64,
    pub txn_id: Option<String>,
    pub lot_id: Option<String>,
    pub notes: Option<String>,
}

/// Kinds that start a lot, which gets an ID of its own when none is given.
fn starts_lot(kind: TxnType) -> bool {
    matches!(
        kind,
        TxnType::Buy | TxnType::Sip | TxnType::Contribution | TxnType::Vest
    )
}

/// # Errors
/// `NotFound` for an unknown holding; `Conflict` for a transaction already there.
pub fn create_txn(r: &mut dyn Repos, asset_id: i64, t: &NewTxn) -> ServiceResult<Stored<Txn>> {
    day(t.date)?;
    if r.asset(asset_id)?.is_none() {
        return Err(not_found("Asset", asset_id));
    }
    let amount = signed_paise(t.kind, t.amount_inr)?;
    let charges = paise(t.charges_inr)?;
    let txn_id = t
        .txn_id
        .clone()
        // Python's `txn_id or ...`: an empty one is worked out too.
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| txn_id_for(asset_id, t.kind, t.date, amount, t.units));
    if r.txn_by_txn_id(&txn_id)?.is_some() {
        return Err(ServiceError::Duplicate(
            "This transaction is already there".into(),
        ));
    }
    let lot_id = t
        .lot_id
        .clone()
        .or_else(|| starts_lot(t.kind).then(|| uuid::Uuid::new_v4().to_string()));
    Ok(r.create_txn(&Txn {
        id: 0,
        txn_id,
        asset_id,
        kind: t.kind,
        date: t.date,
        units: t.units,
        price_per_unit: t.price_per_unit,
        forex_rate: t.forex_rate,
        amount,
        charges,
        lot_id,
        notes: t.notes.clone(),
    })?)
}

/// A page of a holding's transactions, newest first, and how many there are in all.
///
/// # Errors
/// `Invalid` for a page size other than 10, 25 or 50.
pub fn txns_page(
    r: &mut dyn Repos,
    asset_id: i64,
    page: u32,
    size: u32,
) -> ServiceResult<(Vec<Stored<Txn>>, i64)> {
    if page < 1 {
        return Err(ServiceError::Invalid("page counts from 1".into()));
    }
    if !PAGE_SIZES.contains(&size) {
        return Err(ServiceError::Invalid(
            "page_size must be one of [10, 25, 50]".into(),
        ));
    }
    let total = r.count_txns(asset_id)?;
    Ok((r.txns_page(asset_id, page, size)?, total))
}

/// What changes in a transaction; `None` keeps the stored value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TxnChange {
    pub kind: Option<TxnType>,
    pub date: Option<Date>,
    pub units: Option<f64>,
    pub price_per_unit: Option<f64>,
    pub forex_rate: Option<f64>,
    pub amount_inr: Option<f64>,
    pub charges_inr: Option<f64>,
    pub notes: Option<String>,
}

fn txn_of(r: &mut dyn Repos, asset_id: i64, id: i64) -> ServiceResult<Stored<Txn>> {
    r.txn(id)?
        .filter(|t| t.asset_id == asset_id)
        .ok_or_else(|| {
            ServiceError::NotFound(format!("Transaction {id} not found for asset {asset_id}"))
        })
}

/// # Errors
/// `NotFound` for a transaction not of this holding.
pub fn update_txn(
    r: &mut dyn Repos,
    asset_id: i64,
    id: i64,
    c: &TxnChange,
) -> ServiceResult<Stored<Txn>> {
    if let Some(d) = c.date {
        day(d)?;
    }
    let mut t = txn_of(r, asset_id, id)?;
    // Typed by hand: its ID is made from what it says, so it follows the change.
    let typed = t.txn_id == txn_id_for(asset_id, t.kind, t.date, t.amount, t.units);
    // The amount's sign follows the kind as sent, or else as stored; a new kind alone turns
    // the stored amount (owner's decision, migration log item 8; Python kept the old sign).
    if let Some(rupees) = c.amount_inr {
        t.row.amount = signed_paise(c.kind.unwrap_or(t.kind), rupees)?;
    } else if let Some(kind) = c.kind {
        t.row.amount = signed(kind, t.row.amount);
    }
    if let Some(rupees) = c.charges_inr {
        t.row.charges = paise(rupees)?;
    }
    let row = &mut t.row;
    if let Some(v) = c.kind {
        row.kind = v;
    }
    if let Some(v) = c.date {
        row.date = v;
    }
    if let Some(v) = c.units {
        row.units = Some(v);
    }
    if let Some(v) = c.price_per_unit {
        row.price_per_unit = Some(v);
    }
    if let Some(v) = c.forex_rate {
        row.forex_rate = Some(v);
    }
    if let Some(v) = &c.notes {
        row.notes = Some(v.clone());
    }
    if typed {
        let renamed = txn_id_for(asset_id, row.kind, row.date, row.amount, row.units);
        if renamed != row.txn_id {
            if r.txn_by_txn_id(&renamed)?.is_some() {
                return Err(ServiceError::Duplicate(
                    "This transaction is already there".into(),
                ));
            }
            row.txn_id = renamed;
        }
    }
    r.update_txn(row)?;
    Ok(t)
}

/// # Errors
/// `NotFound` for a transaction not of this holding.
pub fn delete_txn(r: &mut dyn Repos, asset_id: i64, id: i64) -> ServiceResult<()> {
    txn_of(r, asset_id, id)?;
    Ok(r.delete_txn(id)?)
}

// ── Valuations ───────────────────────────────────────────────────────────────

fn asset_exists(r: &mut dyn Repos, asset_id: i64) -> ServiceResult<()> {
    r.asset(asset_id)?
        .map(|_| ())
        .ok_or_else(|| not_found("Asset", asset_id))
}

/// # Errors
/// `NotFound` for an unknown holding.
pub fn valuations(r: &mut dyn Repos, asset_id: i64) -> ServiceResult<Vec<Stored<Valuation>>> {
    asset_exists(r, asset_id)?;
    Ok(r.valuations_of_asset(asset_id)?)
}

/// # Errors
/// `NotFound` for an unknown holding.
pub fn create_valuation(
    r: &mut dyn Repos,
    asset_id: i64,
    date: Date,
    value_inr: f64,
    source: &str,
    notes: Option<&str>,
) -> ServiceResult<Stored<Valuation>> {
    day(date)?;
    asset_exists(r, asset_id)?;
    Ok(r.create_valuation(&Valuation {
        id: 0,
        asset_id,
        date,
        value: paise(value_inr)?,
        source: source.to_owned(),
        notes: notes.map(str::to_owned),
    })?)
}

/// # Errors
/// `NotFound` for an unknown holding, or a valuation not of it.
pub fn delete_valuation(r: &mut dyn Repos, asset_id: i64, id: i64) -> ServiceResult<()> {
    asset_exists(r, asset_id)?;
    if r.valuation(id)?.is_none_or(|v| v.asset_id != asset_id) {
        return Err(not_found("Valuation", id));
    }
    Ok(r.delete_valuation(id)?)
}

// ── Deposit terms ────────────────────────────────────────────────────────────

/// A deposit's terms as typed in; for an RD, `principal_inr` is the monthly instalment.
#[derive(Clone, Debug, PartialEq)]
pub struct NewDeposit {
    pub bank: String,
    pub fd_type: DepositType,
    pub principal_inr: f64,
    pub interest_rate_pct: f64,
    pub compounding: Compounding,
    pub start_date: Date,
    pub maturity_date: Date,
    /// `None`: worked out from the terms.
    pub maturity_amount_inr: Option<f64>,
    pub is_matured: bool,
    pub tds_applicable: bool,
    pub notes: Option<String>,
}

/// What a deposit pays at maturity by its terms.
fn maturity_of(d: &Deposit) -> ServiceResult<Paise> {
    deposit_maturity(
        d.fd_type,
        d.principal,
        d.interest_rate_pct,
        d.compounding,
        d.start_date,
        d.maturity_date,
    )
    .map_err(|_| {
        ServiceError::Invalid(
            "These terms give no maturity amount: check the rate and dates.".into(),
        )
    })
}

/// Terms that can be a deposit's, on a deposit of the same kind (owner's decision, migration
/// log item 9; Python saved any).
fn check_terms(asset: &Asset, d: &Deposit) -> ServiceResult<()> {
    let kind = match asset.asset_type {
        AssetType::Fd => DepositType::Fd,
        AssetType::Rd => DepositType::Rd,
        other => {
            return Err(ServiceError::Invalid(format!(
                "Deposit terms are for fixed and recurring deposits, not {}.",
                other.as_str()
            )));
        }
    };
    let why = if d.fd_type != kind {
        format!(
            "This holding is an {}, so its terms are too.",
            kind.as_str()
        )
    } else if d.principal.0 <= 0 {
        "The principal must be more than zero.".to_owned()
    } else if !(d.interest_rate_pct > 0.0 && d.interest_rate_pct <= MOST_RATE_PCT) {
        format!("The interest rate must be more than 0% and at most {MOST_RATE_PCT}%.")
    } else if d.maturity_date <= d.start_date {
        "The maturity date must come after the start date.".to_owned()
    } else if d.maturity_amount.is_some_and(|m| m.0 <= 0) {
        "The maturity amount must be more than zero.".to_owned()
    } else {
        return Ok(());
    };
    Err(ServiceError::Invalid(why))
}

/// The highest yearly rate taken for a deposit.
const MOST_RATE_PCT: f64 = 100.0;

/// # Errors
/// `NotFound` for an unknown deposit.
pub fn deposit(r: &mut dyn Repos, asset_id: i64) -> ServiceResult<Stored<Deposit>> {
    asset_exists(r, asset_id)?;
    r.deposit(asset_id)?
        .ok_or_else(|| ServiceError::NotFound(format!("FD detail for asset {asset_id} not found")))
}

/// Adds a deposit's terms; a matured one closes its holding.
///
/// # Errors
/// `NotFound` for an unknown holding; `Conflict` when it has terms already.
pub fn create_deposit(
    r: &mut dyn Repos,
    asset_id: i64,
    d: &NewDeposit,
) -> ServiceResult<Stored<Deposit>> {
    day(d.start_date)?;
    day(d.maturity_date)?;
    let mut asset = r
        .asset(asset_id)?
        .ok_or_else(|| not_found("Asset", asset_id))?;
    if r.deposit(asset_id)?.is_some() {
        return Err(ServiceError::Duplicate(format!(
            "FD detail already exists for asset {asset_id}"
        )));
    }
    let mut row = Deposit {
        asset_id,
        bank: d.bank.clone(),
        fd_type: d.fd_type,
        principal: paise(d.principal_inr)?,
        interest_rate_pct: d.interest_rate_pct,
        compounding: d.compounding,
        start_date: d.start_date,
        maturity_date: d.maturity_date,
        maturity_amount: d.maturity_amount_inr.map(paise).transpose()?,
        is_matured: d.is_matured,
        tds_applicable: d.tds_applicable,
        notes: d.notes.clone(),
    };
    check_terms(
        &asset,
        &Deposit {
            maturity_amount: None,
            ..row.clone()
        },
    )?;
    if row.maturity_amount.is_none() {
        row.maturity_amount = Some(maturity_of(&row)?);
    }
    check_terms(&asset, &row)?;
    let stored = r.create_deposit(&row)?;
    if d.is_matured {
        asset.row.is_active = false;
        r.update_asset(&asset)?;
    }
    Ok(stored)
}

/// What changes in a deposit's terms; `None` keeps the stored value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DepositChange {
    pub bank: Option<String>,
    pub fd_type: Option<DepositType>,
    pub principal_inr: Option<f64>,
    pub interest_rate_pct: Option<f64>,
    pub compounding: Option<Compounding>,
    pub start_date: Option<Date>,
    pub maturity_date: Option<Date>,
    pub maturity_amount_inr: Option<f64>,
    pub is_matured: Option<bool>,
    pub tds_applicable: Option<bool>,
    pub notes: Option<String>,
}

/// Changes a deposit's terms. A change to what the maturity amount follows from works it
/// out again, unless one is sent; marking it matured closes the holding, and back.
///
/// # Errors
/// `NotFound` for an unknown holding or one without terms.
pub fn update_deposit(
    r: &mut dyn Repos,
    asset_id: i64,
    c: &DepositChange,
) -> ServiceResult<Stored<Deposit>> {
    for d in [c.start_date, c.maturity_date].into_iter().flatten() {
        day(d)?;
    }
    let mut asset = r
        .asset(asset_id)?
        .ok_or_else(|| not_found("Asset", asset_id))?;
    let mut d = r.deposit(asset_id)?.ok_or_else(|| {
        ServiceError::NotFound(format!("FD detail for asset {asset_id} not found"))
    })?;
    let row = &mut d.row;
    if let Some(v) = &c.bank {
        row.bank.clone_from(v);
    }
    if let Some(v) = c.fd_type {
        row.fd_type = v;
    }
    if let Some(v) = c.principal_inr {
        row.principal = paise(v)?;
    }
    if let Some(v) = c.interest_rate_pct {
        row.interest_rate_pct = v;
    }
    if let Some(v) = c.compounding {
        row.compounding = v;
    }
    if let Some(v) = c.start_date {
        row.start_date = v;
    }
    if let Some(v) = c.maturity_date {
        row.maturity_date = v;
    }
    if let Some(v) = c.maturity_amount_inr {
        row.maturity_amount = Some(paise(v)?);
    }
    if let Some(v) = c.is_matured {
        row.is_matured = v;
    }
    if let Some(v) = c.tds_applicable {
        row.tds_applicable = v;
    }
    if let Some(v) = &c.notes {
        row.notes = Some(v.clone());
    }
    let terms_changed = c.principal_inr.is_some()
        || c.interest_rate_pct.is_some()
        || c.compounding.is_some()
        || c.start_date.is_some()
        || c.maturity_date.is_some();
    if terms_changed && c.maturity_amount_inr.is_none() {
        check_terms(
            &asset,
            &Deposit {
                maturity_amount: None,
                ..row.clone()
            },
        )?;
        row.maturity_amount = Some(maturity_of(row)?);
    }
    check_terms(&asset, row)?;
    r.update_deposit(row)?;
    if let Some(matured) = c.is_matured {
        asset.row.is_active = !matured;
        r.update_asset(&asset)?;
    }
    Ok(d)
}

/// Marks deposits past their maturity date as matured, and closes their holdings. A
/// maturity amount already recorded (say, confirmed by the bank) is kept. How many changed.
///
/// # Errors
/// When the store refuses it.
pub fn mark_matured(r: &mut dyn Repos, today: Date) -> ServiceResult<usize> {
    let mut count = 0;
    for mut asset in r.unmatured_past_maturity(today)? {
        let Some(mut d) = r.deposit(asset.id)? else {
            continue;
        };
        if d.maturity_amount.is_none() {
            d.row.maturity_amount = Some(maturity_of(&d)?);
        }
        d.row.is_matured = true;
        r.update_deposit(&d)?;
        asset.row.is_active = false;
        r.update_asset(&asset)?;
        count += 1;
    }
    Ok(count)
}
