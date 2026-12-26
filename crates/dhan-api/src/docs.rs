//! The API's description: the `OpenAPI` document at `/openapi.json`, browsable at `/docs`.

use axum::Router;
use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Dhanboard",
        description = "Personal, local-first portfolio tracker"
    ),
    paths(crate::routes::health, crate::routes::meta::meta),
    components(schemas(crate::routes::meta::Meta))
)]
struct ApiDoc;

pub(crate) fn router() -> Router {
    Router::new().merge(SwaggerUi::new("/docs").url("/openapi.json", ApiDoc::openapi()))
}
