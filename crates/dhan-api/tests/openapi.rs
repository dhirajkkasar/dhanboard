//! The web app's API types are generated from `web/src/api/openapi.json`; this keeps that
//! file the server's own description. After changing a route, run
//! `UPDATE_OPENAPI=1 cargo test -p dhan-api --test openapi`, then `npm run api:types` in web/.

use std::path::PathBuf;

#[test]
fn the_web_app_has_the_servers_api_description() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/src/api/openapi.json");
    let now = dhan_api::openapi_json();
    if std::env::var_os("UPDATE_OPENAPI").is_some() {
        std::fs::write(&path, &now).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        kept == now,
        "web/src/api/openapi.json is out of date: run UPDATE_OPENAPI=1 cargo test -p dhan-api --test openapi, then npm run api:types in web/"
    );
}
