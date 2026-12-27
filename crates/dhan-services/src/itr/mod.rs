//! Income tax returns: prepared, filled from documents, assembled, generated and kept.

pub mod archive;
pub mod json;
pub mod portfolio;
pub mod service;

pub use archive::ItrArchive;
pub use json::{Checked, GenerateResult, ItrJsonService};
pub use portfolio::{YearPortfolio, portfolio_facts};
pub use service::{
    ForeignMarket, ItrService, Readiness, available_fys, deep_merge, fill_blanks, recall_employers,
};
