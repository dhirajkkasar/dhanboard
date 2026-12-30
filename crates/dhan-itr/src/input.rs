//! The return's own input document: everything the portfolio cannot supply (identity, bank
//! accounts, Form 16s, other income, deductions, foreign income, tax paid). Stored as JSON
//! and copied forward to the next year. Ported from `app/schemas/itr_models.py`.
//!
//! Field names, defaults and the order of fields and map keys are Python's, so documents
//! written by the Python app read back unchanged. Unknown fields are ignored, as pydantic
//! does. Range checks pydantic makes on the way in are [`ReturnInput::problems`].

use dhan_domain::{Fy, py_date_fromisoformat};

use crate::rounding::AMOUNT_LIMIT;

/// The most rows a list in the return may hold. With figures within ±1e15 each, no total
/// of a list can overflow.
pub const MAX_ROWS: usize = 1_000;
use dhan_pytext as pytext;
pub use dhan_rules::Regime;
use indexmap::IndexMap;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A string-keyed map that keeps insertion order, as a Python dict.
pub type Dict<V> = IndexMap<String, V>;

macro_rules! literal {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $v:ident = $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $($(#[$vm])* #[serde(rename = $s)] $v,)+
        }
        impl $name {
            pub fn as_str(self) -> &'static str {
                match self { $(Self::$v => $s,)+ }
            }
        }
    };
}

