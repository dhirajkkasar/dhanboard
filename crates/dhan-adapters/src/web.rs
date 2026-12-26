//! The pages the app reads from outside: prices, NAVs, rates and corporate actions. Only
//! the hosts listed here are reached, over HTTPS, and an answer is read up to a limit.

use std::time::Duration;

use dhan_ports::{Web, WebRequest, WebResponse};

/// The sites the app reads from.
pub const HOSTS: &[&str] = &[
    "api.mfapi.in",
    "query1.finance.yahoo.com",
    "query2.finance.yahoo.com",
    "www.nseindia.com",
    "nseindia.in",
    "www.nseindia.in",
    "www.goodreturns.in",
    "npsnav.in",
    "raw.githubusercontent.com",
];

/// The largest answer read: a rate sheet or a page is far smaller.
pub const MAX_BODY: u64 = 8 << 20;

/// The most redirects followed; each is checked against [`HOSTS`] again.
const MAX_HOPS: usize = 3;

/// Reads pages. NSE's sites keep the cookies they set (NSE answers only with the cookies its
/// home page gives); every other site gets none, so that one site's cookies never reach
/// another and lookups cannot be linked by a cookie.
#[derive(Debug)]
pub struct HttpWeb {
    nse: ureq::Agent,
    plain: ureq::Agent,
}

impl Default for HttpWeb {
    fn default() -> HttpWeb {
        HttpWeb::new()
    }
}

/// The host of an `https://` address, if it is one of [`HOSTS`].
pub fn allowed_host(url: &str) -> Option<&'static str> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    // No user, no port: a plain host name.
    if host.contains(['@', ':', '\\']) {
        return None;
    }
    HOSTS.iter().copied().find(|h| h.eq_ignore_ascii_case(host))
}

fn keeps_cookies(host: &str) -> bool {
    host.ends_with("nseindia.com") || host.ends_with("nseindia.in")
}

/// Where a redirect points, as a full address: absolute, from the root, or beside the page.
fn redirect_target(from: &str, location: &str) -> Option<String> {
    let location = location.trim();
    if location.contains("://") {
        return Some(location.to_owned());
    }
    if let Some(rest) = location.strip_prefix("//") {
        return Some(format!("https://{rest}"));
    }
    let rest = from.strip_prefix("https://")?;
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let origin = &from[..8 + host_end];
    if location.starts_with('/') {
        return Some(format!("{origin}{location}"));
    }
    let path = rest[host_end..].split(['?', '#']).next().unwrap_or("");
    let dir = path.rfind('/').map_or("/", |i| &path[..=i]);
    Some(format!("{origin}{dir}{location}"))
}

fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .https_only(true)
        // Redirects are followed here, one at a time, so that each is checked.
        .max_redirects(0)
        .proxy(ureq::Proxy::try_from_env())
        .build();
    ureq::Agent::new_with_config(config)
}

impl HttpWeb {
    pub fn new() -> HttpWeb {
        HttpWeb {
            nse: agent(),
            plain: agent(),
        }
    }

    fn call(
        &self,
        host: &str,
        url: &str,
        request: &WebRequest<'_>,
        left: Duration,
    ) -> Result<ureq::http::Response<ureq::Body>, String> {
        let agent = if keeps_cookies(host) {
            &self.nse
        } else {
            &self.plain
        };
        let mut call = agent.get(url).config().timeout_global(Some(left)).build();
        for (name, value) in request.headers {
            call = call.header(*name, *value);
        }
        let answer = call.call();
        if !keeps_cookies(host) {
            agent.cookie_jar_lock().clear();
        }
        answer.map_err(|_| format!("{host} did not answer."))
    }
}

impl Web for HttpWeb {
    fn get(&self, request: &WebRequest<'_>) -> Result<WebResponse, String> {
        let Some(mut host) = allowed_host(request.url) else {
            return Err("The app does not read from that site.".into());
        };
        let deadline = std::time::Instant::now() + request.timeout.min(Duration::from_secs(120));
        let mut url = request.url.to_owned();
        let mut hops = 0;
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return Err(format!("{host} did not answer."));
            }
            let mut response = self.call(host, &url, request, left)?;
            let status = response.status().as_u16();
            if response.status().is_redirection() {
                let next = response
                    .headers()
                    .get("location")
                    .and_then(|l| l.to_str().ok())
                    .and_then(|l| redirect_target(&url, l));
                let Some(next) = next else {
                    return Err(format!("{host} sent the app elsewhere."));
                };
                let Some(next_host) = allowed_host(&next) else {
                    return Err(format!(
                        "{host} sent the app to a site it does not read from."
                    ));
                };
                hops += 1;
                if hops > MAX_HOPS {
                    return Err(format!("{host} sent the app elsewhere too many times."));
                }
                (host, url) = (next_host, next);
                continue;
            }
            let bytes = response
                .body_mut()
                .with_config()
                .limit(MAX_BODY)
                .read_to_vec()
                .map_err(|_| format!("{host} sent an answer that could not be read."))?;
            return Ok(WebResponse {
                status,
                body: String::from_utf8_lossy(&bytes).into_owned(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_sites_over_https_are_reached() {
        assert_eq!(
            allowed_host("https://api.mfapi.in/mf/1/latest"),
            Some("api.mfapi.in")
        );
        assert_eq!(allowed_host("https://NPSNAV.in/api/x"), Some("npsnav.in"));
        for url in [
            "http://api.mfapi.in/mf",
            "https://api.mfapi.in.example.com/",
            // A user name before the host, written in two parts so that it reads as no address.
            concat!("https://u", "@api.mfapi.in/"),
            "https://api.mfapi.in:8443/",
            "https://example.com/?u=https://api.mfapi.in",
            "file:///etc/passwd",
            "https://api.mfapi.in\\@example.com/",
        ] {
            assert_eq!(allowed_host(url), None, "{url}");
        }
        assert_eq!(
            redirect_target("https://npsnav.in/api/x?y=1", "/b").as_deref(),
            Some("https://npsnav.in/b")
        );
        assert_eq!(
            redirect_target("https://npsnav.in/api/x", "z").as_deref(),
            Some("https://npsnav.in/api/z")
        );
        assert_eq!(
            redirect_target("https://npsnav.in", "z").as_deref(),
            Some("https://npsnav.in/z")
        );
        assert_eq!(
            redirect_target("https://npsnav.in/a", "//example.com/x")
                .and_then(|u| allowed_host(&u).map(str::to_owned)),
            None
        );
        assert_eq!(
            redirect_target("https://npsnav.in/a", "http://npsnav.in/x")
                .and_then(|u| allowed_host(&u).map(str::to_owned)),
            None
        );
        let err = HttpWeb::new()
            .get(&WebRequest {
                url: "https://example.com/",
                headers: &[],
                timeout: Duration::from_secs(1),
            })
            .expect_err("refused");
        assert!(err.contains("does not read"));
    }
}
