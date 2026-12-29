//! Request parts read as the routes need them, every refusal in the API's error shape: the
//! body as JSON naming the field that is wrong but never its value, IDs in the path, query
//! parameters, and Python's way of reading a yes or no.

use axum::body::Bytes;
use axum::extract::{FromRequest, FromRequestParts, Path, Query, Request};
use axum::http::header;
use axum::http::request::Parts;
use serde::Deserialize;
use serde::de::{DeserializeOwned, Deserializer, Error as _};

use crate::ApiError;

/// A JSON body.
#[derive(Debug)]
pub(crate) struct Body<T>(pub T);

/// Where in the body serde stopped, as Python's `loc` names it: `body.deposit.bank`.
fn location(path: &serde_path_to_error::Path) -> String {
    let mut out = String::from("body");
    for segment in path {
        use serde_path_to_error::Segment;
        match segment {
            Segment::Seq { index } => {
                out.push('.');
                out.push_str(&index.to_string());
            }
            // A field of ours; a key the client chose (an unknown field, a card's own
            // fields) can be anything, so the path stops there.
            Segment::Map { key } | Segment::Enum { variant: key } => {
                let ours = !key.is_empty()
                    && key.len() <= 40
                    && key
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
                if !ours {
                    break;
                }
                out.push('.');
                out.push_str(key);
            }
            Segment::Unknown => {}
        }
    }
    out
}

/// What was wrong, in fixed words: serde's own message quotes the value.
fn reason(e: &serde_json::Error) -> &'static str {
    let text = e.to_string();
    if e.is_syntax() || e.is_eof() {
        "not valid JSON"
    } else if text.starts_with("missing field") {
        "Field required"
    } else if text.starts_with("unknown variant") {
        "not one of the values allowed"
    } else {
        "missing or of the wrong type"
    }
}

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Body<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        // As FastAPI: JSON, a JSON type such as `application/merge-patch+json`, or no type.
        let json = match request.headers().get(header::CONTENT_TYPE) {
            None => true,
            Some(v) => v.to_str().is_ok_and(|v| {
                let v = v
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                v == "application/json" || (v.starts_with("application/") && v.ends_with("+json"))
            }),
        };
        if !json {
            return Err(ApiError::invalid(
                "body: send JSON, with the header Content-Type: application/json",
            ));
        }
        let bytes = Bytes::from_request(request, state).await.map_err(|e| {
            if e.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE {
                ApiError::new(e.status(), "TOO_LARGE", "The request is too large.")
            } else {
                ApiError::invalid("body: cannot be read")
            }
        })?;
        let mut de = serde_json::Deserializer::from_slice(&bytes);
        let value = serde_path_to_error::deserialize(&mut de).map_err(|e| {
            if e.inner().is_syntax() || e.inner().is_eof() {
                return ApiError::invalid("body: not valid JSON");
            }
            let mut at = location(e.path());
            // A missing field is named by serde, not by the path: `missing field `name``. A
            // field's name is ours, never a value sent.
            if let Some(name) = e
                .inner()
                .to_string()
                .strip_prefix("missing field `")
                .and_then(|rest| rest.split('`').next())
            {
                at.push('.');
                at.push_str(name);
            }
            ApiError::invalid(format!("{at}: {}", reason(e.inner())))
        })?;
        de.end()
            .map_err(|_| ApiError::invalid("body: not valid JSON"))?;
        Ok(Body(value))
    }
}

/// Values in the path.
#[derive(Debug)]
pub(crate) struct Ids<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned + Send> FromRequestParts<S> for Ids<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        Path::<T>::from_request_parts(parts, state)
            .await
            .map(|Path(v)| Ids(v))
            .map_err(ApiError::from)
    }
}

/// Query parameters.
#[derive(Debug)]
pub(crate) struct Params<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned + Send> FromRequestParts<S> for Params<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        Query::<T>::from_request_parts(parts, state)
            .await
            .map(|Query(v)| Params(v))
            .map_err(ApiError::from)
    }
}

/// A yes or no in a query, read as Python's `FastAPI` reads one.
pub(crate) fn py_bool<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let text = String::deserialize(d)?;
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" | "t" | "y" => Ok(true),
        "0" | "false" | "off" | "no" | "f" | "n" => Ok(false),
        _ => Err(D::Error::custom("not a yes or no")),
    }
}

/// `?confirm=true`: the risk of typing this in was shown and accepted.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Confirm {
    #[serde(default, deserialize_with = "py_bool")]
    pub confirm: bool,
}

/// For a transaction: also `?settle=true`, to close property or gold once all of it is sold
/// and open it again when some is left.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Settle {
    #[serde(default, deserialize_with = "py_bool")]
    pub confirm: bool,
    #[serde(default, deserialize_with = "py_bool")]
    pub settle: bool,
}

/// For a holding: also `?delete=true`, to delete one typed in by mistake, not close it.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct Remove {
    #[serde(default, deserialize_with = "py_bool")]
    pub confirm: bool,
    #[serde(default, deserialize_with = "py_bool")]
    pub delete: bool,
}

/// The most member IDs a filter takes.
const MAX_MEMBERS: usize = 100;

/// Comma-separated member IDs, as the Python app takes them; none given is everyone.
///
/// # Errors
/// An ID that is not a number.
pub(crate) fn member_ids(text: Option<&str>) -> Result<Option<Vec<i64>>, ApiError> {
    let Some(text) = text.filter(|t| !t.trim().is_empty()) else {
        return Ok(None);
    };
    text.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| {
            t.parse::<i64>()
                .map_err(|_| ApiError::invalid("query.member_ids: IDs separated by commas"))
        })
        .collect::<Result<Vec<_>, _>>()
        .and_then(|mut ids| {
            ids.sort_unstable();
            ids.dedup();
            if ids.len() > MAX_MEMBERS {
                return Err(ApiError::invalid("query.member_ids: at most 100 IDs"));
            }
            Ok(Some(ids))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_ids_as_python_reads_them() {
        assert_eq!(member_ids(None).unwrap(), None);
        assert_eq!(member_ids(Some("")).unwrap(), None);
        assert_eq!(
            member_ids(Some(" 3, 2,,3, 1 ")).unwrap(),
            Some(vec![1, 2, 3])
        );
        let many: Vec<String> = (0..101).map(|i| i.to_string()).collect();
        assert!(member_ids(Some(&many.join(","))).is_err());
        assert!(member_ids(Some("1,x")).is_err());
    }
}
