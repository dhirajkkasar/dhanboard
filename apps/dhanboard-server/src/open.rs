//! `--open`: how a double-click starts the app. It shows the app in the browser, joins a
//! Dhanboard that is already running instead of starting a second one, and takes the next port
//! when another program has the usual one.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::process::{Command, Stdio};
use std::time::Duration;

/// How many ports are tried when none was named.
const PORTS: u16 = 10;
const WAIT: Duration = Duration::from_secs(2);

/// Who has a port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holder {
    Nobody,
    Dhanboard,
    Another,
}

/// What to do about the port.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// Listen here.
    At(SocketAddr),
    /// Dhanboard already runs here.
    Running(SocketAddr),
}

/// Finds where to listen. With `fixed`, only `wanted` will do.
pub(crate) fn find(wanted: SocketAddr, fixed: bool) -> Result<Start, String> {
    choose(wanted, fixed, holder)
}

fn choose(
    wanted: SocketAddr,
    fixed: bool,
    holder: impl Fn(SocketAddr) -> Holder,
) -> Result<Start, String> {
    let last = if fixed { 1 } else { PORTS };
    for more in 0..last {
        let Some(port) = wanted.port().checked_add(more) else {
            break;
        };
        let at = SocketAddr::new(wanted.ip(), port);
        match holder(at) {
            Holder::Nobody => return Ok(Start::At(at)),
            Holder::Dhanboard => return Ok(Start::Running(at)),
            Holder::Another => {}
        }
    }
    Err(format!(
        "Port {} is used by another program. Close it, or set PORT to another number in .env.",
        wanted.port()
    ))
}

fn holder(at: SocketAddr) -> Holder {
    let Ok(mut stream) = TcpStream::connect_timeout(&at, WAIT) else {
        return Holder::Nobody;
    };
    // Sent whole: a program that answers and closes after a first piece can lose its answer.
    let request = format!(
        "GET / HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\n\r\n",
        at.port()
    );
    let mut page = Vec::new();
    let asked = stream
        .set_read_timeout(Some(WAIT))
        .and_then(|()| stream.set_write_timeout(Some(WAIT)))
        .and_then(|()| stream.write_all(request.as_bytes()));
    if asked.is_ok() {
        // What came before an error is enough.
        let _ = stream.take(16 << 10).read_to_end(&mut page);
    }
    if String::from_utf8_lossy(&page).contains("<title>Dhanboard</title>") {
        Holder::Dhanboard
    } else {
        Holder::Another
    }
}

/// The address a browser on this computer uses.
pub(crate) fn address(at: SocketAddr) -> String {
    format!("http://localhost:{}", at.port())
}

/// Shows the app in the usual browser. When that fails, the address in the log is enough.
pub(crate) fn show(at: SocketAddr) {
    let url = address(at);
    let mut command = if cfg!(target_os = "macos") {
        Command::new("/usr/bin/open")
    } else if cfg!(windows) {
        let mut c = Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        Command::new("xdg-open")
    };
    command
        .arg(&url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match command.spawn() {
        // Waited for apart, so it does not stay behind as a finished process.
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(e) => tracing::warn!(error = %e, "open {url} in your browser"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    #[test]
    fn a_running_dhanboard_is_joined_and_another_program_passed_by() {
        let free = |_| Holder::Nobody;
        assert_eq!(choose(at(8000), false, free), Ok(Start::At(at(8000))));
        let ours = |_| Holder::Dhanboard;
        assert_eq!(choose(at(8000), true, ours), Ok(Start::Running(at(8000))));
        let busy = |a: SocketAddr| match a.port() {
            8000 | 8001 => Holder::Another,
            _ => Holder::Nobody,
        };
        assert_eq!(choose(at(8000), false, busy), Ok(Start::At(at(8002))));
        // A port the person named is the only one used.
        assert!(choose(at(8000), true, busy).unwrap_err().contains("PORT"));
        assert!(choose(at(8000), false, |_| Holder::Another).is_err());
        assert!(choose(at(u16::MAX), false, |_| Holder::Another).is_err());
    }

    /// Answers one request with `page`.
    fn serves(page: &'static str) -> SocketAddr {
        let listener = std::net::TcpListener::bind(at(0)).unwrap();
        let here = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            // All of it: closing with some unread throws the answer away on Windows.
            let mut asked = Vec::new();
            while !asked.ends_with(b"\r\n\r\n") {
                let mut some = [0_u8; 1024];
                let n = stream.read(&mut some).unwrap();
                assert_ne!(n, 0, "the request ended early");
                asked.extend_from_slice(&some[..n]);
            }
            stream.write_all(page.as_bytes()).unwrap();
        });
        here
    }

    #[test]
    fn dhanboard_is_known_by_its_page() {
        let ours = serves("HTTP/1.1 200 OK\r\n\r\n<title>Dhanboard</title>");
        assert_eq!(holder(ours), Holder::Dhanboard);
        assert_eq!(
            holder(serves("HTTP/1.1 200 OK\r\n\r\nhello")),
            Holder::Another
        );
        let gone = {
            let l = std::net::TcpListener::bind(at(0)).unwrap();
            l.local_addr().unwrap()
        };
        assert_eq!(holder(gone), Holder::Nobody);
    }
}
