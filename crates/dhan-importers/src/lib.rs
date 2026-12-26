//! Statement importers: CAS, CDSL, MF Central, NPS, EPF, PPF, FD advices, Zerodha, Fidelity,
//! IBKR, Paasa; and the tax department's statements (Form 26AS, AIS, challan receipts).
//!
//! An importer reads one kind of file into an [`ImportResult`]; the [`Pipeline`] finds it
//! in the [`Registry`], runs its check and leaves out what is already stored. Nothing here
//! touches storage: the services pass in what the deduplicator needs to know.

mod dedup;
mod fx;
mod importer;
mod pipeline;
mod registry;
mod result;
mod statements;
mod text;
mod trades;

pub use dedup::{Deduplicator, KnownIds, StoreDeduplicator, StoredTxn, StoredTxns};
pub use fx::{parse_exchange_rates_json, required_months, validate_exchange_rates};
pub use importer::{ImportOptions, Importer};
pub use pipeline::{ImportError, Pipeline};
pub use registry::{Entry, Make, NoImporter, Registry};
pub use result::{
    ClosingUnits, DematHolding, EpfClosing, Format, ImportResult, MonthHints, ParsedDeposit,
    ParsedFundSnapshot, ParsedTransaction, Source, Validation,
};
pub use statements::{
    StatementError, TaxStatement, parse_ais, parse_tax_statement, parse_tax_statement_text,
};
pub use text::{UNOPENABLE, pdf_text};
pub use trades::{GOLD_ETF_SYMBOLS, asset_type_of, trade_ids};