literal! {
    /// A bank account's type, as the form lists them.
    AccountType { #[default] Sba = "SBA", Ca = "CA", Cc = "CC", Od = "OD", Nro = "NRO", Nre = "NRE", Oth = "OTH" }
}
literal! {
    /// Resident, non-resident, or resident but not ordinarily resident.
    ResidentialStatus { #[default] Res = "RES", Nri = "NRI", Nor = "NOR" }
}
literal! {
    /// Where a Form 16 row came from: typed or read from a Form 16, or made from the pre-filled file.
    Form16Source { #[default] Own = "", Prefill = "prefill" }
}
literal! {
    /// Where a TDS row came from; rows read from a document are replaced when it is read again.
    TdsSource { #[default] Own = "", Form26as = "26AS", Prefill = "prefill" }
}
literal! {
    /// Where a TCS row came from.
    TcsSource { #[default] Own = "", Form26as = "26AS" }
}
literal! {
    /// The section claimed for relief from tax paid abroad.
    ReliefSection { #[default] S90 = "90", S90a = "90A", S91 = "91" }
}
literal! {
    /// A brought-forward loss: short or long term.
    LossType { #[default] Stcl = "STCL", Ltcl = "LTCL" }
}
literal! {
    /// A loss kind as the comparison with the department names it.
    OwnLoss { #[default] Stcl = "stcl", Ltcl = "ltcl" }
}
literal! {
    /// How the return is filed: on time (s.139(1)), late (s.139(4)) or revising one (s.139(5)).
    FilingKind { #[default] Original = "original", Late = "late", Revised = "revised" }
}

shown_in_debug! {
    AddressIn { city, state_code, country_code }
    BankAccountIn { bank_name, account_type, is_refund_account }
    Form16SummaryIn { employer_name, employer_tan, gross_salary, source }
    PaymentIn { amount }
    ChallanIn { date, amount }
    FilingIn { kind, filed_on }
    HealthInsuranceIn { self_premium, self_checkup, parents_premium, parents_checkup, parents_senior }
    PropertyIn { description, city, state_code, amount }
    ForeignIncomeIn { country, dividends, tax_paid_abroad, relief_section }
    ForeignAccountIn { country, institution, status, nature }
    ReturnInput { member_id, fy_label, ay_label, regime, residential_status }
}

fn new_regime() -> Regime {
    Regime::New
}
fn country_91() -> String {
    "91".into()
}
fn section_194a() -> String {
    "194A".into()
}
fn usa() -> String {
    "UNITED STATES OF AMERICA".into()
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddressIn {
    /// Flat, door or block.
    pub line1: String,
    pub building: String,
    pub road: String,
    /// Area or locality.
    pub line2: String,
    pub city: String,
    pub state_code: String,
    pub pin: Option<i64>,
    pub country_code: String,
    pub mobile: Option<String>,
    pub email: Option<String>,
}

impl Default for AddressIn {
    fn default() -> Self {
        AddressIn {
            line1: String::new(),
            building: String::new(),
            road: String::new(),
            line2: String::new(),
            city: String::new(),
            state_code: String::new(),
            pin: None,
            country_code: country_91(),
            mobile: None,
            email: None,
        }
    }
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BankAccountIn {
    pub bank_name: String,
    pub account_number: String,
    pub ifsc: String,
    pub account_type: AccountType,
    pub is_refund_account: bool,
}

/// One Form 16 (one employer).
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Form16SummaryIn {
    pub employer_name: String,
    pub employer_tan: String,
    pub employer_address: String,
    pub employer_city: String,
    pub employer_state_code: String,
    pub employer_pin: Option<i64>,
    pub employee_pan: String,
    pub employee_name: String,
    pub period_from: Option<String>,
    pub period_to: Option<String>,
    pub gross_salary: f64,
    pub exemptions_10: f64,
    /// The part still exempt under s.115BAC (gratuity, leave encashment); `None` when not stated.
    pub exemptions_10_new_regime: Option<f64>,
    pub standard_deduction: f64,
    pub professional_tax: f64,
    pub perquisites: f64,
    /// With dearness allowance; only some employers' annexures state it. At least 0.
    pub basic_salary: Option<f64>,
    pub profits_in_lieu: f64,
    pub total_taxable_income: f64,
    pub chapter_via: Dict<f64>,
    pub tds: f64,
    pub opted_out_115bac: bool,
    pub warnings: Vec<String>,
    /// Made from the pre-filled file: a Form 16 takes its place.
    pub source: Form16Source,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OtherIncomeIn {
    pub savings_interest: f64,
    pub term_deposit_interest_override: Option<f64>,
    pub other_interest: f64,
    pub interest_on_it_refund: f64,
    pub dividends: f64,
    pub dividend_quarters: Dict<f64>,
}

/// One payment claimed under section 80C.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaymentIn {
    /// Policy, account or receipt number.
    pub reference: String,
    pub amount: f64,
}

/// Section 80D.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HealthInsuranceIn {
    /// Self, spouse and children.
    pub self_premium: f64,
    pub self_insurer: String,
    pub self_policy: String,
    pub self_checkup: f64,
    pub parents_premium: f64,
    pub parents_insurer: String,
    pub parents_policy: String,
    pub parents_checkup: f64,
    pub parents_senior: bool,
}

/// Chapter VI-A claims made directly, with or without a Form 16.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeductionsIn {
    pub section_80c: Vec<PaymentIn>,
    pub health: HealthInsuranceIn,
    /// Schema section name to amount.
    pub other: Dict<f64>,
}

/// An employer's address, remembered from year to year by TAN.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmployerIn {
    pub tan: String,
    pub address: String,
    pub city: String,
    pub state_code: String,
    pub pin: Option<i64>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PropertyIn {
    pub description: String,
    pub line1: String,
    pub area: String,
    pub city: String,
    pub state_code: String,
    pub pin: Option<i64>,
    pub amount: f64,
}

/// Schedule AL, at cost on 31 March.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AssetsLiabilitiesIn {
    pub immovable: Vec<PropertyIn>,
    pub deposits: f64,
    /// Savings accounts; nothing knows them, so asked each year.
    pub savings: Option<f64>,
    pub shares: f64,
    pub insurance: f64,
    pub loans_given: f64,
    pub cash: f64,
    pub jewellery: f64,
    pub art: f64,
    pub vehicles: f64,
    pub liabilities: f64,
    /// Changed by hand: the tracker does not replace them.
    pub typed: Vec<String>,
    /// Carried to later years, which must confirm it again.
    pub confirmed_fy: String,
}

/// What the last uploaded AIS reported.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AisIncomeIn {
    pub savings_interest: f64,
    pub deposit_interest: f64,
    pub other_interest: f64,
    pub refund_interest: f64,
    pub dividends: f64,
}

/// Schedules FSI and TR, for one country at a time.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ForeignIncomeIn {
    pub country: String,
    /// Foreign tax identification number.
    pub tin: String,
    pub dividends: f64,
    /// Tax withheld or paid in the foreign country.
    pub tax_paid_abroad: f64,
    pub relief_section: ReliefSection,
    pub fa_asset_overrides: Vec<Map<String, Value>>,
}

impl Default for ForeignIncomeIn {
    fn default() -> Self {
        ForeignIncomeIn {
            country: usa(),
            tin: String::new(),
            dividends: 0.0,
            tax_paid_abroad: 0.0,
            relief_section: ReliefSection::S90,
            fa_asset_overrides: Vec::new(),
        }
    }
}

/// A foreign brokerage or custodial account the shares are held in (Schedule FA, Table A2).
/// Its details carry over to the next year; its figures are the year's.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ForeignAccountIn {
    pub country: String,
    pub institution: String,
    pub address: String,
    pub zip_code: String,
    pub account_number: String,
    pub status: AccountStatus,
    pub opened: String,
    pub peak: f64,
    pub closing: f64,
    pub gross_paid: f64,
    /// I, D, S, O or N; empty until worked out or chosen.
    pub nature: String,
    /// Figures the app filled, which it may fill again; typing in one makes it the person's.
    pub derived: Vec<String>,
}

impl Default for ForeignAccountIn {
    fn default() -> Self {
        ForeignAccountIn {
            country: usa(),
            institution: String::new(),
            address: String::new(),
            zip_code: String::new(),
            account_number: String::new(),
            status: AccountStatus::Owner,
            opened: String::new(),
            peak: 0.0,
            closing: 0.0,
            gross_paid: 0.0,
            nature: String::new(),
            derived: Vec::new(),
        }
    }
}

impl ForeignAccountIn {
    /// The same account in another year: no figures.
    #[must_use]
    pub fn another_year(&self) -> ForeignAccountIn {
        ForeignAccountIn {
            peak: 0.0,
            closing: 0.0,
            gross_paid: 0.0,
            nature: String::new(),
            derived: Vec::new(),
            ..self.clone()
        }
    }
}

/// How the account is held, as the department's schema spells it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountStatus {
    #[default]
    #[serde(rename = "OWNER")]
    Owner,
    #[serde(rename = "BENEFICIAL_OWNER")]
    BeneficialOwner,
    #[serde(rename = "BENIFICIARY")]
    Beneficiary,
}

impl AccountStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            AccountStatus::Owner => "OWNER",
            AccountStatus::BeneficialOwner => "BENEFICIAL_OWNER",
            AccountStatus::Beneficiary => "BENIFICIARY",
        }
    }
}

/// Tax deducted by someone other than an employer (Form 26AS or Form 16A).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TdsCreditIn {
    pub deductor_name: String,
    pub tan: String,
    /// As printed in Form 26AS.
    pub section: String,
    pub gross_amount: f64,
    pub tds: f64,
    pub source: TdsSource,
}

