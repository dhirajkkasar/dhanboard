//! The API's description: the `OpenAPI` document at `/openapi.json`, browsable at `/docs`.

use axum::Router;
use utoipa::OpenApi;
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa_swagger_ui::SwaggerUi;

use crate::routes::{
    assets, backup, events, family, goals, imports, inbox, itr, login, market, members, meta,
    portfolio, setup, snapshots, tax,
};

#[derive(OpenApi)]
#[openapi(
    info(title = "Dhanboard", description = "Personal, local-first portfolio tracker. Every route under /api asks for the token from API_TOKEN, as `Authorization: Bearer <token>` or `X-API-Token`. Errors answer {\"error\": {\"code\", \"message\"}}."),
    paths(
        crate::routes::health, meta::meta, backup::status, backup::back_up, backup::sign_in, login::status, login::change,
        members::list, members::create,
        assets::list, assets::create, assets::get, assets::update, assets::close,
        assets::txns, assets::add_txn, assets::change_txn, assets::delete_txn,
        assets::add_valuation, assets::delete_valuation,
        goals::list, goals::get, goals::create, goals::update, goals::delete, goals::share_out,
        family::list, family::create, family::update, family::delete, family::loans,
        snapshots::list, snapshots::take,
        portfolio::page, portfolio::holdings, portfolio::lots, portfolio::targets, portfolio::benchmark,
        portfolio::retirement,
        market::refresh, market::corp_actions, events::events,
        tax::page, tax::income, tax::add_payment, tax::delete_payment,
        setup::page, setup::change,
        imports::preview, imports::preview_file, imports::commit, imports::batches, imports::undo,
        inbox::page, inbox::settings, inbox::test, inbox::check, inbox::summary_email, inbox::file, inbox::later,
        itr::list, itr::create, itr::get, itr::input, itr::document, itr::foreign_values,
        itr::settle, itr::revise, itr::assemble, itr::generate, itr::file,
    ),
    modifiers(&Token),
    security(("bearer" = []), ("header" = []))
)]
struct ApiDoc;

struct Token;

impl utoipa::Modify for Token {
    fn modify(&self, api: &mut utoipa::openapi::OpenApi) {
        let components = api.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
        );
        components.add_security_scheme(
            "header",
            SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::new("X-API-Token"))),
        );
    }
}

pub(crate) fn router() -> Router {
    Router::new().merge(SwaggerUi::new("/docs").url("/openapi.json", ApiDoc::openapi()))
}

/// The `OpenAPI` document, as the web app's types are generated from it.
///
/// # Panics
/// Never: the document is built from types that always serialize.
#[must_use]
pub fn openapi_json() -> String {
    let mut text = ApiDoc::openapi()
        .to_pretty_json()
        .expect("the API description serializes");
    text.push('\n');
    text
}
