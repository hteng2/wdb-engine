use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

fn read_http_request(stream: &mut std::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        let n = match stream.read(&mut tmp) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        buf.extend_from_slice(&tmp[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

fn write_server_frame(stream: &mut std::net::TcpStream, opcode: u8, payload: &[u8]) {
    let mut frame = vec![0x80 | opcode];
    if payload.len() < 126 {
        frame.push(payload.len() as u8);
    } else if payload.len() <= 65535 {
        frame.push(126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        frame.push(127);
        frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    frame.extend_from_slice(payload);
    let _ = stream.write_all(&frame);
}

fn try_parse_frame(pending: &mut Vec<u8>) -> Option<(u8, Vec<u8>)> {
    if pending.len() < 2 {
        return None;
    }
    let op = pending[0] & 0x0f;
    let masked = pending[1] & 0x80 != 0;
    let len7 = pending[1] & 0x7f;
    let (mut off, len) = if len7 < 126 {
        (2usize, len7 as usize)
    } else if len7 == 126 {
        if pending.len() < 4 {
            return None;
        }
        (4, u16::from_be_bytes([pending[2], pending[3]]) as usize)
    } else {
        if pending.len() < 10 {
            return None;
        }
        let mut b = [0u8; 8];
        b.copy_from_slice(&pending[2..10]);
        (10, u64::from_be_bytes(b) as usize)
    };
    let mask_off = off;
    if masked {
        if pending.len() < off + 4 {
            return None;
        }
        off += 4;
    }
    if pending.len() < off + len {
        return None;
    }
    let mut payload = pending[off..off + len].to_vec();
    if masked {
        let m = [
            pending[mask_off],
            pending[mask_off + 1],
            pending[mask_off + 2],
            pending[mask_off + 3],
        ];
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= m[i % 4];
        }
    }
    pending.drain(..off + len);
    Some((op, payload))
}

/// Minimal PeerJS broker: serves `/myapp/peerjs/id` and relays
/// OFFER/ANSWER/CANDIDATE messages between connected peers.
fn mock_broker() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let peers: Arc<Mutex<HashMap<String, std::net::TcpStream>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let ids = Arc::new(std::sync::atomic::AtomicU64::new(1));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let peers = peers.clone();
            let ids = ids.clone();
            thread::spawn(move || {
                let req = read_http_request(&mut stream);
                let first = req.lines().next().unwrap_or("").to_string();
                if first.starts_with("GET /myapp/peerjs/id") {
                    let id = format!(
                        "peer{}",
                        ids.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        id.len(),
                        id
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                    return;
                }
                if !req.to_lowercase().contains("upgrade: websocket") {
                    let _ =
                        stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                    return;
                }
                let path = first.split_whitespace().nth(1).unwrap_or("");
                let id = path
                    .split('&')
                    .find_map(|p| p.strip_prefix("id="))
                    .unwrap_or("")
                    .to_string();
                let resp = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: dummy\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                if let Ok(mut guard) = peers.lock() {
                    guard.insert(id.clone(), stream.try_clone().unwrap());
                }
                write_server_frame(&mut stream, 1, b"{\"type\":\"OPEN\"}");
                let mut pending = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => pending.extend_from_slice(&buf[..n]),
                    }
                    while let Some((op, payload)) = try_parse_frame(&mut pending) {
                        match op {
                            1 => {
                                let text = String::from_utf8_lossy(&payload).into_owned();
                                if let Ok(mut msg) = serde_json::from_str::<Value>(&text) {
                                    if let Some(dst) =
                                        msg.get("dst").and_then(Value::as_str).map(str::to_string)
                                    {
                                        msg["src"] = json!(id);
                                        let out = msg.to_string();
                                        if let Ok(mut guard) = peers.lock() {
                                            if let Some(target) = guard.get_mut(&dst) {
                                                write_server_frame(target, 1, out.as_bytes());
                                            }
                                        }
                                    }
                                }
                            }
                            8 => break,
                            9 => {
                                let mut frame = vec![0x8au8];
                                frame.push(payload.len() as u8);
                                frame.extend_from_slice(&payload);
                                let _ = stream.write_all(&frame);
                            }
                            _ => {}
                        }
                    }
                }
                if let Ok(mut guard) = peers.lock() {
                    guard.remove(&id);
                }
            });
        }
    });
    port
}

#[test]
fn peerjs_signalling_and_webrtc_loopback() {
    let port = mock_broker();
    let host = format!("127.0.0.1:{}", port);
    let mut a = P2pService::start(&host).expect("a start");
    let mut b = P2pService::start(&host).expect("b start");
    assert_ne!(a.local_id, b.local_id);
    assert!(a.signaling.is_some() && b.signaling.is_some());

    // The joining side initiates the offer to the existing peer.
    a.connect_peer(&b.local_id);
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut a_open = false;
    let mut b_open = false;
    while Instant::now() < deadline && !(a_open && b_open) {
        a.poll();
        b.poll();
        for ev in a.take_events() {
            if let P2pEvent::Open { .. } = ev {
                a_open = true;
            }
        }
        for ev in b.take_events() {
            if let P2pEvent::Open { .. } = ev {
                b_open = true;
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        a_open && b_open,
        "P2P channel did not open (a={} b={} errors={:?} / {:?})",
        a_open,
        b_open,
        a.errors,
        b.errors
    );

    let msg = json!({"i": 2, "f": 3, "c": 0});
    let bytes = crate::binarypack::encode(&msg);
    assert_eq!(a.broadcast(&bytes), 1);
    let mut got: Option<Vec<u8>> = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && got.is_none() {
        a.poll();
        b.poll();
        for ev in b.take_events() {
            if let P2pEvent::Data { data, .. } = ev {
                got = Some(data);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    let data = got.expect("no data received over P2P");
    assert_eq!(crate::binarypack::decode(&data).unwrap(), msg);

    // Reverse direction.
    let msg2 = json!({"i": 1, "f": 4, "c": 1});
    let bytes2 = crate::binarypack::encode(&msg2);
    assert_eq!(b.broadcast(&bytes2), 1);
    let mut got2: Option<Vec<u8>> = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && got2.is_none() {
        a.poll();
        b.poll();
        for ev in a.take_events() {
            if let P2pEvent::Data { data, .. } = ev {
                got2 = Some(data);
            }
        }
        thread::sleep(Duration::from_millis(10));
    }
    let data2 = got2.expect("no reverse data over P2P");
    assert_eq!(crate::binarypack::decode(&data2).unwrap(), msg2);
    a.close();
    b.close();
}