impl Default for TdsCreditIn {
    fn default() -> Self {
        TdsCreditIn {
            deductor_name: String::new(),
            tan: String::new(),
            section: section_194a(),
            gross_amount: 0.0,
            tds: 0.0,
            source: TdsSource::Own,
        }
    }
}

/// Tax collected at source, as on a foreign remittance.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TcsCreditIn {
    pub collector_name: String,
    pub tan: String,
    pub amount: f64,
    pub source: TcsSource,
}

/// Advance tax (paid within the year) or self-assessment tax (paid after it).
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChallanIn {
    pub bsr_code: String,
    pub date: String,
    pub serial: String,
    pub amount: f64,
}

/// A loss brought forward. `loss_type` and `ay_label` are required, as in Python.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BroughtForwardLossIn {
    pub loss_type: LossType,
    /// The year it arose in.
    pub ay_label: String,
    #[serde(default)]
    pub amount: f64,
    #[serde(default)]
    pub filing_date: String,
}

/// What the department's pre-filled file reported, kept to compare with the return.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrefillIn {
    pub salary: Vec<Form16SummaryIn>,
    pub savings_interest: f64,
    pub deposit_interest: f64,
    pub other_interest: f64,
    pub refund_interest: f64,
    pub dividends: f64,
    pub tds: Vec<TdsCreditIn>,
    pub challans: Vec<ChallanIn>,
    pub losses: Vec<BroughtForwardLossIn>,
    /// The file states losses, even if none are left.
    pub has_losses: bool,
    /// Offered, never claimed by themselves.
    pub deductions: Dict<f64>,
}

