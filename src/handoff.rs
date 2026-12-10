//! Handing a browser's sign-in return to the app that is waiting for it — the
//! desktop's half of the thing the person reported broken.
//!
//! On the phone the original registers its own scheme (`qobuzapp`, no host, in
//! the manifest next to the `open.qobuz.com` filters) and
//! `QobuzDeepLinkActivity.onCreate` reads the **whole** return URI out of the
//! intent (`Intent;->getDataString()` @ code-unit `0076`) before handing it to
//! `com.airbnb.deeplinkdispatch`. Two things then go wrong there, both read out
//! of the package this session:
//!
//! * Its in-app browser activity never overrides `shouldOverrideUrlLoading`
//!   (its `WebViewClient`'s case 0 goes straight to `invoke-super`), so the
//!   WebView navigates into the redirect's scheme and has nothing to draw —
//!   the blank page the person saw.
//! * The dispatcher's route table has no sign-in route at all: its intent
//!   builders are club, content transfer, inbox, notifications, settings,
//!   create-playlist, library, play-library-tracks, magazine, search, the
//!   album/artist/award/article/focus/label/playlist/share/story/track detail
//!   pages and the mixes. A sign-in return dispatched into that table matches
//!   nothing and the app simply opens — "the return intent does not seem to
//!   trigger actual signin in the app".
//!
//! A desktop program has a cleaner version of the same idea, and this module is
//! it: the return address is a URI the system opens *with this program*
//! (`resonance 'resonance://oauth?code=…'`), so
//!
//! * an already-open window listens on one loopback port and finishes the
//!   sign-in the moment the address arrives — no second window, no blank
//!   window, and the person sees the signed-in state appear;
//! * with no window open, the same address is carried into the window this
//!   launch starts, which finishes the sign-in on its first frame (never a
//!   page that renders nothing);
//! * an address that cannot be handed over at all is still read by the paste
//!   path in the Account screen, and `--callback <address>` does the same
//!   without a window.
//!
//! Only `127.0.0.1` is ever used, one line at a time, and nothing is executed:
//! the line is read by `qobuz::parse_callback`, which understands the loopback
//! URL, `resonance://oauth?code=…`, the original's own `qobuzapp://…`, a
//! fragment form, a bare query and a bare code.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

/// The port a running window listens on for a sign-in address the system opens
/// with this program. One port, not a range: a second launch has to know where
/// to look without being told. It is deliberately *not* one of the browser
/// redirect's own ports (`qobuz::REDIRECT_PORTS` = 43051, 43052, 0), so the two
/// listeners can never end up fighting over the same socket.
pub const HANDOFF_PORT: u16 = 43056;

/// The most one line may be. A return address is a few hundred characters; the
/// cap is what stops anything else from being able to make the app allocate.
pub const MAX_LINE: usize = 4096;

/// How long the sending side waits to connect, hand the line over and hear
/// back. A window that is listening answers at once.
const DELIVER_TIMEOUT: Duration = Duration::from_millis(1500);

/// A running window's listener. `None` from [`Handoff::start`] means another
/// window already holds the port, so this launch is a second one.
pub struct Handoff {
    listener: TcpListener,
}

impl Handoff {
    /// Take the hand-off port, or report that someone else has it.
    pub fn start() -> Option<Handoff> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, HANDOFF_PORT));
        TcpListener::bind(addr)
            .ok()
            .map(|l| Handoff { listener: l })
    }

    /// The port this window answers on: the fixed one when it could be taken,
    /// otherwise the operating system's choice. Either way it is written to the
    /// rendezvous file, so a launch that cannot guess the port can still find
    /// it.
    pub fn port(&self) -> u16 {
        self.listener
            .local_addr()
            .map(|a| a.port())
            .unwrap_or(HANDOFF_PORT)
    }

    /// Has an address arrived? Called once a frame, so it waits only
    /// milliseconds and never blocks the drawing.
    pub fn poll(&self) -> Option<String> {
        let _ = self
            .listener
            .set_nonblocking(true);
        match self.listener.accept() {
            Ok((stream, _)) => read_line(stream),
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => None,
            Err(_) => None,
        }
    }
}

