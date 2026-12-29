//! Errors as Python's app answers them: `{"error": {"code": ..., "message": ...}}` with the
//! status of its error class.

use axum::Json;
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use dhan_services::ServiceError;
use serde_json::json;

/// An answer that is not a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

/// The message for a failure whose details stay in the log: they can hold personal data.
const INTERNAL: &str = "Something went wrong and nothing was changed. Try again; if it keeps happening, look at the server's log.";

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> ApiError {
        ApiError {
            status,
            code,
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> ApiError {
        ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "VALIDATION_ERROR",
            message,
        )
    }

    pub fn not_found(message: impl Into<String>) -> ApiError {
        ApiError::new(StatusCode::NOT_FOUND, "NOT_FOUND", message)
    }

    pub fn internal() -> ApiError {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "INTERNAL_ERROR",
            INTERNAL,
        )
    }
}

impl From<ServiceError> for ApiError {
    fn from(e: ServiceError) -> ApiError {
        use StatusCode as S;
        match e {
            ServiceError::NotFound(m) => ApiError::new(S::NOT_FOUND, "NOT_FOUND", m),
            ServiceError::Invalid(m) => ApiError::invalid(m),
            // As Python: 400. Its message names what was sent, so a fixed one.
            ServiceError::UnknownImporter(_) => ApiError::new(
                S::BAD_REQUEST,
                "UNKNOWN_IMPORTER",
                "There is no importer for that source and format.",
            ),
            ServiceError::Duplicate(m) => ApiError::new(S::CONFLICT, "DUPLICATE", m),
            ServiceError::Conflict(m) => ApiError::new(S::CONFLICT, "CONFLICT", m),
            ServiceError::Forbidden(m) => ApiError::new(S::FORBIDDEN, "NOT_ALLOWED", m),
            ServiceError::NeedsConfirmation(m) => {
                ApiError::new(S::CONFLICT, "CONFIRMATION_NEEDED", m)
            }
            ServiceError::PasswordNeeded(m) => ApiError::new(S::CONFLICT, "PASSWORD_NEEDED", m),
            ServiceError::ShareNeeded(m) => ApiError::new(S::CONFLICT, "SHARE_NEEDED", m),
            ServiceError::BackupFailed(m) => {
                ApiError::new(S::INTERNAL_SERVER_ERROR, "BACKUP_FAILED", m)
            }
            ServiceError::Unworkable(m) => ApiError::new(S::UNPROCESSABLE_ENTITY, "UNWORKABLE", m),
            ServiceError::Failed(m) => ApiError::new(S::INTERNAL_SERVER_ERROR, "FAILED", m),
            ServiceError::MailboxUnavailable(m) => {
                ApiError::new(S::BAD_GATEWAY, "MAILBOX_UNAVAILABLE", m)
            }
            ServiceError::SecretStoreUnavailable(m) => {
                ApiError::new(S::SERVICE_UNAVAILABLE, "SECRET_STORE_UNAVAILABLE", m)
            }
            // A row that would repeat a unique key: the message names tables, so it stays in
            // the log.
            ServiceError::Store(dhan_ports::RepoError::Conflict(m)) => {
                tracing::warn!(detail = %m, "store conflict");
                ApiError::new(S::CONFLICT, "DUPLICATE", "This is already there.")
            }
            ServiceError::Store(e) => {
                tracing::error!(error = %e, "store error");
                ApiError::internal()
            }
        }
    }
}

// Rejections name what was wrong in fixed words: axum's and serde's own messages quote the
// value sent, which can be a PAN or an account number.

impl From<JsonRejection> for ApiError {
    fn from(e: JsonRejection) -> ApiError {
        match e {
            JsonRejection::MissingJsonContentType(_) => {
                ApiError::invalid("body: send JSON, with the header Content-Type: application/json")
            }
            JsonRejection::JsonSyntaxError(_) => ApiError::invalid("body: not valid JSON"),
            JsonRejection::JsonDataError(_) => {
                ApiError::invalid("body: a field is missing or has the wrong type")
            }
            _ => ApiError::invalid("body: cannot be read"),
        }
    }
}

impl From<PathRejection> for ApiError {
    fn from(_: PathRejection) -> ApiError {
        ApiError::invalid("path: an ID in the address is not a number")
    }
}

impl From<QueryRejection> for ApiError {
    fn from(_: QueryRejection) -> ApiError {
        ApiError::invalid("query: a parameter is missing or has the wrong type")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if self.status.is_server_error() {
            tracing::warn!(code = self.code, "request failed");
        }
        let body = json!({"error": {"code": self.code, "message": self.message}});
        (self.status, Json(body)).into_response()
    }
}

/// Runs a service off the async threads: the store blocks.
///
/// # Errors
/// What the service answers, or an internal error if it panicked.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ServiceError> + Send + 'static,
) -> Result<T, ApiError> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result.map_err(ApiError::from),
        Err(e) => {
            // The panic's own message may hold what the request carried: never logged.
            tracing::error!(
                panicked = e.is_panic(),
                "a request's work stopped unexpectedly"
            );
            Err(ApiError::internal())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_errors_keep_pythons_codes() {
        let cases = [
            (ServiceError::NotFound("x".into()), 404, "NOT_FOUND"),
            (ServiceError::Invalid("x".into()), 422, "VALIDATION_ERROR"),
            (ServiceError::Conflict("x".into()), 409, "CONFLICT"),
            (ServiceError::Forbidden("x".into()), 403, "NOT_ALLOWED"),
            (
                ServiceError::NeedsConfirmation("x".into()),
                409,
                "CONFIRMATION_NEEDED",
            ),
        ];
        for (error, status, code) in cases {
            let e = ApiError::from(error);
            assert_eq!(
                (e.status.as_u16(), e.code, e.message.as_str()),
                (status, code, "x")
            );
        }
    }

    #[test]
    fn store_details_stay_in_the_log() {
        use dhan_ports::RepoError;
        let e = ApiError::from(ServiceError::Store(RepoError::Conflict(
            "members.pan".into(),
        )));
        assert_eq!((e.status.as_u16(), e.code), (409, "DUPLICATE"));
        assert!(!e.message.contains("members"));
        let e = ApiError::from(ServiceError::Store(RepoError::Storage("disk I/O".into())));
        assert_eq!(e, ApiError::internal());
    }

    #[tokio::test]
    async fn work_that_panics_is_an_internal_error_without_details() {
        let e = blocking::<()>(|| panic!("PAN ABCPE1234F"))
            .await
            .unwrap_err();
        assert_eq!(e, ApiError::internal());
        assert!(!e.message.contains("ABCPE"));
        assert_eq!(blocking(|| Ok(7)).await, Ok(7));
    }
}
