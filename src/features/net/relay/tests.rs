use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

use super::crypto::EncryptedStream;
use super::helpers::{generate_room_code, parse_invite_code, MAX_INVITE_CODE_LEN};
use super::server::{connect_guest, RelayServer, ReverseTunnelHost};

#[test]
fn room_codes_are_unique_and_valid() {
    let first = generate_room_code().unwrap();
    let second = generate_room_code().unwrap();
    assert_eq!(first.len(), MAX_INVITE_CODE_LEN);
    assert_ne!(first, second);
    assert!(parse_invite_code(&first).is_ok());
    assert!(parse_invite_code("../bad").is_err());
    assert!(parse_invite_code("").is_err());
}

#[test]
fn encrypted_stream_rejects_an_incorrect_invite_secret() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let client = TcpStream::connect(addr).unwrap();
    let (server, _) = listener.accept().unwrap();
    let mut sender = EncryptedStream::new(client, [1; 32], 7, false);
    let mut receiver = EncryptedStream::new(server, [2; 32], 7, true);

    sender.write_all(b"secret game packet").unwrap();
    let mut plaintext = [0u8; 19];
    let error = receiver.read_exact(&mut plaintext).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn relay_pairs_guest_stream_with_host_tunnel() {
    let relay = RelayServer::bind("127.0.0.1:0").unwrap();
    let relay_addr = relay.local_addr();
    let room_code = generate_room_code().unwrap();
    let host_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host_addr = host_listener.local_addr().unwrap();
    let host_worker = thread::spawn(move || {
        let (mut local, _) = host_listener.accept().unwrap();
        let mut request = [0u8; 4];
        local.read_exact(&mut request).unwrap();
        assert_eq!(&request, b"ping");
        local.write_all(b"pong").unwrap();
    });

    let tunnel =
        ReverseTunnelHost::connect(&relay_addr.to_string(), room_code.clone(), host_addr).unwrap();
    let mut guest = connect_guest(&relay_addr.to_string(), &room_code).unwrap();
    guest.write_all(b"ping").unwrap();
    let mut response = [0u8; 4];
    guest.read_exact(&mut response).unwrap();
    assert_eq!(&response, b"pong");
    host_worker.join().unwrap();
    drop(guest);
    drop(tunnel);
    drop(relay);
}

#[test]
fn relay_pairs_websocket_guest_with_host_tunnel() {
    use super::super::relay::crypto::RelayCipher;

    let relay = RelayServer::bind("127.0.0.1:0").unwrap();
    let relay_addr = relay.local_addr();
    let room_code = generate_room_code().unwrap();
    let (room_id, secret) = parse_invite_code(&room_code).unwrap();

    let host_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host_addr = host_listener.local_addr().unwrap();
    let host_worker = thread::spawn(move || {
        let (mut local, _) = host_listener.accept().unwrap();
        let mut request = [0u8; 7];
        local.read_exact(&mut request).unwrap();
        assert_eq!(&request, b"ws-ping");
        local.write_all(b"ws-pong").unwrap();
    });

    let tunnel =
        ReverseTunnelHost::connect(&relay_addr.to_string(), room_code, host_addr).unwrap();

    let mut ws = TcpStream::connect(relay_addr).unwrap();
    ws.write_all(
        b"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
    )
    .unwrap();
    let mut http_resp = Vec::new();
    let mut b = [0u8; 1];
    while !http_resp.ends_with(b"\r\n\r\n") {
        ws.read_exact(&mut b).unwrap();
        http_resp.push(b[0]);
    }
    assert!(String::from_utf8(http_resp)
        .unwrap()
        .contains("101 Switching Protocols"));

    let send_ws_masked = |stream: &mut TcpStream, payload: &[u8]| {
        let mask = [0x12, 0x34, 0x56, 0x78];
        let mut frame = vec![0x82, 0x80 | payload.len() as u8];
        frame.extend_from_slice(&mask);
        for (i, &byte) in payload.iter().enumerate() {
            frame.push(byte ^ mask[i & 3]);
        }
        stream.write_all(&frame).unwrap();
    };
    let read_ws_server = |stream: &mut TcpStream| -> Vec<u8> {
        let mut hdr = [0u8; 2];
        stream.read_exact(&mut hdr).unwrap();
        let len = (hdr[1] & 0x7F) as usize;
        let mut data = vec![0u8; len];
        stream.read_exact(&mut data).unwrap();
        data
    };

    send_ws_masked(&mut ws, format!("JOIN {room_id}\n").as_bytes());
    let ready_bytes = read_ws_server(&mut ws);
    let ready_str = String::from_utf8(ready_bytes).unwrap();
    let session_id: u64 = ready_str
        .trim()
        .strip_prefix("READY ")
        .unwrap()
        .parse()
        .unwrap();

    let mut cipher = RelayCipher::new(secret, session_id, false);
    let encrypted_ping = cipher.encrypt_chunk(b"ws-ping").unwrap();
    send_ws_masked(&mut ws, &encrypted_ping);

    let mut raw_in = Vec::new();
    let mut plain_out = Vec::new();
    while plain_out.len() < 7 {
        raw_in.extend_from_slice(&read_ws_server(&mut ws));
        cipher.decrypt_available(&mut raw_in, &mut plain_out).unwrap();
    }
    assert_eq!(&plain_out[..7], b"ws-pong");

    host_worker.join().unwrap();
    drop(ws);
    drop(tunnel);
    drop(relay);
}

#[test]
fn relay_responds_to_http_health_head_and_ping() {
    let relay = RelayServer::bind("127.0.0.1:0").unwrap();
    let addr = relay.local_addr();

    let send_and_read = |req: &[u8]| -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
        s.write_all(req).unwrap();
        s.flush().unwrap();
        let mut buf = Vec::new();
        let _ = s.read_to_end(&mut buf);
        String::from_utf8(buf).unwrap()
    };

    let health = send_and_read(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(health.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(health.contains("\"status\":\"ok\""));
    assert!(health.contains("\"service\":\"rustcraft-relay\""));

    let root = send_and_read(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(root.starts_with("HTTP/1.1 200 OK\r\n"));

    let head = send_and_read(b"HEAD /health HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(head.ends_with("\r\n\r\n"));

    let missing = send_and_read(b"GET /unknown HTTP/1.1\r\nHost: localhost\r\n\r\n");
    assert!(missing.starts_with("HTTP/1.1 404 Not Found\r\n"));

    let pong = send_and_read(b"PING\n");
    assert_eq!(pong.trim(), "PONG");

    drop(relay);
}

#[test]
fn relay_rejects_unauthenticated_data_hijack() {
    let relay = RelayServer::bind("127.0.0.1:0").unwrap();
    let addr = relay.local_addr();
    let room_code = generate_room_code().unwrap();
    let (room_id, _) = parse_invite_code(&room_code).unwrap();
    let host_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host_addr = host_listener.local_addr().unwrap();
    let tunnel = ReverseTunnelHost::connect(&addr.to_string(), room_code, host_addr).unwrap();

    let mut attacker = TcpStream::connect(addr).unwrap();
    attacker
        .set_read_timeout(Some(std::time::Duration::from_secs(2)))
        .unwrap();
    attacker
        .write_all(format!("DATA {room_id} 1 00000000000000000000000000000000\n").as_bytes())
        .unwrap();
    let mut resp = String::new();
    let _ = attacker.read_to_string(&mut resp);
    assert!(resp.contains("ERR unauthorized host"), "unexpected response: {resp}");

    drop(tunnel);
    drop(relay);
}