/// A difference the taxpayer decided on. It opens again when either figure changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettledIn {
    pub ours: f64,
    pub theirs: f64,
    #[serde(default)]
    pub reason: String,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilingIn {
    pub kind: FilingKind,
    /// The acknowledgement number of the first return, when this one revises it.
    pub receipt_no: String,
    pub filed_on: String,
}

/// The whole input of one return. `member_id`, `fy_label` and `ay_label` are required.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ReturnInput {
    pub member_id: i64,
    pub fy_label: String,
    pub ay_label: String,
    #[serde(default = "new_regime")]
    pub regime: Regime,
    #[serde(default)]
    pub residential_status: ResidentialStatus,
    /// The form's own code, one digit 1 to 9; empty for the usual one.
    #[serde(default)]
    pub residence_condition: String,
    #[serde(default)]
    pub company_director: bool,
    #[serde(default)]
    pub unlisted_shares: bool,
    #[serde(default)]
    pub pan: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub first_name: String,
    #[serde(default)]
    pub middle_name: String,
    /// The parts, when known; otherwise `name`.
    #[serde(default)]
    pub last_name: String,
    #[serde(default)]
    pub dob: Option<String>,
    #[serde(default)]
    pub aadhaar: String,
    #[serde(default)]
    pub address: AddressIn,
    #[serde(default)]
    pub bank_accounts: Vec<BankAccountIn>,
    #[serde(default)]
    pub salary: Vec<Form16SummaryIn>,
    #[serde(default)]
    pub other_income: OtherIncomeIn,
    #[serde(default)]
    pub ais: Option<AisIncomeIn>,
    #[serde(default)]
    pub prefill: Option<PrefillIn>,
    #[serde(default)]
    pub settled: Dict<SettledIn>,
    /// Used instead of the department's figures.
    #[serde(default)]
    pub own_losses: Vec<OwnLoss>,
    #[serde(default)]
    pub filing: FilingIn,
    #[serde(default)]
    pub employers: Vec<EmployerIn>,
    #[serde(default)]
    pub assets_liabilities: Option<AssetsLiabilitiesIn>,
    #[serde(default)]
    pub deductions: DeductionsIn,
    #[serde(default)]
    pub foreign: ForeignIncomeIn,
    /// Left out when there is none, as Python's input has no such list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub foreign_accounts: Vec<ForeignAccountIn>,
    #[serde(default)]
    pub tds_credits: Vec<TdsCreditIn>,
    #[serde(default)]
    pub tcs_credits: Vec<TcsCreditIn>,
    #[serde(default)]
    pub challans: Vec<ChallanIn>,
    #[serde(default)]
    pub verification: Dict<String>,
    #[serde(default)]
    pub creation: Dict<String>,
}

impl ReturnInput {
    /// A blank return for a member and year.
    pub fn new(member_id: i64, fy: Fy) -> ReturnInput {
        ReturnInput {
            member_id,
            fy_label: fy.label(),
            ay_label: fy.ay().label(),
            regime: Regime::New,
            residential_status: ResidentialStatus::Res,
            residence_condition: String::new(),
            company_director: false,
            unlisted_shares: false,
            pan: String::new(),
            name: String::new(),
            first_name: String::new(),
            middle_name: String::new(),
            last_name: String::new(),
            dob: None,
            aadhaar: String::new(),
            address: AddressIn::default(),
            bank_accounts: Vec::new(),
            salary: Vec::new(),
            other_income: OtherIncomeIn::default(),
            ais: None,
            prefill: None,
            settled: Dict::new(),
            own_losses: Vec::new(),
            filing: FilingIn::default(),
            employers: Vec::new(),
            assets_liabilities: None,
            deductions: DeductionsIn::default(),
            foreign: ForeignIncomeIn::default(),
            foreign_accounts: Vec::new(),
            tds_credits: Vec::new(),
            tcs_credits: Vec::new(),
            challans: Vec::new(),
            verification: Dict::new(),
            creation: Dict::new(),
        }
    }

