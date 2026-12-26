//! What an importer reads from a file, before anything is stored. Ported from the dataclasses
//! of `app/importers/base.py`. Amounts are the floats the files print; the services turn
//! them into paise when they store them.

use dhan_domain::{AssetClass, AssetType, Compounding, TxnType};
use jiff::civil::Date;

dhan_domain::string_enum! {
    /// Where a file comes from. Shared by a broker's files of one kind of trade, so that
    /// a tradebook and a contract note give a trade the same ID.
    pub enum Source {
        Cas = "cas",
        Cdsl = "cdsl",
        MfCentral = "mfcentral",
        Nps = "nps",
        Epf = "epf",
        EpfPdf = "epf_pdf",
        Ppf = "ppf",
        /// What the PPF statement importer (registered as `ppf`) calls its results.
        PpfCsv = "ppf_csv",
        SbiFd = "sbi_fd",
        IciciFd = "icici_fd",
        HdfcFd = "hdfc_fd",
        Zerodha = "zerodha",
        FidelityOpen = "fidelity_open",
        FidelityClosed = "fidelity_closed",
        Ibkr = "ibkr",
        PaasaOrder = "paasa_order",
        Paasa = "paasa",
    }
}

dhan_domain::string_enum! {
    /// The kind of file.
    pub enum Format {
        Csv = "csv",
        Pdf = "pdf",
        Txt = "txt",
    }
}

/// One transaction read from a file (`ParsedTransaction`).
#[derive(Clone, PartialEq)]
pub struct ParsedTransaction {
    pub source: Source,
    /// Human-readable name.
    pub asset_name: String,
    /// ISIN for shares and funds, scheme name for NPS.
    pub asset_identifier: String,
    pub asset_type: AssetType,
    pub txn_type: TxnType,
    pub date: Date,
    pub units: Option<f64>,
    pub price_per_unit: Option<f64>,
    /// Signed: negative is money put in, positive money taken out.
    pub amount_inr: f64,
    pub charges_inr: f64,
    /// Unique: the file's own, or a hash of the row.
    pub txn_id: String,
    /// How the row was stored before; counts only with the same date and type.
    pub former_txn_id: Option<String>,
    pub lot_id: Option<String>,
    pub notes: Option<String>,
    pub isin: Option<String>,
    pub exchange: Option<String>,
    pub mfapi_scheme_code: Option<String>,
    pub scheme_category: Option<String>,
    /// Overrides the class the asset type implies.
    pub asset_class: Option<AssetClass>,
    /// USD to INR rate used for the conversion.
    pub forex_rate: Option<f64>,
    /// CAS only: the row as printed (unsigned).
    pub stated_amount_inr: Option<f64>,
    pub stated_units: Option<f64>,
    /// CAS only: whose PAN the row belongs to.
    pub holder_pan: Option<String>,
    /// CAS only: new units per old unit of a face-value change.
    pub split_ratio: Option<f64>,
}

impl ParsedTransaction {
    /// A transaction with the required fields and every other one empty, as the Python
    /// dataclass's defaults.
    pub fn new(
        source: Source,
        asset_type: AssetType,
        asset_name: &str,
        asset_identifier: &str,
        txn_type: TxnType,
        date: Date,
    ) -> ParsedTransaction {
        ParsedTransaction {
            source,
            asset_name: asset_name.to_owned(),
            asset_identifier: asset_identifier.to_owned(),
            asset_type,
            txn_type,
            date,
            units: None,
            price_per_unit: None,
            amount_inr: 0.0,
            charges_inr: 0.0,
            txn_id: String::new(),
            former_txn_id: None,
            lot_id: None,
            notes: None,
            isin: None,
            exchange: None,
            mfapi_scheme_code: None,
            scheme_category: None,
            asset_class: None,
            forex_rate: None,
            stated_amount_inr: None,
            stated_units: None,
            holder_pan: None,
            split_ratio: None,
        }
    }
}