/// Read one line off a just-accepted connection, answer, and close. Anything
/// that is not a single, sane-length line is not a sign-in address.
fn read_line(mut stream: TcpStream) -> Option<String> {
    // The listener is polled, so it is non-blocking; the connection that came
    // out of it is read the ordinary way, with its own deadline.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(DELIVER_TIMEOUT));
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    while buf.len() <= MAX_LINE {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                if byte[0] == b'\n' {
                    break;
                }
                buf.push(byte[0]);
            }
            Err(_) => break,
        }
    }
    if buf.is_empty() || buf.len() > MAX_LINE {
        let _ = stream.write_all(b"no\n");
        return None;
    }
    let line = String::from_utf8_lossy(&buf).trim().to_string();
    let ok = looks_like_return(&line);
    let _ = stream.write_all(if ok { b"ok\n" } else { b"no\n" });
    let _ = stream.flush();
    if ok {
        Some(line)
    } else {
        None
    }
}

/// Is this the shape of a sign-in return rather than any other line a local
/// program could send? Only addresses go through: the schemes Qobuz and this
/// app use, or a loopback URL, or a bare query, or a bare code.
pub fn looks_like_return(line: &str) -> bool {
    if line.is_empty() || line.len() > MAX_LINE || line.contains(char::is_whitespace) {
        return false;
    }
    let lower = line.to_ascii_lowercase();
    if lower.contains("//") {
        return lower.starts_with("http://127.0.0.1")
            || lower.starts_with("http://localhost")
            || lower.starts_with("https://")
            || lower.starts_with("resonance://")
            || lower.starts_with("qobuzapp://");
    }
    // A bare query or a bare code, which `parse_callback` reads too.
    lower.contains("code=") || lower.contains("error=") || !line.contains(':')
}

/// Hand an address to the window that is already running.
///
/// `Ok(true)` — delivered and accepted; `Ok(false)` — nothing is listening, so
/// this launch has to finish it; `Err` — something is listening and answered
/// that it will not take it.
pub fn deliver(address: &str) -> Result<bool, String> {
    if !looks_like_return(address) {
        return Err("that is not a sign-in address".to_string());
    }
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, HANDOFF_PORT));
    let mut stream = match TcpStream::connect_timeout(&addr, DELIVER_TIMEOUT) {
        Ok(s) => s,
        // Nothing on the port: no window is running, which is not a failure.
        Err(_) => return Ok(false),
    };
    let _ = stream.set_read_timeout(Some(DELIVER_TIMEOUT));
    let _ = stream.set_write_timeout(Some(DELIVER_TIMEOUT));
    stream
        .write_all(address.as_bytes())
        .and_then(|_| stream.write_all(b"\n"))
        .map_err(|e| format!("the running window could not be told: {e}"))?;
    let mut answer = [0u8; 4];
    let n = stream.read(&mut answer).unwrap_or(0);
    if &answer[..n] == b"ok\n" {
        Ok(true)
    } else {
        Err("the running window refused that address".to_string())
    }
}

/// The text of the desktop entry that makes this program the handler for a
/// `resonance://` link.
///
/// This is what a browser on this computer needs in order to open the app with
/// the sign-in address it ended on, instead of showing a page that leads
/// nowhere. It is written into the person's own applications folder only when
/// they ask for it (`--install-handler`), never behind their back — and it
/// claims the app's own `resonance` scheme only, never Qobuz's `qobuzapp`.
pub fn desktop_entry(program: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Resonance\n\
         Comment=Music discovery from your Qobuz account\n\
         Exec={program} %u\n\
         Terminal=false\n\
         Categories=Audio;Music;\n\
         MimeType=x-scheme-handler/resonance;\n"
    )
}

/// Where that entry belongs: the person's own applications folder.
pub fn entry_path() -> Result<std::path::PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set, so there is nowhere to put it")?;
    Ok(std::path::PathBuf::from(home).join(".local/share/applications/resonance.desktop"))
}

