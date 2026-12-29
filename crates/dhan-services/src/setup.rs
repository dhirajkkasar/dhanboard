//! The first-time setup: what each person said they own, and what of it is not here yet.
//! Whether something is in is read from the holdings, so nobody marks it as done.

use dhan_domain::AssetType;
use dhan_ports::{Repos, SetupChoices};
use serde::Serialize;

use crate::error::{ServiceError, ServiceResult};

/// The kinds that come in from past statements, in the order asked.
pub const KINDS: [AssetType; 7] = [
    AssetType::Mf,
    AssetType::StockIn,
    AssetType::Nps,
    AssetType::Epf,
    AssetType::Ppf,
    AssetType::Fd,
    AssetType::StockUs,
];

/// A kind of holding a member has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Owned {
    pub member_id: i64,
    pub kind: AssetType,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SetupState {
    pub owned: Vec<Owned>,
    /// Ticked, with no holding of that kind yet.
    pub missing: Vec<Owned>,
    pub accepted: bool,
    /// Something is known to be missing, so gains and tax may be wrong.
    pub incomplete: bool,
    /// Whether to say so on every screen: not once the risk is accepted.
    pub banner: bool,
}

/// What to change; the rest stays.
#[derive(Clone, Copy, Debug, Default)]
pub struct Change {
    /// A kind a member has (`true`) or does not have.
    pub tick: Option<(Owned, bool)>,
    pub skipped: Option<bool>,
    pub accepted: Option<bool>,
}

/// # Errors
/// When the store cannot be read.
pub fn state(r: &mut dyn Repos) -> ServiceResult<SetupState> {
    let choices = r.setup_choices()?;
    if choices == SetupChoices::default() {
        return Ok(shown(&choices, |_| true, true));
    }
    let p = r.portfolio()?;
    let has = |o: &Owned| {
        p.holdings(None, Some(&[o.member_id]))
            .iter()
            .any(|a| same(o.kind, a.asset_type))
    };
    let any = !p.holdings(None, None).is_empty();
    Ok(shown(&choices, has, any))
}

/// US shares from an employer are kept as a kind of their own.
fn same(ticked: AssetType, held: AssetType) -> bool {
    ticked == held || (ticked == AssetType::StockUs && held == AssetType::Rsu)
}

fn shown(choices: &SetupChoices, has: impl Fn(&Owned) -> bool, any: bool) -> SetupState {
    let owned: Vec<Owned> = choices
        .owned
        .iter()
        .map(|&(member_id, kind)| Owned { member_id, kind })
        .collect();
    let missing: Vec<Owned> = owned.iter().filter(|o| !has(o)).copied().collect();
    // Skipped before anything was ticked: what is missing is not known, only that it is.
    let incomplete = !missing.is_empty() || (choices.skipped && owned.is_empty() && !any);
    SetupState {
        owned,
        missing,
        accepted: choices.accepted,
        incomplete,
        banner: incomplete && !choices.accepted,
    }
}

/// # Errors
/// `NotFound` for an unknown member, `Invalid` for a kind no statement brings in.
pub fn change(r: &mut dyn Repos, change: &Change) -> ServiceResult<SetupState> {
    let mut choices = r.setup_choices()?;
    if let Some((o, on)) = change.tick {
        if r.member(o.member_id)?.is_none() {
            return Err(ServiceError::NotFound("That person is not here.".into()));
        }
        if !KINDS.contains(&o.kind) {
            return Err(ServiceError::Invalid(
                "This kind of holding does not come from a statement.".into(),
            ));
        }
        let before = choices.owned.len();
        choices.owned.retain(|k| *k != (o.member_id, o.kind));
        if on {
            choices.owned.push((o.member_id, o.kind));
            // A new gap was not part of the risk accepted before.
            if choices.owned.len() > before {
                choices.accepted = false;
            }
        }
    }
    choices.skipped = change.skipped.unwrap_or(choices.skipped);
    choices.accepted = change.accepted.unwrap_or(choices.accepted);
    r.save_setup_choices(&choices)?;
    state(r)
}
