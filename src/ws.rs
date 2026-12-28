//! Minimal WebSocket client (RFC 6455) over plain TCP or TLS (rustls).
//!
//! Runs the socket in a background thread so reads/writes never block the game
//! loop: callers send text frames through a channel and receive parsed text /
//! binary messages. Used for the bonk.io game-server socket.io connection
//! (`/socket.io/?EIO=3&transport=websocket`).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum WsEvent {
    Opened,
    Text(String),
    Binary(Vec<u8>),
    Closed(String),
    Error(String),
}

enum Cmd {
    Text(String),
    Close,
}

pub struct WsClient {
    cmd_tx: Sender<Cmd>,
    ev_rx: Receiver<WsEvent>,
}

impl WsClient {
    /// Connect to a `ws://` or `wss://` URL. Waits for the HTTP upgrade to
    /// complete (or fail) before returning.
    pub fn connect(url: &str) -> Result<Self, String> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();
        let (ev_tx, ev_rx) = mpsc::channel::<WsEvent>();
        let url = url.to_string();
        let ev_tx_thread = ev_tx.clone();
        thread::spawn(move || {
            let res = run_socket(&url, cmd_rx, ev_tx_thread.clone());
            if let Err(e) = res {
                let _ = ev_tx_thread.send(WsEvent::Error(e));
            }
        });
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("websocket connect timeout".into());
            }
            match ev_rx.recv_timeout(left.min(Duration::from_millis(250))) {
                Ok(WsEvent::Opened) => {
                    return Ok(Self { cmd_tx, ev_rx });
                }
                Ok(WsEvent::Error(e)) | Ok(WsEvent::Closed(e)) => return Err(e),
                Ok(_) => continue,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return Err("websocket thread ended".into()),
            }
        }
    }

    pub fn send_text(&self, s: impl Into<String>) {
        let _ = self.cmd_tx.send(Cmd::Text(s.into()));
    }

    pub fn close(&self) {
        let _ = self.cmd_tx.send(Cmd::Close);
    }

    pub fn try_recv(&self) -> Option<WsEvent> {
        match self.ev_rx.try_recv() {
            Ok(e) => Some(e),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => None,
        }
    }

    pub fn recv_timeout(&self, d: Duration) -> Option<WsEvent> {
        self.ev_rx.recv_timeout(d).ok()
    }
}

// ---------------------------------------------------------------------------
// TLS / connection abstraction
// ---------------------------------------------------------------------------

#[allow(deprecated)]
fn tls_config() -> Arc<rustls::ClientConfig> {
    static CFG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let provider = rustls::crypto::ring::default_provider();
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .expect("ring provider supports default TLS versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Arc::new(cfg)
    })
    .clone()
}

enum Conn {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Conn::Plain(s) => s.read(buf),
            Conn::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Conn::Plain(s) => s.write(buf),
            Conn::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Conn::Plain(s) => s.flush(),
            Conn::Tls(s) => s.flush(),
        }
    }
}

struct ParsedUrl {
    tls: bool,
    host: String,
    port: u16,
    path: String,
}

fn parse_url(url: &str) -> Result<ParsedUrl, String> {
    let (tls, rest) = if let Some(r) = url.strip_prefix("wss://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("ws://") {
        (false, r)
    } else if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("unsupported websocket url: {}", url));
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (
            h.to_string(),
            p.parse::<u16>()
                .map_err(|_| format!("bad port in {}", url))?,
        ),
        None => (hostport.to_string(), if tls { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err(format!("missing host in {}", url));
    }
    Ok(ParsedUrl {
        tls,
        host,
        port,
        path,
    })
}

fn connect_tcp(host: &str, port: u16) -> Result<TcpStream, String> {
    let addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("resolve {}:{}: {}", host, port, e))?
        .collect();
    let mut last = None;
    for a in addrs {
        match TcpStream::connect_timeout(&a, Duration::from_secs(10)) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(format!(
        "connect {}:{}: {}",
        host,
        port,
        last.map(|e| e.to_string())
            .unwrap_or_else(|| "no address".into())
    ))
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x1234_5678);
    let mut x = nanos ^ (std::process::id() as u64) << 32 ^ 0x9e37_79b9_7f4a_7c15;
    let mut out = [0u8; N];
    for b in &mut out {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = (x & 0xff) as u8;
    }
    if out.iter().all(|&b| b == 0) {
        out[0] = 1;
    }
    out
}

