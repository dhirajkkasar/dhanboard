//! A statement chosen in the browser: told by its content, as the mailbox tells it, so
//! nobody has to say what it is. Read and tried on a copy; nothing is saved here.

use dhan_importers::ImportOptions;
use dhan_importers::inbox::identify::{LOCKED, NOT_A_MEMBER, UNCLEAR, UNKNOWN_HOLDER};
use dhan_importers::inbox::{IMPORTABLE, Opened, Person, file_kind, find_member, open_file};
use dhan_ports::{Store, TrialCopy};
use serde::Serialize;
use serde_json::json;

use super::commit::Preview;
use super::service::{FileToRead, ImportService};
use crate::error::{ServiceError, ServiceResult};

/// A file, whose it is, and what the person typed for it. Debug output leaves out what can
/// be private.
#[derive(Clone, Copy)]
pub struct ChosenFile<'a> {
    pub filename: &'a str,
    pub content: &'a [u8],
    pub member_id: i64,
    /// Opens this file only; it is not kept.
    pub password: Option<&'a str>,
    /// The share's symbol, for a file that does not say it.
    pub share: Option<&'a str>,
}

impl std::fmt::Debug for ChosenFile<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChosenFile")
            .field("bytes", &self.content.len())
            .field("member_id", &self.member_id)
            .finish_non_exhaustive()
    }
}

/// What the file is, and what it would add.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChosenPreview {
    /// The importer's source name, such as `cas`.
    pub kind: String,
    #[serde(flatten)]
    pub preview: Preview,
}

/// The format a file's name gives it.
pub(crate) fn format_of(filename: &str) -> &'static str {
    // By the name's end, as the file's kind was told from it: `x.pdf/` is no PDF.
    let name = dhan_pytext::lower(filename);
    match name.rsplit_once('.').map(|(_, ext)| ext) {
        Some("pdf") => "pdf",
        Some("txt") => "txt",
        _ => "csv",
    }
}

impl<S: Store + TrialCopy> ImportService<S> {
    /// Opens a file, tells what it is, and previews it for the member.
    ///
    /// # Errors
    /// `NotFound` for an unknown member; `PasswordNeeded` and `ShareNeeded` when the person
    /// has to type that; `Invalid` when the app cannot read the file or it is someone else's.
    pub fn preview_chosen(&self, file: &ChosenFile<'_>) -> ServiceResult<ChosenPreview> {
        let people = self.household()?;
        if !people.iter().any(|p| p.id == file.member_id) {
            return Err(ServiceError::NotFound("That person is not here.".into()));
        }
        let opened = open(file, &people)?;
        let kind = file_kind(file.filename, &opened.text)
            .filter(|k| IMPORTABLE.contains(k))
            .ok_or_else(|| {
                ServiceError::Invalid(
                    "This is not a statement Dhanboard can read. Use the PDF or CSV file as the provider gives it.".into(),
                )
            })?;
        let doubt = whose(&opened, &people, file.member_id, kind)?;
        let fidelity = kind.starts_with("fidelity_");
        let share = file.share.map(str::trim).filter(|s| !s.is_empty());
        if fidelity && share.is_none() {
            return Err(ServiceError::ShareNeeded(
                "This file does not say which share it is about. Type its symbol, such as AMZN."
                    .into(),
            ));
        }
        let preview = self.preview_doubting(
            &FileToRead {
                source: kind,
                format: format_of(file.filename),
                content: &opened.content,
                member_id: Some(file.member_id),
                options: ImportOptions {
                    filename: file.filename.to_owned(),
                    user_inputs: share
                        .filter(|_| fidelity)
                        .map(|s| json!({"ticker": dhan_pytext::upper(s)}).to_string()),
                },
                subject: None,
            },
            doubt,
        )?;
        Ok(ChosenPreview {
            kind: kind.to_owned(),
            preview,
        })
    }

    /// The members, for the passwords made from a PAN and to tell whose a file is. Birth
    /// dates are in the secret store, which an upload does not open.
    fn household(&self) -> ServiceResult<Vec<Person>> {
        let members = self.store().read(|r| r.members())?;
        Ok(members
            .into_iter()
            .map(|m| Person {
                id: m.id,
                pan: m.pan.as_str().to_owned(),
                name: m.name.clone(),
                birth_date: None,
                addresses: Vec::new(),
            })
            .collect())
    }
}

fn open(file: &ChosenFile<'_>, people: &[Person]) -> ServiceResult<Opened> {
    open_file(file.filename, file.content, people, file.password).map_err(|e| {
        if e != LOCKED {
            return ServiceError::Invalid("This file is damaged, or is not a real PDF.".into());
        }
        ServiceError::PasswordNeeded(
            if file.password.is_some() {
                "That password does not open this PDF. The email it came with says what the password is."
            } else {
                "This PDF is locked. The email it came with says what the password is."
            }
            .into(),
        )
    })
}

/// Trade files, which never say whose they are.
const NAMELESS: [&str; 5] = [
    "zerodha",
    "ibkr",
    "fidelity_open",
    "fidelity_closed",
    "paasa_order",
];

/// Refuses a file that is certainly another person's. One in a name that is nobody's here,
/// or that names no holder, gives a doubt to accept first: names are spelled in many ways,
/// and an FD advice prints no PAN. One that names several people is a joint statement.
fn whose(
    opened: &Opened,
    people: &[Person],
    member_id: i64,
    kind: &str,
) -> ServiceResult<Option<String>> {
    let chosen = people
        .iter()
        .find(|p| p.id == member_id)
        .map_or("", |p| p.name.as_str());
    match find_member(opened, people, &[], "") {
        Ok(id) if id != member_id => {
            let name = people
                .iter()
                .find(|p| p.id == id)
                .map_or("someone else", |p| p.name.as_str());
            Err(ServiceError::Invalid(format!(
                "This statement is {name}'s. Choose {name}, then add it again."
            )))
        }
        Err(NOT_A_MEMBER) => Err(ServiceError::Invalid(
            "This statement has the PAN of someone who is not here. Add that person first.".into(),
        )),
        Err(UNKNOWN_HOLDER) => Ok(Some(format!(
            "The name on this statement is not {chosen}'s. If it is someone else's, remove it, add that person first, and choose them for it."
        ))),
        Err(UNCLEAR) if !NAMELESS.contains(&kind) => Ok(Some(format!(
            "This statement does not clearly say whose it is. Save it only if it is {chosen}'s."
        ))),
        _ => Ok(None),
    }
}