/// A fund's closing balance as a CAS states it.
#[derive(Clone, PartialEq)]
pub struct ParsedFundSnapshot {
    pub isin: String,
    pub asset_name: String,
    /// The NAV date.
    pub date: Date,
    pub closing_units: f64,
    /// Rupees per unit.
    pub nav_price_inr: f64,
    pub market_value_inr: f64,
    /// Cost basis.
    pub total_cost_inr: f64,
    pub holder_pan: Option<String>,
}

/// The terms printed on a fixed deposit advice.
#[derive(Clone, PartialEq)]
pub struct ParsedDeposit {
    pub bank: String,
    pub account: String,
    pub principal_inr: f64,
    pub rate_pct: f64,
    pub start_date: Date,
    pub maturity_date: Date,
    pub maturity_inr: f64,
    pub compounding: Compounding,
}

impl ParsedDeposit {
    /// A renewal keeps the account number but is a new deposit, so the start date is part
    /// of the identifier.
    pub fn identifier(&self) -> String {
        format!("{}:{}:{}", self.bank, self.account, self.start_date)
    }
}

/// Units of one holding at the end of a statement, as printed.
#[derive(Clone, Debug, PartialEq)]
pub struct ClosingUnits {
    pub name: String,
    pub day: Date,
    pub units: f64,
}

/// Balances printed on an EPF passbook, which cover its rows up to `day`.
#[derive(Clone, PartialEq)]
pub struct EpfClosing {
    pub account: String,
    pub day: Date,
    /// Employee and employer together.
    pub epf_inr: f64,
    pub pension_inr: f64,
    /// False when printed before the interest of its year was credited.
    pub with_interest: bool,
}

/// Units of one security in a demat or broker account, as printed.
#[derive(Clone, Debug, PartialEq)]
pub struct DematHolding {
    /// The ISIN, or for a Paasa snapshot the ticker.
    pub isin: String,
    pub name: String,
    pub day: Date,
    pub units: f64,
}

/// What a file came to (`ImportResult`). Debug output gives counts only: messages and IDs
/// can quote the file.
#[derive(Clone, PartialEq)]
pub struct ImportResult {
    pub source: Source,
    pub transactions: Vec<ParsedTransaction>,
    pub snapshots: Vec<ParsedFundSnapshot>,
    pub errors: Vec<String>,
    /// Something may be wrong.
    pub warnings: Vec<String>,
    /// Warnings, and what a trial import showed.
    pub risks: Vec<String>,
    /// Worth showing; nothing wrong.
    pub notices: Vec<String>,
    /// Shown with what a trial import showed.
    pub notes: Vec<String>,
    pub duplicate_count: usize,
    /// Every parsed ID before deduplication. Snapshot sources tell rows that are unchanged
    /// (skipped, still current) from stale ones (absent, to prune) by it.
    pub all_txn_ids: Vec<String>,
    /// CAS only: (id of a stored row, the same row as read now), refreshed in place.
    pub superseded: Vec<(i64, ParsedTransaction)>,
    /// Rows left out because their ID is already stored.
    pub recognised: Vec<ParsedTransaction>,
    /// NPS only.
    pub closing_units: Vec<ClosingUnits>,
    /// EPF only.
    pub epf_closing: Option<EpfClosing>,
    /// CDSL only: compared with the tracker, never imported.
    pub demat: Vec<DematHolding>,
    /// Paasa snapshot: the account's holdings, compared with the trades stored.
    pub account: Vec<DematHolding>,
    pub statement_start: Option<Date>,
    /// Fidelity only: the share the file is about.
    pub ticker: String,
    /// Fidelity only: whether another file may settle its warnings.
    pub needs_another_file: bool,
    /// FD advices only.
    pub deposit: Option<ParsedDeposit>,
    /// FD advices only: the stored deposit the advice is about, if there is one.
    pub deposit_asset_id: Option<i64>,
    /// First and last transaction dates in the file, duplicates included.
    pub period_start: Option<Date>,
    pub period_end: Option<Date>,
    pub closing_valuation_inr: Option<f64>,
    pub closing_valuation_date: Option<Date>,
    pub closing_valuation_source: Option<String>,
    pub closing_valuation_notes: Option<String>,
}

