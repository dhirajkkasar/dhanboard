//! Statement importers: CAS, CDSL, MF Central, NPS, EPF, PPF, FD advices, Zerodha, Fidelity,
//! IBKR, Paasa; and the tax department's statements (Form 26AS, AIS, challan receipts).
//!
//! An importer reads one kind of file into an [`ImportResult`]; the [`Pipeline`] finds it
//! in the [`Registry`], runs its check and leaves out what is already stored. Nothing here
//! touches storage: the services pass in what the deduplicator needs to know.

mod cas;
mod cdsl;
mod contract_note;
mod dedup;
mod epf;
mod fd;
mod fidelity;
mod fx;
mod ibkr;
mod importer;
pub mod inbox;
mod mf;
mod mfcentral;
mod nps;
mod nps_pdf;
mod paasa;
mod pipeline;
mod ppf;
mod pycsv;
mod registry;
mod result;
mod statements;
mod text;
mod trades;
mod zerodha;

pub use cas::{CAS_LOCKED, CasImporter, parse_cas_text};
pub use cdsl::{CDSL_ID_PREFIX, CdslImporter, LOCKED_STATEMENT, parse_cdsl_pages};
pub use contract_note::{
    ContractNote, ContractNoteImporter, NoteLayout, NoteTotal, NoteTrade, UnknownLayout,
    ZerodhaNote,
};
pub use dedup::{Deduplicator, KnownIds, StoreDeduplicator, StoredTxn, StoredTxns};
pub use epf::{EpfImporter, EpfPassbook, epf_txn_id, parse_epf_text};
pub use fd::{Bank, FdAdviceImporter, MATURITY_TOLERANCE};
pub use fidelity::{
    CLOSED_TXN_PREFIX, FidelityClosedImporter, FidelityOpenImporter, OPEN_TXN_PREFIX,
    SOLD_TXN_PREFIX,
};
pub use fx::{parse_exchange_rates_json, required_months, validate_exchange_rates};
pub use ibkr::IbkrImporter;
pub use importer::{ImportOptions, Importer};
pub use mf::{CAS_ID_PREFIX, face_value_ratio};
pub use mfcentral::{MFC_ID_PREFIX, MfCentralImporter, parse_mfcentral_pages};
pub use nps::NpsImporter;
pub use nps_pdf::{NpsPdfImporter, parse_nps_pages};
pub use paasa::{
    PAASA_ID_PREFIX, PaasaOrderImporter, PaasaSnapshotImporter, parse_paasa_snapshot_text,
};
pub use pipeline::{ImportError, MAX_FILE_BYTES, MAX_USER_INPUTS, Pipeline};
pub use ppf::PpfImporter;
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
pub use zerodha::ZerodhaImporter;
