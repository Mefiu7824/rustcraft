//! Bezpakietowy serwerowy parser i strumień WebSocket (RFC 6455: SHA-1, Base64, ramkowanie i kontrola Close/Ping/Pong).

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_HTTP_HEADER_BYTES: usize = 8 * 1024;
const MAX_WS_FRAME_BYTES: usize = 1024 * 1024;
const MAX_WS_WRITE_CHUNK: usize = 64 * 1024;

/// Computes the RFC 6455 `Sec-WebSocket-Accept` response value for `client_key`.
pub fn compute_websocket_accept(client_key: &str) -> String {
    let mut input = String::with_capacity(client_key.trim().len() + WS_GUID.len());
    input.push_str(client_key.trim());
    input.push_str(WS_GUID);
    let digest = sha1_digest(input.as_bytes());
    base64_encode(&digest)
}

/// Result of inspecting an incoming HTTP connection on a dual HTTP/WebSocket port.
pub enum HttpOrWebSocket {
    WebSocket(WsStream),
    Http {
        method: String,
        path: String,
        stream: TcpStream,
    },
}

/// Completes an HTTP/1.1 WebSocket upgrade handshake or returns a plain HTTP `GET`/`HEAD` request.
pub fn accept_http_or_websocket(first_line: &str, mut stream: TcpStream) -> io::Result<HttpOrWebSocket> {
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");
    if method != "GET" && method != "HEAD" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "HTTP request must use GET or HEAD",
        ));
    }

    let mut header_buf = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    loop {
        stream.read_exact(&mut byte)?;
        header_buf.push(byte[0]);
        if header_buf.ends_with(b"\r\n\r\n")
            || header_buf.ends_with(b"\n\n")
            || header_buf == b"\r\n"
            || header_buf == b"\n"
        {
            break;
        }
        if header_buf.len() >= MAX_HTTP_HEADER_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "HTTP headers exceed 8 KiB limit",
            ));
        }
    }

    let headers_text = String::from_utf8_lossy(&header_buf);
    let mut ws_key: Option<String> = None;
    for line in headers_text.lines() {
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("sec-websocket-key") {
                let trimmed = value.trim();
                if !trimmed.is_empty() {
                    ws_key = Some(trimmed.to_string());
                }
            }
        }
    }

    if method == "GET" {
        if let Some(client_key) = ws_key {
            let accept_key = compute_websocket_accept(&client_key);
            let response = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept_key}\r\n\r\n"
            );
            stream.write_all(response.as_bytes())?;
            stream.flush()?;

            return Ok(HttpOrWebSocket::WebSocket(WsStream {
                stream,
                tx_lock: Arc::new(Mutex::new(())),
                rx_payload: Vec::new(),
                rx_offset: 0,
                closed: false,
            }));
        }
    }

    Ok(HttpOrWebSocket::Http {
        method: method.to_string(),
        path: path.to_string(),
        stream,
    })
}

/// Formats an HTTP/1.1 JSON response for `/`, `/health`, and `/healthz`, or `404` otherwise.
pub fn format_http_health_response(method: &str, path: &str, json_body: &str) -> Vec<u8> {
    let clean_path = path.split('?').next().unwrap_or("/");
    if clean_path == "/" || clean_path == "/health" || clean_path == "/healthz" {
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            json_body.len()
        );
        let mut out = header.into_bytes();
        if method != "HEAD" {
            out.extend_from_slice(json_body.as_bytes());
        }
        out
    } else {
        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
    }
}

/// Escapes `\` and `"` and control characters for embedding into a JSON string literal.
pub fn escape_json_str(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// Completes an HTTP/1.1 WebSocket upgrade handshake starting after `first_line`.
pub fn accept_websocket(first_line: &str, stream: TcpStream) -> io::Result<WsStream> {
    match accept_http_or_websocket(first_line, stream)? {
        HttpOrWebSocket::WebSocket(ws) => Ok(ws),
        HttpOrWebSocket::Http { mut stream, .. } => {
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
            let _ = stream.flush();
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing Sec-WebSocket-Key header",
            ))
        }
    }
}

