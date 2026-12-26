//! What a commit does to each holding it touched, by kind of holding. Ported from
//! `app/services/imports/post_processors/`.

use dhan_domain::{Asset, AssetType, DepositType, Paise, py_sum};
use dhan_importers::ImportResult;
use dhan_ports::{CasSnapshot, Deposit, RepoResult, Repos, Stored, Valuation};
use jiff::civil::Date;

use super::statements::deposit_differences;
use crate::corp_actions::CorpActions;

fn paise(rupees: f64) -> Paise {
    // Statement figures are bounded by the importers; an absurd one is stored as 0 rather
    // than failing the commit.
    Paise::from_rupees_f64(rupees).unwrap_or(Paise(0))
}

/// Runs the processor for the holding's kind; the holding is read fresh.
///
/// # Errors
/// When the store refuses a write.
pub(super) fn process(
    r: &mut dyn Repos,
    asset_id: i64,
    result: &ImportResult,
    corp: &CorpActions<'_>,
    today: Date,
) -> RepoResult<()> {
    let Some(mut asset) = r.asset(asset_id)? else {
        return Ok(());
    };
    match asset.asset_type {
        AssetType::StockIn | AssetType::StockUs | AssetType::Rsu => stock(r, &mut asset, corp),
        AssetType::Mf => fund(r, &mut asset, result),
        AssetType::Ppf => ppf(r, &asset, result),
        AssetType::Epf => {
            // An EPF holding is never closed by an import.
            if !asset.is_active {
                asset.row.is_active = true;
                r.update_asset(&asset)?;
            }
            Ok(())
        }
        AssetType::Fd => deposit(r, &mut asset, result, today),
        _ => Ok(()),
    }
}

/// A share sold in full is closed; then its corporate actions are applied. A failure of
/// those does not fail the import, as in Python.
fn stock(r: &mut dyn Repos, asset: &mut Stored<Asset>, corp: &CorpActions<'_>) -> RepoResult<()> {
    let mut net = 0.0;
    for t in r.txns_of_asset(asset.id)? {
        let units = t.units.unwrap_or(0.0);
        if t.kind.adds_stock_units() {
            net += units;
        } else if t.kind.removes_stock_units() {
            net -= units;
        }
    }
    if net <= 0.0 {
        asset.row.is_active = false;
        r.update_asset(asset)?;
    }
    match corp.process_asset(r, asset) {
        // Python logs a failure here and goes on with the import.
        Ok(_) | Err(crate::corp_actions::CorpError::BadNotice(_)) => Ok(()),
        Err(crate::corp_actions::CorpError::Store(e)) => Err(e),
    }
}

/// A fund's closing balance from the statement, and whether it is still held. A fund in two
/// folios is closed only when both are empty.
fn fund(r: &mut dyn Repos, asset: &mut Stored<Asset>, result: &ImportResult) -> RepoResult<()> {
    let sections: Vec<_> = result
        .snapshots
        .iter()
        .filter(|s| {
            asset.identifier.as_deref() == Some(s.isin.as_str()) || s.asset_name == asset.name
        })
        .collect();
    // Python's max: the first of the latest.
    let Some(latest) = sections
        .iter()
        .copied()
        .reduce(|a, b| if b.date > a.date { b } else { a })
    else {
        return Ok(());
    };
    let closing = py_sum(sections.iter().map(|s| s.closing_units).collect::<Vec<_>>());
    let previous = r.latest_cas_snapshot(asset.id, None)?;
    if previous.as_ref().is_some_and(|p| latest.date < p.date) {
        return Ok(()); // an older statement says nothing about today
    }
    let active = closing > 0.0;
    if asset.is_active != active {
        asset.row.is_active = active;
        r.update_asset(asset)?;
    }
    if previous
        .as_ref()
        .is_some_and(|p| latest.date == p.date && (p.closing_units - closing).abs() < 0.0005)
    {
        return Ok(()); // the same balance is on record
    }
    r.create_cas_snapshot(&CasSnapshot {
        id: 0,
        asset_id: asset.id,
        date: latest.date,
        closing_units: closing,
        nav_price: paise(latest.nav_price_inr),
        market_value: paise(py_sum(
            sections
                .iter()
                .map(|s| s.market_value_inr)
                .collect::<Vec<_>>(),
        )),
        total_cost: paise(py_sum(
            sections
                .iter()
                .map(|s| s.total_cost_inr)
                .collect::<Vec<_>>(),
        )),
    })?;
    Ok(())
}

/// The statement's closing balance, unless the same one is on record.
fn ppf(r: &mut dyn Repos, asset: &Stored<Asset>, result: &ImportResult) -> RepoResult<()> {
    let (Some(value), Some(day)) = (result.closing_valuation_inr, result.closing_valuation_date)
    else {
        return Ok(());
    };
    let value = paise(value);
    if r.valuations_of_asset(asset.id)?
        .iter()
        .any(|v| v.date == day && v.value == value)
    {
        return Ok(());
    }
    r.create_valuation(&Valuation {
        id: 0,
        asset_id: asset.id,
        date: day,
        value,
        source: result
            .closing_valuation_source
            .clone()
            .unwrap_or_else(|| "import".into()),
        notes: result.closing_valuation_notes.clone(),
    })?;
    Ok(())
}

/// Stores the terms of an FD advice, or corrects the stored ones to match the bank.
fn deposit(
    r: &mut dyn Repos,
    asset: &mut Stored<Asset>,
    result: &ImportResult,
    today: Date,
) -> RepoResult<()> {
    let Some(d) = &result.deposit else {
        return Ok(());
    };
    let matured = d.maturity_date <= today;
    let Some(mut fd) = r.deposit(asset.id)? else {
        r.create_deposit(&Deposit {
            asset_id: asset.id,
            bank: d.bank.clone(),
            fd_type: DepositType::Fd,
            principal: paise(d.principal_inr),
            interest_rate_pct: d.rate_pct,
            compounding: d.compounding,
            start_date: d.start_date,
            maturity_date: d.maturity_date,
            maturity_amount: Some(paise(d.maturity_inr)),
            is_matured: matured,
            tds_applicable: true,
            notes: None,
        })?;
        asset.row.is_active = !matured;
        r.update_asset(asset)?;
        return Ok(());
    };
    if asset.identifier.as_deref().is_none_or(str::is_empty) {
        // Tells it apart from an equal deposit made the same day.
        asset.row.identifier = Some(d.identifier());
        r.update_asset(asset)?;
    }
    if !deposit_differences(&fd, d).is_empty() {
        // Closed only because the wrong date passed; one closed before its date was closed
        // by hand.
        if fd.is_matured && fd.maturity_date <= today {
            fd.row.is_matured = matured;
            asset.row.is_active = !matured;
            r.update_asset(asset)?;
        }
        fd.row.interest_rate_pct = d.rate_pct;
        fd.row.maturity_date = d.maturity_date;
        fd.row.maturity_amount = Some(paise(d.maturity_inr));
        r.update_deposit(&fd)?;
    }
    Ok(())
}
