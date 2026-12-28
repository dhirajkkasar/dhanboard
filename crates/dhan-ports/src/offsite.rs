//! A copy of the database kept elsewhere: a folder of the person's choosing (one that a
//! service such as iCloud Drive, Dropbox or `OneDrive` keeps), or Google Drive with its sign-in.

use std::fmt;

/// Where copies go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OffsitePlace {
    #[default]
    GoogleDrive,
    /// The folder `BACKUP_DIR` names.
    Folder,
}

impl OffsitePlace {
    /// The name an API answer gives it: `google_drive` or `folder`.
    pub fn key(self) -> &'static str {
        match self {
            OffsitePlace::GoogleDrive => "google_drive",
            OffsitePlace::Folder => "folder",
        }
    }
}

/// Whether the copy can be made now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OffsiteStatus {
    /// Where copies go.
    pub place: OffsitePlace,
    /// The app has what it needs: Google's client ID and secret, or a folder.
    pub configured: bool,
    /// A copy can be made with nobody there: a Google sign-in is kept, or (a folder) always.
    pub signed_in: bool,
    /// Why not, when either is false; safe to show.
    pub message: Option<String>,
    /// The folder copies go to.
    pub folder: String,
    /// The account signed in, when known, so a sign-in to someone else's is noticed.
    pub account: Option<String>,
}

/// A copy made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OffsiteCopy {
    pub place: OffsitePlace,
    pub name: String,
    pub folder: String,
    /// The provider's ID of the file; in a folder, its full path.
    pub file_id: String,
}

/// Why no copy was made; messages are safe to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OffsiteError {
    /// The app is not set up for it here.
    NotSetUp(String),
    /// A person has to sign in first.
    SignInNeeded(String),
    Failed(String),
}

impl fmt::Display for OffsiteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OffsiteError::NotSetUp(m) | OffsiteError::SignInNeeded(m) | OffsiteError::Failed(m) => {
                f.write_str(m)
            }
        }
    }
}

impl std::error::Error for OffsiteError {}

/// Keeps copies of the database elsewhere.
pub trait Offsite: Send + Sync {
    fn status(&self) -> OffsiteStatus;

    /// The address where a person signs in. The provider sends the browser back to
    /// `return_to` with a `state` and a `code` for [`Offsite::finish_sign_in`].
    ///
    /// # Errors
    /// When it is not set up here.
    fn sign_in_at(&self, return_to: &str) -> Result<String, OffsiteError>;

    /// Ends a sign-in started by [`Offsite::sign_in_at`] and keeps it; the account signed in,
    /// when the provider says.
    ///
    /// # Errors
    /// When `state` names no sign-in under way, or the provider refuses the code.
    fn finish_sign_in(&self, state: &str, code: &str) -> Result<Option<String>, OffsiteError>;

    /// Copies the database, into `folder` or the configured one. A folder backup takes no
    /// other folder: a request must not choose where files are written on this computer.
    ///
    /// # Errors
    /// Why no copy was made.
    fn back_up(&self, folder: Option<&str>) -> Result<OffsiteCopy, OffsiteError>;
}