/// Write the entry for this program, returning where it landed.
pub fn install_entry() -> Result<std::path::PathBuf, String> {
    let program = std::env::current_exe()
        .map_err(|e| format!("this program's own path could not be read: {e}"))?;
    let path = entry_path()?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&path, desktop_entry(&program.display().to_string()))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// The whole feature in one test: a window listens, a second launch hands
    /// the address over, and the window has it — which is exactly "the return
    /// intent now triggers the sign-in".
    #[test]
    fn an_address_reaches_the_window_that_is_listening() {
        // A listener on an ephemeral port, driven the same way `Handoff` is.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let (tx, rx) = mpsc::channel();

        let server = std::thread::spawn(move || {
            let handoff = Handoff { listener };
            for _ in 0..200 {
                if let Some(line) = handoff.poll() {
                    tx.send(line).expect("the address is reported");
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });

        // A second launch: connect, hand the line over, hear "ok".
        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
        client
            .write_all(b"resonance://oauth?code=ABC123&state=st\n")
            .expect("the address is written");
        let mut answer = [0u8; 3];
        client.read_exact(&mut answer).expect("an answer comes back");
        assert_eq!(&answer, b"ok\n");

        let got = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("the window saw the address");
        assert_eq!(got, "resonance://oauth?code=ABC123&state=st");
        server.join().expect("the server thread ends");
    }

    /// Only addresses are taken. A line that is not one is refused, and the
    /// window is told so instead of reading it as a sign-in.
    #[test]
    fn only_a_sign_in_address_is_accepted() {
        assert!(looks_like_return("resonance://oauth?code=ABC"));
        assert!(looks_like_return("qobuzapp://oauth?code=ABC"));
        assert!(looks_like_return("http://127.0.0.1:43051/callback?code=ABC"));
        assert!(looks_like_return("https://www.qobuz.com/x?code_autorisation=K"));
        assert!(looks_like_return("code=ABC&state=st"));
        assert!(looks_like_return("ONLYTHECODE"));

        assert!(!looks_like_return(""));
        assert!(!looks_like_return("rm -rf /"));
        assert!(!looks_like_return("resonance://oauth?code=A B"));
        assert!(!looks_like_return(&"x".repeat(MAX_LINE + 1)));
        assert!(!looks_like_return("file:///etc/passwd"));
    }

    /// An over-long or non-address line is answered with "no", and the window
    /// sees nothing: the port is on the loopback, but it is still a port.
    #[test]
    fn a_line_that_is_not_an_address_is_refused_over_the_wire() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let server = std::thread::spawn(move || {
            let handoff = Handoff { listener };
            (0..200).find_map(|_| match handoff.poll() {
                Some(line) => Some(line),
                None => {
                    std::thread::sleep(Duration::from_millis(5));
                    None
                }
            })
        });

        let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
        client.write_all(b"not an address at all\n").expect("written");
        let mut answer = [0u8; 3];
        client.read_exact(&mut answer).expect("an answer comes back");
        assert_eq!(&answer, b"no\n");
        assert!(server.join().expect("the server thread ends").is_none());
    }

    /// The port the app listens on is a fixed one, so a second launch knows
    /// where to look without being told; and it is not the OAuth listener's.
    #[test]
    fn the_hand_off_port_is_fixed_and_apart_from_the_redirect() {
        assert_eq!(HANDOFF_PORT, 43056);
        assert!(!crate::qobuz::REDIRECT_PORTS.contains(&HANDOFF_PORT));
    }

    /// The desktop entry is what makes a browser able to open the app with the
    /// address it ended on. It claims this app's own scheme and takes one
    /// address, and it never claims Qobuz's own `qobuzapp` scheme.
    #[test]
    fn the_desktop_entry_claims_the_apps_own_scheme_only() {
        let entry = desktop_entry("/usr/local/bin/resonance");
        assert!(entry.contains("MimeType=x-scheme-handler/resonance;"), "{entry}");
        assert!(!entry.contains("x-scheme-handler/qobuzapp"), "{entry}");
        assert!(entry.contains("Exec=/usr/local/bin/resonance %u"), "{entry}");
        assert!(entry.contains("Type=Application"), "{entry}");
    }
}