/// Framed RFC 6455 WebSocket byte stream over `TcpStream`.
pub struct WsStream {
    stream: TcpStream,
    tx_lock: Arc<Mutex<()>>,
    rx_payload: Vec<u8>,
    rx_offset: usize,
    closed: bool,
}

impl WsStream {
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            stream: self.stream.try_clone()?,
            tx_lock: Arc::clone(&self.tx_lock),
            rx_payload: Vec::new(),
            rx_offset: 0,
            closed: self.closed,
        })
    }

    pub fn shutdown_write(&self) -> io::Result<()> {
        let _ = self.write_frame(0x08, &[]);
        self.stream.shutdown(Shutdown::Write)
    }

    pub fn set_nodelay(&self, nodelay: bool) -> io::Result<()> {
        self.stream.set_nodelay(nodelay)
    }

    pub fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        self.stream.set_read_timeout(dur)
    }

    fn write_frame(&self, opcode: u8, payload: &[u8]) -> io::Result<()> {
        let mut frame = Vec::with_capacity(10 + payload.len());
        frame.push(0x80 | (opcode & 0x0F));
        let len = payload.len();
        if len <= 125 {
            frame.push(len as u8);
        } else if len <= u16::MAX as usize {
            frame.push(126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        frame.extend_from_slice(payload);

        let _guard = self
            .tx_lock
            .lock()
            .map_err(|_| io::Error::other("websocket write lock poisoned"))?;
        let mut writer = self.stream.try_clone()?;
        writer.write_all(&frame)?;
        writer.flush()
    }

    fn read_next_data_frame(&mut self) -> io::Result<bool> {
        loop {
            let mut hdr = [0u8; 2];
            match self.stream.read_exact(&mut hdr) {
                Ok(()) => {}
                Err(ref e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                    self.closed = true;
                    return Ok(false);
                }
                Err(e) => return Err(e),
            }

            let opcode = hdr[0] & 0x0F;
            let masked = (hdr[1] & 0x80) != 0;
            let len7 = (hdr[1] & 0x7F) as u64;
            let payload_len = match len7 {
                126 => {
                    let mut ext = [0u8; 2];
                    self.stream.read_exact(&mut ext)?;
                    u16::from_be_bytes(ext) as usize
                }
                127 => {
                    let mut ext = [0u8; 8];
                    self.stream.read_exact(&mut ext)?;
                    let val = u64::from_be_bytes(ext);
                    if val > MAX_WS_FRAME_BYTES as u64 {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "websocket frame exceeds maximum size",
                        ));
                    }
                    val as usize
                }
                n => n as usize,
            };

            if payload_len > MAX_WS_FRAME_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "websocket frame exceeds maximum size",
                ));
            }

            let mask = if masked {
                let mut m = [0u8; 4];
                self.stream.read_exact(&mut m)?;
                Some(m)
            } else {
                None
            };

            let mut payload = vec![0u8; payload_len];
            if payload_len > 0 {
                self.stream.read_exact(&mut payload)?;
                if let Some(m) = mask {
                    for (i, b) in payload.iter_mut().enumerate() {
                        *b ^= m[i & 3];
                    }
                }
            }

            match opcode {
                // Close
                0x08 => {
                    let _ = self.write_frame(0x08, &[]);
                    self.closed = true;
                    return Ok(false);
                }
                // Ping -> reply Pong
                0x09 => {
                    let pong_len = payload.len().min(125);
                    let _ = self.write_frame(0x0A, &payload[..pong_len]);
                }
                // Pong
                0x0A => {}
                // Continuation / Text / Binary data frames
                0x00 | 0x01 | 0x02 => {
                    if !payload.is_empty() {
                        self.rx_payload = payload;
                        self.rx_offset = 0;
                        return Ok(true);
                    }
                }
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unsupported websocket frame opcode",
                    ));
                }
            }
        }
    }
}

