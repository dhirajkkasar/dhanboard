//! Which data may be typed in or uploaded by hand, family information cards, interest rates
//! and net worth snapshots. Ported from `entry_rules.py`, `important_data_service.py`,
//! `interest_rate_service.py` and `snapshot_service.py`.

use std::sync::LazyLock;

use dhan_domain::{AssetType, Instrument, InterestRate, Paise, india};
use dhan_engine::family::{Card, Holding as FamilyHolding, MissingCard, missing_cards};
use dhan_engine::{TrackedHolding, net_put_in, tracked_since};
use dhan_ports::{
    AssetFilter, FamilyCategory, FamilyInfo, Portfolio, PortfolioSnapshot, Repos, Stored,
};
use jiff::Timestamp;
use jiff::civil::Date;
use regex::Regex;
use serde::Serialize;

use super::Patch;
use crate::error::{ServiceError, ServiceResult};
use crate::returns::Context;
use crate::returns::portfolio::{breakdown, overview};
use crate::tax::gains::{rate_on, rates_of};

// ── Entry rules ──────────────────────────────────────────────────────────────

/// Sources an importer reads today: a file of these kinds is imported, not typed.
pub use dhan_importers::inbox::IMPORTABLE;

/// Whether a kind of entry is open, open once the risk is seen, or closed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EntryRule {
    /// `open`, `confirm` or `blocked`.
    pub status: &'static str,
    pub message: String,
}

impl EntryRule {
    fn open() -> EntryRule {
        EntryRule {
            status: "open",
            message: String::new(),
        }
    }
}

fn statement(asset_type: AssetType) -> Option<&'static str> {
    Some(match asset_type {
        AssetType::StockIn => "the Zerodha contract note or tradebook",
        AssetType::StockUs => "the Fidelity or IBKR file",
        AssetType::Rsu => "the Fidelity lots files",
        AssetType::Mf => "the CDSL, MF Central or CAMS statement",
        AssetType::Nps => "the NPS statement",
        AssetType::Epf => "the EPF passbook",
        AssetType::Ppf => "the PPF statement",
        _ => return None,
    })
}

fn risk(asset_type: AssetType) -> &'static str {
    match asset_type {
        AssetType::Fd => "a wrong amount, rate or date changes its value and tax until maturity",
        AssetType::Rd => {
            "a wrong installment, rate or date changes its value and tax until maturity"
        }
        AssetType::RealEstate => {
            "the value is only as good as your estimate, and it is a large part of total wealth"
        }
        AssetType::Gold => "a purchase entered twice, or in the wrong unit, is not noticed",
        AssetType::Sgb => {
            "without the bond's ISIN it cannot be compared with the demat account either"
        }
        _ => "a mistake stays until you notice it",
    }
}

/// What a statement covers is imported from it, and by email once the mailbox is set up;
/// the rest may be typed in once the risk was shown. `off` lets data be repaired by hand.
#[derive(Clone, Copy, Debug)]
pub struct EntryRules {
    pub mailbox_ready: bool,
    pub off: bool,
}

impl EntryRules {
    /// Whether a holding of this kind may be typed in.
    pub fn typed(
        &self,
        asset_type: AssetType,
        identifier: Option<&str>,
        bank: Option<&str>,
    ) -> EntryRule {
        static ETF: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\AIN[A-Z0-9]{10}\z").expect("pattern"));
        static FD_READERS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\b(hdfc|icici|sbi|state bank of india)\b").expect("pattern")
        });
        if self.off {
            return EntryRule::open();
        }
        let mut source = statement(asset_type);
        if asset_type == AssetType::Gold && ETF.is_match(identifier.unwrap_or("")) {
            source = statement(AssetType::StockIn); // a gold ETF
        }
        if asset_type == AssetType::Fd && FD_READERS.is_match(bank.unwrap_or("")) {
            source = Some("the bank's deposit advice");
        }
        if let Some(source) = source {
            let how = if self.mailbox_ready {
                "Email"
            } else {
                "Import"
            };
            return EntryRule {
                status: "blocked",
                message: format!(
                    "This is not typed in, because a statement has it. {how} {source} instead."
                ),
            };
        }
        EntryRule {
            status: "confirm",
            message: format!(
                "Nothing checks what you type here against a statement: {}.",
                risk(asset_type)
            ),
        }
    }

    /// Refuses what is closed, and what needs the risk seen until it is.
    ///
    /// # Errors
    /// `Forbidden` or `NeedsConfirmation`, with the rule's message.
    pub fn enforce(rule: &EntryRule, confirmed: bool) -> ServiceResult<()> {
        match rule.status {
            "blocked" => Err(ServiceError::Forbidden(rule.message.clone())),
            "confirm" if !confirmed => Err(ServiceError::NeedsConfirmation(rule.message.clone())),
            _ => Ok(()),
        }
    }

    /// # Errors
    /// As [`EntryRules::enforce`].
    pub fn allow_new(
        &self,
        asset_type: AssetType,
        confirmed: bool,
        identifier: Option<&str>,
    ) -> ServiceResult<()> {
        Self::enforce(&self.typed(asset_type, identifier, None), confirmed)
    }

    /// Before changing anything of a holding, and again once a change to the holding is
    /// made, so it is checked as it is and as it will be; a missing one is for the caller to
    /// report. A deposit's bank is `bank` when one is sent, else the one its terms name
    /// (owner's decision, migration log items 10 and 22; Python looked only at the bank sent
    /// and at the holding as stored).
    ///
    /// # Errors
    /// As [`EntryRules::enforce`].
    pub fn allow_change(
        &self,
        r: &mut dyn Repos,
        asset_id: i64,
        confirmed: bool,
        bank: Option<&str>,
    ) -> ServiceResult<()> {
        if self.off {
            return Ok(());
        }
        let Some(a) = r.asset(asset_id)? else {
            return Ok(());
        };
        let kept = match bank {
            Some(_) => None,
            None => r.deposit(asset_id)?.map(|d| d.row.bank),
        };
        let bank = bank.or(kept.as_deref());
        Self::enforce(
            &self.typed(a.asset_type, a.identifier.as_deref(), bank),
            confirmed,
        )
    }
}