fn run_socket(url: &str, cmd_rx: Receiver<Cmd>, ev_tx: Sender<WsEvent>) -> Result<(), String> {
    let u = parse_url(url)?;
    let tcp = connect_tcp(&u.host, u.port)?;
    let _ = tcp.set_read_timeout(Some(Duration::from_millis(10)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(10)));
    let mut conn = if u.tls {
        let server_name = rustls::pki_types::ServerName::try_from(u.host.clone())
            .map_err(|e| format!("tls server name: {}", e))?;
        let cfg = tls_config();
        let tls = rustls::ClientConnection::new(cfg, server_name)
            .map_err(|e| format!("tls init: {}", e))?;
        Conn::Tls(Box::new(rustls::StreamOwned::new(tls, tcp)))
    } else {
        Conn::Plain(tcp)
    };

    // HTTP upgrade handshake.
    let key_bytes = random_bytes::<16>();
    let key = base64_encode(&key_bytes);
    let host_header = if u.port == if u.tls { 443 } else { 80 } {
        u.host.clone()
    } else {
        format!("{}:{}", u.host, u.port)
    };
    let req = format!(
        "GET {} HTTP/1.1\r\n\
         Host: {}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: {}\r\n\
         Sec-WebSocket-Version: 13\r\n\
         Origin: https://bonk.io\r\n\
         User-Agent: Mozilla/5.0 (X11; Linux x86_64) bonk-game\r\n\
         \r\n",
        u.path, host_header, key
    );
    // Retry write/read on timeouts (TLS handshake may need multiple rounds).
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut sent = 0usize;
    while sent < req.len() {
        match conn.write(&req.as_bytes()[sent..]) {
            Ok(n) => sent += n,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                if Instant::now() >= deadline {
                    return Err("websocket handshake write timeout".into());
                }
            }
            Err(e) => return Err(format!("websocket handshake write: {}", e)),
        }
    }
    let _ = conn.flush();

    let mut pending: Vec<u8> = Vec::new();
    let header_end = loop {
        if let Some(pos) = find_crlfcrlf(&pending) {
            break pos;
        }
        if Instant::now() >= deadline {
            return Err("websocket handshake timeout".into());
        }
        let mut tmp = [0u8; 2048];
        match conn.read(&mut tmp) {
            Ok(0) => return Err("connection closed during handshake".into()),
            Ok(n) => pending.extend_from_slice(&tmp[..n]),
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) => return Err(format!("websocket handshake read: {}", e)),
        }
    };
    let header = String::from_utf8_lossy(&pending[..header_end]).into_owned();
    let status_line = header.lines().next().unwrap_or("");
    if !status_line.contains(" 101") {
        return Err(format!(
            "websocket upgrade rejected: {}",
            status_line.trim()
        ));
    }
    pending.drain(..header_end + 4);
    let _ = ev_tx.send(WsEvent::Opened);

    let mut fragments: Vec<u8> = Vec::new();
    let mut frag_opcode: u8 = 0;
    loop {
        // Outgoing commands.
        loop {
            match cmd_rx.try_recv() {
                Ok(Cmd::Text(s)) => {
                    if let Err(e) = write_frame(&mut conn, 0x1, s.as_bytes()) {
                        let _ = ev_tx.send(WsEvent::Error(e.clone()));
                        return Err(e);
                    }
                }
                Ok(Cmd::Close) => {
                    let _ = write_frame(&mut conn, 0x8, &[]);
                    let _ = ev_tx.send(WsEvent::Closed("closed".into()));
                    return Ok(());
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        }

        // Incoming frames.
        match read_frame(&mut conn, &mut pending) {
            Ok(Some((fin, opcode, payload))) => match opcode {
                0x0 => {
                    fragments.extend_from_slice(&payload);
                    if fin {
                        let full = std::mem::take(&mut fragments);
                        emit_message(&ev_tx, frag_opcode, full);
                        frag_opcode = 0;
                    }
                }
                0x1 | 0x2 => {
                    if fin {
                        emit_message(&ev_tx, opcode, payload);
                    } else {
                        frag_opcode = opcode;
                        fragments = payload;
                    }
                }
                0x8 => {
                    let _ = write_frame(&mut conn, 0x8, &[]);
                    let _ = ev_tx.send(WsEvent::Closed("server closed".into()));
                    return Ok(());
                }
                0x9 => {
                    let _ = write_frame(&mut conn, 0xA, &payload);
                }
                0xA => {}
                _ => {}
            },
            Ok(None) => {}
            Err(e) => {
                if !e.contains("timeout") && !e.contains("WouldBlock") {
                    let _ = ev_tx.send(WsEvent::Closed(e.clone()));
                    return Err(e);
                }
            }
        }
    }
}

fn emit_message(ev_tx: &Sender<WsEvent>, opcode: u8, payload: Vec<u8>) {
    if opcode == 0x1 {
        match String::from_utf8(payload) {
            Ok(s) => {
                let _ = ev_tx.send(WsEvent::Text(s));
            }
            Err(e) => {
                let _ = ev_tx.send(WsEvent::Text(
                    String::from_utf8_lossy(e.as_bytes()).into_owned(),
                ));
            }
        }
    } else {
        let _ = ev_tx.send(WsEvent::Binary(payload));
    }
}

fn find_crlfcrlf(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn read_frame(conn: &mut Conn, buf: &mut Vec<u8>) -> Result<Option<(bool, u8, Vec<u8>)>, String> {
    loop {
        if let Some(frame) = parse_frame(buf)? {
            return Ok(Some(frame));
        }
        let mut tmp = [0u8; 4096];
        match conn.read(&mut tmp) {
            Ok(0) => return Err("connection closed".into()),
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Ok(None);
            }
            Err(e) => return Err(format!("websocket read: {}", e)),
        }
    }
}

fn parse_frame(buf: &mut Vec<u8>) -> Result<Option<(bool, u8, Vec<u8>)>, String> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let b0 = buf[0];
    let b1 = buf[1];
    let fin = b0 & 0x80 != 0;
    let opcode = b0 & 0x0f;
    let masked = b1 & 0x80 != 0;
    let len7 = (b1 & 0x7f) as usize;
    let mut off = 2usize;
    let len: usize = if len7 < 126 {
        len7
    } else if len7 == 126 {
        if buf.len() < off + 2 {
            return Ok(None);
        }
        let n = u16::from_be_bytes([buf[off], buf[off + 1]]) as usize;
        off += 2;
        n
    } else {
        if buf.len() < off + 8 {
            return Ok(None);
        }
        let mut b = [0u8; 8];
        b.copy_from_slice(&buf[off..off + 8]);
        off += 8;
        u64::from_be_bytes(b) as usize
    };
    let mask = if masked {
        if buf.len() < off + 4 {
            return Ok(None);
        }
        let m = [buf[off], buf[off + 1], buf[off + 2], buf[off + 3]];
        off += 4;
        Some(m)
    } else {
        None
    };
    if len > 16 * 1024 * 1024 {
        return Err("websocket frame too large".into());
    }
    if buf.len() < off + len {
        return Ok(None);
    }
    let mut payload = buf[off..off + len].to_vec();
    if let Some(m) = mask {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= m[i % 4];
        }
    }
    buf.drain(..off + len);
    Ok(Some((fin, opcode, payload)))
}