    /// The name as on the PAN card: the parts when a surname is known, otherwise `name`.
    pub fn full_name(&self) -> String {
        let full = if pytext::strip(&self.last_name).is_empty() {
            self.name.clone()
        } else {
            [&self.first_name, &self.middle_name, &self.last_name]
                .iter()
                .map(|p| pytext::strip(p))
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        };
        pytext::strip(&full).to_owned()
    }

    /// The fourth character of a PAN is the holder type: H is a Hindu Undivided Family.
    pub fn is_huf(&self) -> bool {
        pytext::upper(pytext::strip(&self.pan)).chars().nth(3) == Some('H')
    }

    /// The first year of the financial year label (`2025` for `2025-26`), as Python's
    /// `int(fy_label[:4])`; `None` when it is not a number.
    pub fn fy_start(&self) -> Option<i32> {
        let head: String = self.fy_label.chars().take(4).collect();
        pytext::py_int(&head).and_then(|y| i32::try_from(y).ok())
    }

    /// The first year of the assessment year label (`2026` for `2026-27`), as Python's
    /// `int(ay_label[:4])`; `None` when it is not a number.
    pub fn ay_start(&self) -> Option<i32> {
        let head: String = self.ay_label.chars().take(4).collect();
        pytext::py_int(&head).and_then(|y| i32::try_from(y).ok())
    }