// ── Family information ───────────────────────────────────────────────────────

/// A card as typed in.
#[derive(Clone, PartialEq)]
pub struct CardInput {
    pub category: FamilyCategory,
    pub label: String,
    /// `None`: shared by the household.
    pub member_id: Option<i64>,
    pub fields: Option<serde_json::Map<String, serde_json::Value>>,
    pub notes: Option<String>,
}

/// What changes in a card: only what is sent. Null sent ([`Patch::Clear`]) empties the
/// fields or the notes, and makes the card shared.
#[derive(Clone, Default, PartialEq)]
pub struct CardChange {
    pub category: Option<FamilyCategory>,
    pub label: Option<String>,
    pub member_id: Patch<i64>,
    pub fields: Patch<serde_json::Map<String, serde_json::Value>>,
    pub notes: Patch<String>,
}

/// A card as shown, its fields read back from what was saved.
#[derive(Clone, PartialEq, Serialize)]
pub struct CardView {
    pub id: i64,
    pub member_id: Option<i64>,
    pub category: FamilyCategory,
    pub label: String,
    pub fields: Option<serde_json::Value>,
    pub notes: Option<String>,
    pub created_at: Timestamp,
}

/// What a card says can hold account and policy numbers: Debug, and so a log line, shows
/// only which card it is.
macro_rules! debug_without_contents {
    ($t:ty, $($field:ident),*) => {
        impl std::fmt::Debug for $t {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($t))
                    $(.field(stringify!($field), &self.$field))*
                    .finish_non_exhaustive()
            }
        }
    };
}

debug_without_contents!(CardInput, category, member_id);
debug_without_contents!(CardChange, category, member_id);
debug_without_contents!(CardView, id, category, member_id);

impl From<&Stored<FamilyInfo>> for CardView {
    fn from(c: &Stored<FamilyInfo>) -> CardView {
        CardView {
            id: c.id,
            member_id: c.member_id,
            category: c.category,
            label: c.label.clone(),
            // Python shows no fields for text that does not read as JSON (and fails on JSON
            // that is not an object; here it shows none).
            fields: c
                .fields_json
                .as_deref()
                .filter(|j| !j.is_empty())
                .and_then(|j| serde_json::from_str::<serde_json::Value>(j).ok())
                .filter(serde_json::Value::is_object),
            notes: c.notes.clone(),
            created_at: c.created_at,
        }
    }
}

fn card_not_found(id: i64) -> ServiceError {
    ServiceError::NotFound(format!("ImportantData {id} not found"))
}

/// A card's name, trimmed; it needs one.
fn named(label: &str) -> ServiceResult<String> {
    let label = dhan_pytext::strip(label);
    if label.is_empty() {
        return Err(ServiceError::Invalid("a card needs a name".into()));
    }
    Ok(label.to_owned())
}

fn require_member(r: &mut dyn Repos, member_id: Option<i64>) -> ServiceResult<()> {
    match member_id {
        Some(m) if r.member(m)?.is_none() => {
            Err(ServiceError::NotFound(format!("Member {m} not found")))
        }
        _ => Ok(()),
    }
}