fn write_frame(conn: &mut Conn, opcode: u8, payload: &[u8]) -> Result<(), String> {
    let frame = encode_client_frame(opcode, payload);
    let mut sent = 0usize;
    while sent < frame.len() {
        match conn.write(&frame[sent..]) {
            Ok(n) => sent += n,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) => return Err(format!("websocket write: {}", e)),
        }
    }
    let _ = conn.flush();
    Ok(())
}

pub fn encode_client_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | (opcode & 0x0f));
    let len = payload.len();
    if len < 126 {
        out.push(0x80 | len as u8);
    } else if len <= 0xffff {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    let mask = random_bytes::<4>();
    out.extend_from_slice(&mask);
    for (i, b) in payload.iter().enumerate() {
        out.push(b ^ mask[i % 4]);
    }
    out
}

fn base64_encode(data: &[u8]) -> String {
    const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i < data.len() {
        let a = data[i] as u32;
        let b = if i + 1 < data.len() {
            data[i + 1] as u32
        } else {
            0
        };
        let c = if i + 2 < data.len() {
            data[i + 2] as u32
        } else {
            0
        };
        let n = (a << 16) | (b << 8) | c;
        out.push(B64[((n >> 18) & 63) as usize] as char);
        out.push(B64[((n >> 12) & 63) as usize] as char);
        out.push(if i + 1 < data.len() {
            B64[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if i + 2 < data.len() {
            B64[(n & 63) as usize] as char
        } else {
            '='
        });
        i += 3;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_frame_is_masked() {
        let f = encode_client_frame(0x1, b"hello");
        assert_eq!(f[0], 0x81);
        assert_eq!(f[1] & 0x80, 0x80);
        assert_eq!(f[1] & 0x7f, 5);
        let mask = [f[2], f[3], f[4], f[5]];
        let decoded: Vec<u8> = f[6..]
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ mask[i % 4])
            .collect();
        assert_eq!(decoded, b"hello");
    }

    #[test]
    fn parses_unmasked_text_frame() {
        let mut buf = vec![0x81, 5, b'h', b'e', b'l', b'l', b'o'];
        let (fin, op, payload) = parse_frame(&mut buf).unwrap().unwrap();
        assert!(fin);
        assert_eq!(op, 1);
        assert_eq!(payload, b"hello");
        assert!(buf.is_empty());
    }

    #[test]
    fn url_parsing() {
        let u = parse_url("wss://river1.bonk.io/socket.io/?EIO=3&transport=websocket").unwrap();
        assert!(u.tls);
        assert_eq!(u.host, "river1.bonk.io");
        assert_eq!(u.port, 443);
        assert_eq!(u.path, "/socket.io/?EIO=3&transport=websocket");
    }
}
