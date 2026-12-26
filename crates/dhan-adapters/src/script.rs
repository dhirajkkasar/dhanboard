//! A server's side of a conversation, written ahead, for tests of the IMAP and SMTP clients.

use std::io::{Cursor, Read, Write};

/// What the server says, and what the client sent.
pub(crate) struct Script {
    pub(crate) answers: Cursor<Vec<u8>>,
    pub(crate) sent: Vec<u8>,
}

impl Script {
    pub(crate) fn new(answers: &str) -> Script {
        Script {
            answers: Cursor::new(answers.as_bytes().to_vec()),
            sent: Vec::new(),
        }
    }
}

impl Read for Script {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.answers.read(buf)
    }
}

impl Write for Script {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.sent.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
