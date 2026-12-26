//! A TLS connection to one of Google's mail servers, checked against the bundled roots, for
//! IMAP and SMTP alike.

use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

pub(crate) type Tls = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

pub(crate) const UNREACHABLE: &str =
    "Could not reach Gmail. Check the internet connection and try again.";
pub(crate) const SLOW: &str = "Gmail took too long to answer. Try again in a minute.";
pub(crate) const DROPPED: &str = "Gmail dropped the connection. Try again in a minute.";

/// What went wrong on the connection, in words safe to show.
pub(crate) fn io_problem(e: &std::io::Error) -> &'static str {
    match e.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => SLOW,
        ErrorKind::UnexpectedEof
        | ErrorKind::ConnectionReset
        | ErrorKind::ConnectionAborted
        | ErrorKind::BrokenPipe => DROPPED,
        _ if e
            .get_ref()
            .is_some_and(|inner| inner.downcast_ref::<rustls::Error>().is_some()) =>
        {
            "Could not confirm Gmail's identity, so nothing was sent. A VPN, proxy or antivirus may be in the way."
        }
        _ => UNREACHABLE,
    }
}

/// Connects to `host`, trying each of its addresses in turn as Python's
/// `create_connection` does. The certificate is checked against the bundled roots, so a
/// password goes to Google and no one else.
///
/// # Errors
/// Why it could not connect, in words safe to show.
pub(crate) fn connect(host: &str, port: u16, timeout: Duration) -> Result<Tls, &'static str> {
    let mut last = UNREACHABLE;
    let mut tcp = None;
    for addr in (host, port).to_socket_addrs().map_err(|_| UNREACHABLE)? {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(t) => {
                tcp = Some(t);
                break;
            }
            Err(e) => last = io_problem(&e),
        }
    }
    let tcp = tcp.ok_or(last)?;
    tcp.set_read_timeout(Some(timeout))
        .map_err(|e| io_problem(&e))?;
    tcp.set_write_timeout(Some(timeout))
        .map_err(|e| io_problem(&e))?;
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| UNREACHABLE)?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| UNREACHABLE)?;
    let conn = rustls::ClientConnection::new(Arc::new(config), name).map_err(|_| UNREACHABLE)?;
    Ok(rustls::StreamOwned::new(conn, tcp))
}
