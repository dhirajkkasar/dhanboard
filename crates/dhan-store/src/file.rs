//! Database files are private: they hold PANs, account numbers and balances.

use std::fs::OpenOptions;
use std::io;
use std::path::Path;

/// Makes an empty file at `path` that only its owner can read and write. With `fresh`, a
/// file already there is an error; without, it is left as it is.
///
/// # Errors
/// What the file system says, `AlreadyExists` included when `fresh`.
pub(crate) fn create_private(path: &Path, fresh: bool) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && !fresh => Ok(()),
        Err(e) => Err(e),
    }
}
