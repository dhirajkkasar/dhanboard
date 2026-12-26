//! The household's members.

use dhan_ports::{Store, TrialCopy};
use dhan_services::records;
use serde::Deserialize;
use utoipa::ToSchema;

use super::{Answer, Made, Shared, made, run};
use crate::extract::Body;
use crate::views::MemberView;

#[utoipa::path(get, path = "/api/members", tag = "records",
    responses((status = 200, body = Vec<MemberView>)))]
pub(crate) async fn list<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
) -> Answer<Vec<MemberView>> {
    let members = run(app.0, |app| Ok(app.store.read(|r| r.members())?)).await?;
    Ok(axum::Json(members.iter().map(MemberView::from).collect()))
}

#[derive(Deserialize, ToSchema)]
pub(crate) struct NewMember {
    pan: String,
    name: String,
}

impl std::fmt::Debug for NewMember {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the PAN, should a body ever be logged.
        f.debug_struct("NewMember").finish_non_exhaustive()
    }
}

#[utoipa::path(post, path = "/api/members", tag = "records", request_body = NewMember,
    responses((status = 201, body = MemberView), (status = 409, description = "The PAN is there already")))]
pub(crate) async fn create<S: Store + TrialCopy + 'static>(
    app: Shared<S>,
    Body(m): Body<NewMember>,
) -> Made<MemberView> {
    let member = run(app.0, move |app| {
        app.store
            .write(|r| records::create_member(r, &m.pan, &m.name))
    })
    .await?;
    Ok(made(MemberView::from(&member)))
}