    /// What must be refused before the return is used: what pydantic refuses on the way in
    /// (amounts below zero, a malformed residence code), every figure that is not a finite
    /// number within [`AMOUNT_LIMIT`] either way (Python's integers never overflow; Rust's
    /// do), and year labels that are malformed or do not follow each other. Messages name
    /// the field, never its value.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut at_least_zero = |what: &str, v: f64| {
            if v.is_nan() || v < 0.0 {
                out.push(format!("{what} must be 0 or more"));
            }
        };
        let forms = self
            .salary
            .iter()
            .chain(self.prefill.iter().flat_map(|p| &p.salary));
        for f in forms {
            if let Some(b) = f.basic_salary {
                at_least_zero("basic_salary", b);
            }
        }
        for p in &self.deductions.section_80c {
            at_least_zero("section_80c amount", p.amount);
        }
        let h = &self.deductions.health;
        for (what, v) in [
            ("self_premium", h.self_premium),
            ("self_checkup", h.self_checkup),
            ("parents_premium", h.parents_premium),
            ("parents_checkup", h.parents_checkup),
        ] {
            at_least_zero(what, v);
        }
        if let Some(al) = &self.assets_liabilities {
            for p in &al.immovable {
                at_least_zero("property amount", p.amount);
            }
            for (what, v) in [
                ("deposits", al.deposits),
                ("savings", al.savings.unwrap_or(0.0)),
                ("shares", al.shares),
                ("insurance", al.insurance),
                ("loans_given", al.loans_given),
                ("cash", al.cash),
                ("jewellery", al.jewellery),
                ("art", al.art),
                ("vehicles", al.vehicles),
                ("liabilities", al.liabilities),
            ] {
                at_least_zero(what, v);
            }
        }
        let tds = self
            .tds_credits
            .iter()
            .chain(self.prefill.iter().flat_map(|p| &p.tds));
        for t in tds {
            at_least_zero("gross_amount", t.gross_amount);
            at_least_zero("tds", t.tds);
        }
        for t in &self.tcs_credits {
            at_least_zero("tcs amount", t.amount);
        }
        let challans = self
            .challans
            .iter()
            .chain(self.prefill.iter().flat_map(|p| &p.challans));
        for c in challans {
            at_least_zero("challan amount", c.amount);
        }
        if let Some(p) = &self.prefill {
            for l in &p.losses {
                at_least_zero("loss amount", l.amount);
            }
        }
        let rc = self.residence_condition.as_bytes();
        if !(rc.is_empty() || (rc.len() == 1 && (b'1'..=b'9').contains(&rc[0]))) {
            out.push("residence_condition must be one digit from 1 to 9, or empty".into());
        }
        self.too_many_rows(&mut out);
        match serde_json::to_value(self) {
            Ok(doc) => out_of_range(&doc, "", &mut out),
            // Only a figure that is not a finite number stops serde_json writing a number.
            Err(_) => out.push("a figure is not a finite number".into()),
        }
        let fy = self.fy_label.parse::<Fy>();
        let ay = self.ay_label.parse::<dhan_domain::Ay>();
        if fy.is_err() {
            out.push("fy_label is not a year like 2025-26".into());
        }
        if ay.is_err() {
            out.push("ay_label is not a year like 2026-27".into());
        }
        if let (Ok(fy), Ok(ay)) = (fy, ay)
            && fy.ay() != ay
        {
            out.push("ay_label must be the year after fy_label".into());
        }
        out
    }

    /// A list longer than [`MAX_ROWS`].
    fn too_many_rows(&self, out: &mut Vec<String>) {
        let lists = [
            ("bank_accounts", self.bank_accounts.len()),
            ("salary", self.salary.len()),
            ("employers", self.employers.len()),
            ("section_80c", self.deductions.section_80c.len()),
            ("tds_credits", self.tds_credits.len()),
            ("tcs_credits", self.tcs_credits.len()),
            ("challans", self.challans.len()),
            ("foreign_accounts", self.foreign_accounts.len()),
            ("fa_asset_overrides", self.foreign.fa_asset_overrides.len()),
            ("settled", self.settled.len()),
            (
                "immovable",
                self.assets_liabilities
                    .as_ref()
                    .map_or(0, |al| al.immovable.len()),
            ),
            (
                "prefill.salary",
                self.prefill.as_ref().map_or(0, |p| p.salary.len()),
            ),
            (
                "prefill.tds",
                self.prefill.as_ref().map_or(0, |p| p.tds.len()),
            ),
            (
                "prefill.challans",
                self.prefill.as_ref().map_or(0, |p| p.challans.len()),
            ),
            (
                "prefill.losses",
                self.prefill.as_ref().map_or(0, |p| p.losses.len()),
            ),
        ];
        for (what, n) in lists {
            if n > MAX_ROWS {
                out.push(format!("{what} has more than {MAX_ROWS} rows"));
            }
        }
    }

    /// Reads a document and refuses it with [`ReturnInput::problems`] when it has any. The
    /// error never repeats the document's values.
    pub fn parse_validated(json: &str) -> Result<ReturnInput, Vec<String>> {
        let inp: ReturnInput = serde_json::from_str(json).map_err(|e| {
            vec![format!(
                "the return is not a valid document (line {}, column {})",
                e.line(),
                e.column()
            )]
        })?;
        let problems = inp.problems();
        if problems.is_empty() {
            Ok(inp)
        } else {
            Err(problems)
        }
    }
}

/// Every number in `doc` must be finite and within [`AMOUNT_LIMIT`] either way. `member_id`
/// is an id, not an amount.
fn out_of_range(doc: &Value, path: &str, out: &mut Vec<String>) {
    // Enough to show what is wrong; a crafted input could hold millions.
    if out.len() > 50 {
        return;
    }
    match doc {
        Value::Number(n) if path != "member_id" => {
            if n.as_f64()
                .is_none_or(|v| !v.is_finite() || v.abs() > AMOUNT_LIMIT)
            {
                out.push(format!("{path} is out of range"));
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                out_of_range(v, &format!("{path}.{i}"), out);
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                // A key of the app's own; one the user typed is not quoted back.
                let ours = !k.is_empty()
                    && k.len() <= 40
                    && k.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
                let key = if ours { k.as_str() } else { "…" };
                let here = if path.is_empty() {
                    key.to_owned()
                } else if path.matches('.').count() >= 8 {
                    path.to_owned()
                } else {
                    format!("{path}.{key}")
                };
                out_of_range(v, &here, out);
            }
        }
        _ => {}
    }
}

/// Python's `date.fromisoformat(text)`, for the dates the input keeps as text.
pub fn parse_day(text: &str) -> Option<Date> {
    py_date_fromisoformat(text)
}
