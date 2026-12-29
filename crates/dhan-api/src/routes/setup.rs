//! The first-time setup: what each person owns, and what is still missing.

use dhan_domain::AssetType;
use dhan_ports::{Store, TrialCopy};
use dhan_services::setup::{self, Change, Owned, SetupState};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::{Answer, Shared, run};
use crate::ApiError;
use crate::extract::Body;

/// A kind of holding a member has.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct OwnedView {
    member_id: i64,
    /// `MF`, `STOCK_IN`, `NPS`, `EPF`, `PPF`, `FD` or `STOCK_US`.
    kind: &'static str,
}

impl From<&Owned> for OwnedView {
    fn from(o: &Owned) -> OwnedView {
        OwnedView {
            member_id: o.member_id,
            kind: o.kind.as_str(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct SetupView {
    owned: Vec<OwnedView>,
    /// Ticked, with no holding of that kind yet.
    missing: Vec<OwnedView>,
    /// Figures that may be wrong were accepted.
    accepted: bool,
    /// Something is known to be missing, so gains and tax may be wrong.
    incomplete: bool,
    /// Whether to say so on every screen.
    banner: bool,
}

impl From<SetupState> for SetupView {
    fn from(s: SetupState) -> SetupView {
        SetupView {
            owned: s.owned.iter().map(OwnedView::from).collect(),
            missing: s.missing.iter().map(OwnedView::from).collect(),
            accepted: s.accepted,
            incomplete: s.incomplete,
            banner: s.banner,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct Tick {
    member_id: i64,
    kind: String,
    /// Whether they have it.
    on: bool,
}

/// What to change; anything left out stays.
#[derive(Debug, Deserialize, ToSchema)]
pub(crate) struct SetupChange {
    tick: Option<Tick>,
    skipped: Option<bool>,
    accepted: Option<bool>,
}

#[utoipa::path(get, path = "/api/setup", tag = "app", responses((status = 200, body = SetupView)))]
pub(crate) async fn page<S: Store + TrialCopy + 'static>(app: Shared<S>) -> Answer<SetupView> {
    let state = run(app.0, |app| app.store.read(|r| setup::state(r))).await?;
    Ok(axum::Json(state.into()))
}

#[utoipa::path(put, path = "/api/setup", tag = "app", request_body = SetupChange,
    responses((status = 200, body = SetupView), (status = 404, description = "No such member"), (status = 422)))]
pub(crate) async fn change<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Body(c): Body<SetupChange>,
) -> Answer<SetupView> {
    let tick = c
        .tick
        .map(|t| {
            let kind: AssetType = t
                .kind
                .parse()
                .map_err(|_| ApiError::invalid("body.tick.kind: not a kind of holding"))?;
            let owned = Owned {
                member_id: t.member_id,
                kind,
            };
            Ok::<_, ApiError>((owned, t.on))
        })
        .transpose()?;
    let change = Change {
        tick,
        skipped: c.skipped,
        accepted: c.accepted,
    };
    let state = run(app.0, move |app| {
        app.store.write(|r| setup::change(r, &change))
    })
    .await?;
    Ok(axum::Json(state.into()))
}
