//! The statements mailbox: which emails to trust, the files in them, and whose each file
//! is. Pure functions over bytes; nothing here reads the network or the disk.

pub mod identify;
pub mod message;

pub use identify::{CannotRead, IMPORTABLE, Opened, Person, file_kind, find_member, open_file};
pub use message::{
    Attachment, MessageHeader, PROVIDER_DOMAINS, attachments, distrust_reason, dkim_domains,
    mailbox, parse_header, recipients,
};

/// Whether a file name ends in an extension (given in lower case), in any case.
#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "the name is lowered first, as Python's `name.lower().endswith(...)`"
)]
fn has_ext(name: &str, ext: &str) -> bool {
    dhan_pytext::lower(name).ends_with(ext)
}