impl Read for WsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.rx_offset >= self.rx_payload.len() {
            if self.closed || !self.read_next_data_frame()? {
                return Ok(0);
            }
        }
        let avail = &self.rx_payload[self.rx_offset..];
        let count = buf.len().min(avail.len());
        buf[..count].copy_from_slice(&avail[..count]);
        self.rx_offset += count;
        Ok(count)
    }
}

impl Write for WsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let chunk_len = buf.len().min(MAX_WS_WRITE_CHUNK);
        self.write_frame(0x02, &buf[..chunk_len])?;
        Ok(chunk_len)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    for block in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, word) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDCu32),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(b2 & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn write_masked_client_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8]) {
        let mask = [0x37, 0xFA, 0x21, 0x3D];
        let mut frame = Vec::with_capacity(14 + payload.len());
        frame.push(0x80 | (opcode & 0x0F));
        if payload.len() <= 125 {
            frame.push(0x80 | payload.len() as u8);
        } else {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        }
        frame.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i & 3]);
        }
        stream.write_all(&frame).unwrap();
    }

    fn read_server_frame(stream: &mut TcpStream) -> (u8, Vec<u8>) {
        let mut hdr = [0u8; 2];
        stream.read_exact(&mut hdr).unwrap();
        let len = match hdr[1] & 0x7F {
            126 => {
                let mut ext = [0u8; 2];
                stream.read_exact(&mut ext).unwrap();
                u16::from_be_bytes(ext) as usize
            }
            n => n as usize,
        };
        let mut data = vec![0u8; len];
        stream.read_exact(&mut data).unwrap();
        (hdr[0] & 0x0F, data)
    }

    #[test]
    fn rfc6455_accept_key_matches_test_vector() {
        assert_eq!(
            compute_websocket_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn handshake_ping_pong_masked_frames_and_close() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let server = thread::spawn(move || {
            let (mut tcp, _) = listener.accept().unwrap();
            let mut first_line = Vec::new();
            let mut b = [0u8; 1];
            loop {
                tcp.read_exact(&mut b).unwrap();
                if b[0] == b'\n' {
                    break;
                }
                first_line.push(b[0]);
            }
            let first = String::from_utf8(first_line).unwrap();
            let mut ws = accept_websocket(&first, tcp).unwrap();

            let mut msg = vec![0u8; 200];
            ws.read_exact(&mut msg).unwrap();
            ws.write_all(&msg).unwrap();

            let mut eof = [0u8; 4];
            assert_eq!(ws.read(&mut eof).unwrap(), 0);
        });

        let mut client = TcpStream::connect(addr).unwrap();
        client
            .write_all(
                b"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
            )
            .unwrap();

        let mut resp = Vec::new();
        let mut b = [0u8; 1];
        while !resp.ends_with(b"\r\n\r\n") {
            client.read_exact(&mut b).unwrap();
            resp.push(b[0]);
        }
        let resp_str = String::from_utf8(resp).unwrap();
        assert!(resp_str.contains("101 Switching Protocols"));
        assert!(resp_str.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="));

        write_masked_client_frame(&mut client, 0x09, b"hb");
        let (pong_op, pong_data) = read_server_frame(&mut client);
        assert_eq!(pong_op, 0x0A);
        assert_eq!(pong_data, b"hb");

        let large_payload: Vec<u8> = (0u8..200).collect();
        write_masked_client_frame(&mut client, 0x02, &large_payload);
        let (op, echoed) = read_server_frame(&mut client);
        assert_eq!(op, 0x02);
        assert_eq!(echoed, large_payload);

        write_masked_client_frame(&mut client, 0x08, &[]);
        server.join().unwrap();
    }
}