/// The fields as saved: Python's `json.dumps`.
fn saved(fields: Option<&serde_json::Map<String, serde_json::Value>>) -> Option<String> {
    fields.map(|f| dhan_pytext::py_json_dumps(&serde_json::Value::Object(f.clone())))
}

/// # Errors
/// `Invalid` for a card without a name; `NotFound` for an unknown member.
pub fn create_card(r: &mut dyn Repos, c: &CardInput) -> ServiceResult<CardView> {
    let label = named(&c.label)?;
    require_member(r, c.member_id)?;
    let row = FamilyInfo {
        id: 0,
        member_id: c.member_id,
        category: c.category,
        label,
        fields_json: saved(c.fields.as_ref()),
        notes: c.notes.clone(),
    };
    Ok(CardView::from(&r.create_family_info(&row)?))
}

/// # Errors
/// `NotFound` for an unknown card.
pub fn card(r: &mut dyn Repos, id: i64) -> ServiceResult<CardView> {
    Ok(CardView::from(
        &r.family_info(id)?.ok_or_else(|| card_not_found(id))?,
    ))
}

/// # Errors
/// When the store cannot be read.
pub fn cards(
    r: &mut dyn Repos,
    category: Option<FamilyCategory>,
    member_ids: Option<&[i64]>,
) -> ServiceResult<Vec<CardView>> {
    Ok(r.family_infos(category, member_ids)?
        .iter()
        .map(CardView::from)
        .collect())
}

/// An open loan on the Family page, today.
#[derive(Clone, Debug, PartialEq)]
pub struct LoanRow {
    pub card_id: i64,
    pub member_id: Option<i64>,
    pub label: String,
    /// About what is owed today, in rupees.
    pub owed: Option<f64>,
    /// The first day of the month its last EMI would be paid in.
    pub paid_off: Option<Date>,
    /// What the card lacks, or why there is no end.
    pub note: Option<String>,
}

/// The Family page's open loans on `today`, in the order of the cards: what is owed, worked
/// out from the card's balance as the tax return's Schedule AL works it out, and when the
/// EMI would pay it off.
///
/// # Errors
/// When the store cannot be read.
pub fn loans(r: &mut dyn Repos, today: Date) -> ServiceResult<Vec<LoanRow>> {
    let mut out = Vec::new();
    for stored in r.family_infos(Some(FamilyCategory::Loan), None)? {
        let c = stored.row;
        let fields = c
            .fields_json
            .as_deref()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok());
        let row = |owed, paid_off, note| LoanRow {
            card_id: c.id,
            member_id: c.member_id,
            label: c.label.clone(),
            owed,
            paid_off,
            note,
        };
        let card = match fields {
            Some(serde_json::Value::Object(m)) => dhan_itr::family::FamilyCard {
                category: c.category.as_str().to_owned(),
                label: c.label.clone(),
                fields: m.into_iter().collect(),
            },
            None if c.fields_json.as_deref().is_none_or(str::is_empty) => {
                dhan_itr::family::FamilyCard {
                    category: c.category.as_str().to_owned(),
                    label: c.label.clone(),
                    fields: indexmap::IndexMap::new(),
                }
            }
            _ => {
                out.push(row(
                    None,
                    None,
                    Some("The card's fields cannot be read".into()),
                ));
                continue;
            }
        };
        if let Some(t) = dhan_itr::family::loan_today(&card, today) {
            out.push(row(t.owed, t.paid_off, t.note));
        }
    }
    Ok(out)
}

/// Changes what is sent of a card.
///
/// # Errors
/// `NotFound` for an unknown card or member; `Invalid` for an empty name.
pub fn update_card(r: &mut dyn Repos, id: i64, c: &CardChange) -> ServiceResult<CardView> {
    // The name is checked first, as Python's request schema does.
    let label = c.label.as_deref().map(named).transpose()?;
    let mut stored = r.family_info(id)?.ok_or_else(|| card_not_found(id))?;
    require_member(r, c.member_id.value().copied())?;
    let row = &mut stored.row;
    if let Some(v) = c.category {
        row.category = v;
    }
    if let Some(v) = label {
        row.label = v;
    }
    if c.member_id.is_sent() {
        row.member_id = c.member_id.value().copied();
    }
    if c.fields.is_sent() {
        row.fields_json = saved(c.fields.value());
    }
    if c.notes.is_sent() {
        row.notes = c.notes.value().cloned();
    }
    r.update_family_info(row)?;
    Ok(CardView::from(&stored))
}

