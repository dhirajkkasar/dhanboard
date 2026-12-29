//! Imports: what a file read matches among what is stored, the preview, the commit and its
//! undo. Ported from `app/services/imports/`.

pub mod cas;
mod chosen;
pub mod commit;
mod post;
mod service;
pub mod statements;
pub mod trial;
pub mod us;

pub(crate) use chosen::format_of;
pub use chosen::{ChosenFile, ChosenPreview};
pub use commit::{Committed, Preview, PreviewStore};
pub use dhan_importers::{ImportOptions, MAX_FILE_BYTES, MAX_USER_INPUTS};
pub use service::{FileToRead, ImportService};

/// The holdings an import for `member_id` reads and may change: that member's, or for a file
/// imported for nobody, only holdings of nobody's. Python looked at every member's then, so
/// a file for nobody could change a member's rows (owner's decision, migration log item 12).
pub fn holdings_for(
    p: &dhan_ports::Portfolio,
    member_id: Option<i64>,
) -> Vec<&dhan_ports::Stored<dhan_domain::Asset>> {
    match member_id {
        Some(m) => p.holdings(None, Some(&[m])),
        None => p
            .holdings(None, None)
            .into_iter()
            .filter(|a| a.member_id.is_none())
            .collect(),
    }
}