impl ImportResult {
    /// An empty result for `source`.
    pub fn new(source: Source) -> ImportResult {
        ImportResult {
            source,
            transactions: Vec::new(),
            snapshots: Vec::new(),
            errors: Vec::new(),
            warnings: Vec::new(),
            risks: Vec::new(),
            notices: Vec::new(),
            notes: Vec::new(),
            duplicate_count: 0,
            all_txn_ids: Vec::new(),
            superseded: Vec::new(),
            recognised: Vec::new(),
            closing_units: Vec::new(),
            epf_closing: None,
            demat: Vec::new(),
            account: Vec::new(),
            statement_start: None,
            ticker: String::new(),
            needs_another_file: false,
            deposit: None,
            deposit_asset_id: None,
            period_start: None,
            period_end: None,
            closing_valuation_inr: None,
            closing_valuation_date: None,
            closing_valuation_source: None,
            closing_valuation_notes: None,
        }
    }
}

/// Months a conversion needs a rate for, and the months given (`required_inputs`).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct MonthHints {
    pub required_months: Vec<String>,
    pub provided_months: Vec<String>,
}

/// What an importer's check of its own result found (`ValidationResult`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validation {
    pub is_valid: bool,
    /// Shown to the user.
    pub errors: Vec<String>,
    /// What the user can add to put it right.
    pub required_inputs: Option<MonthHints>,
}

impl Validation {
    /// Nothing wrong.
    pub fn ok() -> Validation {
        Validation {
            is_valid: true,
            errors: Vec::new(),
            required_inputs: None,
        }
    }

    /// Failed with one message.
    pub fn failed(error: impl Into<String>, required_inputs: Option<MonthHints>) -> Validation {
        Validation {
            is_valid: false,
            errors: vec![error.into()],
            required_inputs,
        }
    }
}

/// Debug output leaves out PANs and account numbers, which are read from the user's files
/// and would otherwise reach logs.
macro_rules! debug_without {
    ($($name:ident { $($field:ident),* })*) => {$(
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($name))$(.field(stringify!($field), &self.$field))*.finish_non_exhaustive()
            }
        }
    )*};
}

debug_without! {
    ParsedTransaction { source, asset_name, asset_identifier, asset_type, txn_type, date, units, price_per_unit, amount_inr, charges_inr, txn_id }
    ParsedFundSnapshot { isin, asset_name, date, closing_units, nav_price_inr, market_value_inr, total_cost_inr }
    ParsedDeposit { bank, principal_inr, rate_pct, start_date, maturity_date, maturity_inr, compounding }
    EpfClosing { day, epf_inr, pension_inr, with_interest }
}

impl std::fmt::Debug for ImportResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportResult")
            .field("source", &self.source)
            .field("transactions", &self.transactions.len())
            .field("snapshots", &self.snapshots.len())
            .field("errors", &self.errors.len())
            .field("warnings", &self.warnings.len())
            .field("duplicate_count", &self.duplicate_count)
            .finish_non_exhaustive()
    }
}

/// The most bytes of messages of one kind kept for a file.
const MAX_MESSAGES: usize = 1 << 20;
/// The most characters of one message: a message can quote a cell, and a cell can be long.
const MAX_MESSAGE: usize = 2000;

/// Keeps a file's messages to a size the screen can show: each cut to [`MAX_MESSAGE`]
/// characters, and the list to [`MAX_MESSAGES`] bytes, with a last line counting the rest.
/// Python kept every message whole.
pub(crate) fn cap_messages(list: &mut Vec<String>) {
    let mut bytes = 0;
    let mut kept = 0;
    for message in list.iter_mut() {
        if let Some((cut, _)) = message.char_indices().nth(MAX_MESSAGE) {
            message.truncate(cut);
            message.push('\u{2026}');
        }
        if bytes + message.len() > MAX_MESSAGES {
            break;
        }
        bytes += message.len();
        kept += 1;
    }
    let dropped = list.len() - kept;
    if dropped > 0 {
        list.truncate(kept);
        list.push(format!("\u{2026} and {dropped} more not shown"));
    }
}
