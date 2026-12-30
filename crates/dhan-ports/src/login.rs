//! Starting the server at each login.

/// Whether the server starts at login, and whether that can be changed here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoginStatus {
    /// It can be turned on and off here.
    pub available: bool,
    pub on: bool,
    /// Why not, or what to know; safe to show.
    pub note: Option<String>,
}

/// Turns starting at login on and off, from the next login: what runs now goes on.
pub trait StartAtLogin: Send + Sync {
    fn status(&self) -> LoginStatus;

    /// # Errors
    /// Why it was not changed; safe to show.
    fn set(&self, on: bool) -> Result<(), String>;
}
