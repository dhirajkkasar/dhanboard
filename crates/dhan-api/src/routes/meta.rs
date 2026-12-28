//! `GET /api/meta`: what the screens need to know about the app itself: its version, the
//! system it runs on, the years with tax rules, which kinds of holding may be typed in, and
//! the PPF and EPF rates.

use std::collections::BTreeMap;

use dhan_domain::{AssetType, InterestRate};
use dhan_ports::{Store, TrialCopy};
use dhan_services::itr::available_fys;
use dhan_services::records::{self, EntryRule};
use serde::Serialize;
use utoipa::ToSchema;

use super::{Answer, Shared, run};

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct Rule {
    /// `open`, `confirm` or `blocked`.
    status: &'static str,
    message: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[allow(clippy::struct_field_names, reason = "the Python app's field names")]
pub(crate) struct Rate {
    instrument: &'static str,
    rate_pct: f64,
    effective_from: String,
    effective_to: Option<String>,
    fy_label: String,
    source: &'static str,
}

impl From<&InterestRate> for Rate {
    fn from(r: &InterestRate) -> Rate {
        Rate {
            instrument: r.instrument.as_str(),
            rate_pct: r.rate_pct,
            effective_from: r.effective_from.to_string(),
            effective_to: r.effective_to.map(|d| d.to_string()),
            fy_label: r.fy_label.clone(),
            source: "Ministry of Finance / EPFO",
        }
    }
}

/// The app's version and its rules.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct Meta {
    pub version: &'static str,
    /// The system the server runs on (`macos`, `linux`, `windows`), so the screens show its
    /// commands as they are typed there.
    pub system: &'static str,
    pub fiscal_years: Vec<String>,
    /// Whether each kind of holding may be typed in, by type. A deposit at a bank whose
    /// advice the app reads, or a gold ETF, is decided when it is saved.
    pub entry_rules: BTreeMap<&'static str, Rule>,
    /// EPF then PPF, each latest first.
    pub interest_rates: Vec<Rate>,
}

#[utoipa::path(get, path = "/api/meta", tag = "app", responses((status = 200, body = Meta)))]
pub(crate) async fn meta<S: Store + TrialCopy + 'static>(app: Shared<S>) -> Answer<Meta> {
    let (rules, rates) = run(app.0, |app| {
        let rules = app.entry_rules();
        let typed: Vec<(AssetType, EntryRule)> = AssetType::ALL
            .iter()
            .map(|t| (*t, rules.typed(*t, None, None)))
            .collect();
        let p = app.store.read(|r| r.portfolio())?;
        Ok((typed, records::interest_rates(&p, None)))
    })
    .await?;
    Ok(axum::Json(Meta {
        version: env!("CARGO_PKG_VERSION"),
        system: std::env::consts::OS,
        fiscal_years: available_fys(),
        entry_rules: rules
            .into_iter()
            .map(|(asset_type, r)| {
                (
                    asset_type.as_str(),
                    Rule {
                        status: r.status,
                        message: r.message,
                    },
                )
            })
            .collect(),
        interest_rates: rates.iter().map(Rate::from).collect(),
    }))
}