/// # Errors
/// `NotFound` for an unknown card.
pub fn delete_card(r: &mut dyn Repos, id: i64) -> ServiceResult<()> {
    if r.family_info(id)?.is_none() {
        return Err(card_not_found(id));
    }
    Ok(r.delete_family_info(id)?)
}

/// Open holdings that no card mentions, so that a list meant to be complete can be.
///
/// # Errors
/// When the store cannot be read.
pub fn missing(r: &mut dyn Repos) -> ServiceResult<Vec<MissingCard>> {
    let mut holdings = Vec::new();
    for a in r.assets(&AssetFilter {
        active: Some(true),
        ..AssetFilter::default()
    })? {
        let bank = r.deposit(a.id)?.map(|d| d.bank.clone());
        holdings.push(FamilyHolding {
            member_id: a.member_id,
            asset_type: a.asset_type,
            name: a.name.clone(),
            identifier: a.identifier.clone(),
            bank,
        });
    }
    let cards: Vec<Card> = r
        .family_infos(None, None)?
        .iter()
        .map(|c| Card {
            member_id: c.member_id,
            category: c.category.as_str().to_owned(),
            text: [
                Some(c.label.as_str()),
                c.fields_json.as_deref(),
                c.notes.as_deref(),
            ]
            .into_iter()
            .flatten()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
        })
        .collect();
    Ok(missing_cards(&holdings, &cards))
}

// ── Interest rates ───────────────────────────────────────────────────────────

/// The rates of one instrument, or both, as the Python app lists them: EPF then PPF, each
/// latest first.
pub fn interest_rates(p: &Portfolio, instrument: Option<Instrument>) -> Vec<InterestRate> {
    [Instrument::Epf, Instrument::Ppf]
        .into_iter()
        .filter(|i| instrument.is_none_or(|wanted| wanted == *i))
        .flat_map(|i| rates_of(p, i))
        .collect()
}

/// The rate in force on a day.
///
/// # Errors
/// `NotFound` when no rate covers the day.
pub fn interest_rate_on(
    p: &Portfolio,
    instrument: Instrument,
    day: Date,
) -> ServiceResult<InterestRate> {
    rate_on(p, instrument, day).ok_or_else(|| {
        ServiceError::NotFound(format!(
            "No interest rate found for InstrumentType.{} on {day}",
            instrument.as_str()
        ))
    })
}

// ── Net worth snapshots ──────────────────────────────────────────────────────

/// Today's total and the total by type, of each member (of the household when there are no
/// members), to save as today's snapshots. A member whose figures fail is left out.
pub fn snapshots_for(
    p: &Portfolio,
    cx: &Context<'_>,
    members: &[i64],
    day: Date,
) -> Vec<PortfolioSnapshot> {
    let one = |ids: Option<&[i64]>, member_id: Option<i64>| -> Option<PortfolioSnapshot> {
        let total = overview(p, cx, ids, None).total_current_value;
        let mut by_type = serde_json::Map::new();
        for row in breakdown(p, cx, ids) {
            let paise = Paise::from_rupees_f64(row.total_current_value).ok()?;
            by_type.insert(
                row.asset_type.as_str().to_owned(),
                serde_json::Value::from(paise.0),
            );
        }
        Some(PortfolioSnapshot {
            id: 0,
            member_id,
            date: day,
            total_value: Paise::from_rupees_f64(total).ok()?,
            breakdown_json: dhan_pytext::py_json_dumps(&serde_json::Value::Object(by_type)),
        })
    };
    if members.is_empty() {
        return one(None, None).into_iter().collect();
    }
    members
        .iter()
        .filter_map(|m| one(Some(std::slice::from_ref(m)), Some(*m)))
        .collect()
}

/// The day a snapshot is taken: today in India, as the Python app takes it.
pub fn snapshot_day(now: Timestamp) -> Date {
    now.to_zoned_datetime(india()).date()
}

/// Net worth on a day, with the money put in by then: `None` while older holdings were
/// still being entered.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NetWorthDay {
    pub date: Date,
    pub total_value_inr: f64,
    pub net_put_in_inr: Option<f64>,
}

/// The days' totals with the money put in.
pub fn net_worth(days: &[(Date, Paise)], holdings: &[TrackedHolding]) -> Vec<NetWorthDay> {
    if days.is_empty() {
        return Vec::new();
    }
    let since = tracked_since(holdings);
    days.iter()
        .map(|(date, total)| NetWorthDay {
            date: *date,
            total_value_inr: crate::returns::rupees(*total),
            net_put_in_inr: if since.is_some_and(|s| *date < s) {
                None
            } else {
                Some(net_put_in(holdings, *date))
            },
        })
        .collect()
}
