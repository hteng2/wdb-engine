use super::*;
#[test]
fn level_matches_reference_formula() {
    let mk = |xp: u64| Account {
        xp,
        ..Account::default()
    };
    // Reference: floor(sqrt(xp) / 10) + 1.
    assert_eq!(mk(0).level(), 1);
    assert_eq!(mk(99).level(), 1);
    assert_eq!(mk(100).level(), 2);
    assert_eq!(mk(399).level(), 2);
    assert_eq!(mk(400).level(), 3);
    assert_eq!(mk(1234).level(), 4);
}

#[test]
fn room_list_sorts_friends_first_then_distance() {
    let json = serde_json::json!({
        "lat": "51.5",
        "long": "-0.1",
        "country": "GB",
        "friends": [{"roomid": 4, "name": "Bob"}],
        "rooms": [
            {"id": 1, "latitude": "51.6", "longitude": "-0.1"},
            {"id": 2, "latitude": "48.85", "longitude": "2.35"},
            {"id": 3, "latitude": "51.51", "longitude": "-0.1"},
            {"id": 4, "latitude": "40.71", "longitude": "-74.0"}
        ]
    });
    let list: RoomList = serde_json::from_value(json).unwrap();
    let sorted = list.sorted_rooms(51.5, -0.1, true);
    let ids: Vec<String> = sorted.iter().map(|r| r.id_string()).collect();
    assert_eq!(ids, vec!["4", "3", "1", "2"]);
}

#[test]
fn lat_lng_distance_matches_reference() {
    // London (51.5, -0.1) to Paris (48.85, 2.35).
    assert_eq!(lat_lng_distance(51.5, -0.1, 48.85, 2.35, false), 342.0);
    assert_eq!(lat_lng_distance(51.5, -0.1, 48.85, 2.35, true), 213.0);
}

#[test]
fn parses_login_response() {
    let av = Avatar::default().to_string();
    let json = serde_json::json!({
        "r": "success",
        "token": "tok123",
        "xp": "1234",
        "username": "Alice",
        "id": "42",
        "avatar": av,
        "avatar1": av,
        "avatar2": "",
        "activeAvatarNumber": 2,
        "controls": "",
        "friends": [],
        "legacyFriends": "",
        "rememberToken": "rem1"
    });
    let acc = Account::from_login(&json).unwrap();
    assert_eq!(acc.id, 42);
    assert_eq!(acc.username, "Alice");
    assert_eq!(acc.token, "tok123");
    assert_eq!(acc.remember_token, "rem1");
    assert_eq!(acc.active_avatar, 1);
    assert_eq!(acc.avatars.len(), 5);
}

#[test]
fn maps_login_errors() {
    let json = serde_json::json!({"r": "fail", "e": "password"});
    let err = Account::from_login(&json).unwrap_err();
    assert!(err.contains("Password incorrect"));
    let json = serde_json::json!({"r": "fail", "e": "username_fail"});
    assert!(Account::from_login(&json)
        .unwrap_err()
        .contains("No account"));
}

#[test]
fn parses_room_list() {
    let json = serde_json::json!({
        "rooms": [
            {
                "id": 8076,
                "roomname": "Test room",
                "players": 3,
                "maxplayers": 8,
                "password": 0,
                "mode_mo": "b",
                "mode_ga": "b",
                "minlevel": 0,
                "maxlevel": 999,
                "latitude": 51.5,
                "longitude": -0.1,
                "country": "GB"
            }
        ],
        "friends": [{"roomid": 8076, "name": "Bob"}],
        "lat": "51.5",
        "long": "-0.1",
        "city": "London",
        "country": "GB",
        "createserver": "river1"
    });
    let list: RoomList = serde_json::from_value(json).unwrap();
    assert_eq!(list.rooms.len(), 1);
    assert_eq!(list.rooms[0].roomname, "Test room");
    assert_eq!(list.rooms[0].players_u32(), 3);
    assert_eq!(list.rooms[0].maxplayers_u32(), 8);
    assert!(!list.rooms[0].password_required());
    assert_eq!(list.rooms[0].mode_label(), "Classic");
    assert_eq!(list.rooms[0].id_string(), "8076");
    assert_eq!(list.friends[0].room_id_string(), "8076");
    assert_eq!(list.latitude(), 51.5);
}

/// bonk2.io returns `"friends": null` in `getrooms.php` for guest
/// sessions (logged-in accounts get a list), and room entries omit
/// `friends` entirely. Both must deserialize.
#[test]
fn parses_guest_room_list_with_null_friends() {
    let json = serde_json::json!({
        "rooms": [{
            "id": 23557171,
            "players": 1,
            "roomname": "Guest room",
            "latitude": 31.512,
            "longitude": 74.3505,
            "maxplayers": 6,
            "password": 0,
            "version": 49,
            "country": "PK",
            "mode_ga": "b",
            "mode_mo": "ard",
            "ingame": 0,
            "minlevel": 0,
            "maxlevel": 999
        }],
        "lat": 28.1546,
        "long": -82.346,
        "country": "US",
        "createserver": "b2florida1",
        "friends": null
    });
    let list: RoomList = serde_json::from_value(json).unwrap();
    assert_eq!(list.rooms.len(), 1);
    assert_eq!(list.rooms[0].roomname, "Guest room");
    assert_eq!(list.rooms[0].mode_label(), "Death Arrows");
    assert!(list.friends.is_empty());
    assert_eq!(list.latitude(), 28.1546);
    assert_eq!(list.createserver, "b2florida1");
}

#[test]
fn parses_player_counts() {
    let json = serde_json::json!({
        "bonk": {"quick_classic": 12, "quick_arrows": 3, "custom": 5},
        "car": {}
    });
    let pc: PlayerCounts = serde_json::from_value(json).unwrap();
    assert_eq!(pc.bonk_count("quick_classic"), 12);
    assert_eq!(pc.total_bonk(), 20);
}

#[test]
fn login_against_mock_http_server() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let av = Avatar::default().to_string();
    let response_body = serde_json::json!({
        "r": "success",
        "token": "tok",
        "xp": 7,
        "username": "alice",
        "id": "1",
        "avatar": av,
        "activeAvatarNumber": 1,
        "rememberToken": "rem"
    })
    .to_string();
    let handle = std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(sock.try_clone().unwrap());
        let mut req_line = String::new();
        reader.read_line(&mut req_line).unwrap();
        let mut content_len = 0usize;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" || line.is_empty() {
                break;
            }
            if let Some(rest) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                content_len = rest.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0u8; content_len];
        reader.read_exact(&mut body).unwrap();
        let body_text = String::from_utf8_lossy(&body).into_owned();
        let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
        let _ = sock.write_all(resp.as_bytes());
        (req_line, body_text)
    });

    let mut api = Bonk2Client::with_base(format!("http://{}", addr));
    let acc = api.login("alice", "secret", true).unwrap();
    let (req_line, body_text) = handle.join().unwrap();
    assert!(req_line.starts_with("POST /scripts/login_legacy.php"));
    assert!(body_text.contains("username=alice"));
    assert!(body_text.contains("password=secret"));
    assert!(body_text.contains("remember=true"));
    assert_eq!(acc.username, "alice");
    assert_eq!(acc.token, "tok");
    assert_eq!(api.token, "tok");
}

#[test]
fn form_encoding() {
    let s = form_encode(&[("username", "a b+c".into()), ("remember", "true".into())]);
    assert_eq!(s, "username=a+b%2Bc&remember=true");
}
