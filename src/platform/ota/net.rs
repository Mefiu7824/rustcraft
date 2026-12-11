//! Minimal UDP LAN server discovery, streaming HTTP/1.0 client, and SHA-256 file verification.
//! Avoids TLS/heavy HTTP crates so PS Vita (`SceNet`) and desktop share zero-bloat networking.

use std::fs::File;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::path::Path;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::manifest::parse_server_announcement;
use super::{OTA_DISCOVERY_PORT, OTA_PING_PREFIX};

/// Broadcasts `RUSTCRAFT_OTA_PING:<platform>` on UDP `26657` and listens for server replies.
pub fn discover_lan_server(platform_tag: &str, timeout: Duration) -> Option<String> {
    let socket = UdpSocket::bind(("0.0.0.0", OTA_DISCOVERY_PORT))
        .or_else(|_| UdpSocket::bind("0.0.0.0:0"))
        .ok()?;
    let _ = socket.set_broadcast(true);
    let _ = socket.set_nonblocking(true);

    let ping = format!("{OTA_PING_PREFIX}:{platform_tag}");
    let _ = socket.send_to(ping.as_bytes(), ("255.255.255.255", OTA_DISCOVERY_PORT));
    let _ = socket.send_to(ping.as_bytes(), ("127.0.0.1", OTA_DISCOVERY_PORT));

    let start = Instant::now();
    let mut resent_halfway = false;
    let mut buf = [0u8; 512];

    while start.elapsed() < timeout {
        if !resent_halfway && start.elapsed() >= timeout / 2 {
            resent_halfway = true;
            let _ = socket.send_to(ping.as_bytes(), ("255.255.255.255", OTA_DISCOVERY_PORT));
        }

        match socket.recv_from(&mut buf) {
            Ok((n, src_addr)) => {
                let text = String::from_utf8_lossy(&buf[..n]);
                if let Some(url) = parse_server_announcement(&text, src_addr) {
                    return Some(url);
                }
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(15));
            }
        }
    }
    None
}

/// Fetches a small UTF-8 text resource (such as `manifest.txt`) over HTTP.
pub fn http_get_text(url: &str, connect_timeout: Duration) -> Result<String, String> {
    let (mut stream, initial_body, content_len) = open_http_get(url, connect_timeout, 0)?;
    let max_bytes = content_len.unwrap_or(64 * 1024).min(256 * 1024) as usize;
    let mut body = initial_body;
    let mut chunk = [0u8; 4096];
    while body.len() < max_bytes {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
            Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("HTTP read error: {e}")),
        }
    }
    String::from_utf8(body).map_err(|e| format!("Invalid UTF-8 response: {e}"))
}

/// Streams an HTTP download to `dest_path`, verifying exact byte count and lowercase hex SHA-256.
/// Return `false` from `on_progress(downloaded, total)` to cancel cleanly.
pub fn http_download_verified<F>(
    url: &str,
    dest_path: &Path,
    expected_size: u64,
    expected_sha256: &str,
    connect_timeout: Duration,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(u64, u64) -> bool,
{
    if let Some(parent) = dest_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let (mut stream, initial_body, content_len) = open_http_get(url, connect_timeout, 0)?;
    let total = if expected_size > 0 {
        expected_size
    } else {
        content_len.unwrap_or(0)
    };

    let result = (|| -> Result<(), String> {
        let mut file =
            File::create(dest_path).map_err(|e| format!("Cannot create {}: {e}", dest_path.display()))?;
        let mut hasher = Sha256::new();
        let mut downloaded: u64 = 0;

        if !initial_body.is_empty() {
            file.write_all(&initial_body)
                .map_err(|e| format!("Disk write error: {e}"))?;
            hasher.update(&initial_body);
            downloaded += initial_body.len() as u64;
            if !on_progress(downloaded, total) {
                return Err("Download cancelled by user".to_string());
            }
        }

        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    file.write_all(&buf[..n])
                        .map_err(|e| format!("Disk write error: {e}"))?;
                    hasher.update(&buf[..n]);
                    downloaded += n as u64;
                    if expected_size > 0 && downloaded > expected_size {
                        return Err(format!(
                            "Downloaded payload exceeded expected size ({downloaded} > {expected_size})"
                        ));
                    }
                    if !on_progress(downloaded, total) {
                        return Err("Download cancelled by user".to_string());
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(format!("Network stream interrupted: {e}")),
            }
        }

        file.sync_all().ok();

        if expected_size > 0 && downloaded != expected_size {
            return Err(format!(
                "Incomplete download ({downloaded} / {expected_size} bytes)"
            ));
        }

        if !expected_sha256.is_empty() {
            let actual_hex = hex_encode(&hasher.finalize());
            if !actual_hex.eq_ignore_ascii_case(expected_sha256) {
                return Err(format!(
                    "SHA-256 mismatch (expected {}, got {})",
                    &expected_sha256[..expected_sha256.len().min(12)],
                    &actual_hex[..12]
                ));
            }
        }

        Ok(())
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(dest_path);
    }
    result
}

/// Computes lowercase hex SHA-256 of an on-disk file in 64 KB chunks.
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Read error {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_encode(&hasher.finalize()))
}

/// Computes lowercase hex SHA-256 of an in-memory slice.
pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex_encode(&hasher.finalize())
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

fn validate_url_component(value: &str, label: &str) -> Result<(), String> {
    if value
        .bytes()
        .any(|b| b <= 0x20 || b == 0x7F)
    {
        return Err(format!("Invalid control or whitespace character in HTTP {label}"));
    }
    Ok(())
}

fn parse_http_url(url: &str) -> Result<(String, u16, String), String> {
    let trimmed = url.trim();
    validate_url_component(trimmed, "URL")?;
    let rest = trimmed
        .strip_prefix("http://")
        .ok_or_else(|| format!("Only plain http:// URLs are supported without TLS: {trimmed}"))?;
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = if let Some((h, p)) = host_port.rsplit_once(':') {
        let port = p
            .parse::<u16>()
            .map_err(|_| format!("Invalid port in URL: {trimmed}"))?;
        (h.to_string(), port)
    } else {
        (host_port.to_string(), 80)
    };
    if host.is_empty() {
        return Err(format!("Empty host in URL: {trimmed}"));
    }
    validate_url_component(&host, "host")?;
    validate_url_component(path, "path")?;
    Ok((host, port, path.to_string()))
}

fn open_http_get(
    url: &str,
    connect_timeout: Duration,
    redirect_depth: u8,
) -> Result<(TcpStream, Vec<u8>, Option<u64>), String> {
    if redirect_depth > 3 {
        return Err("Too many HTTP redirects".to_string());
    }
    let (host, port, path) = parse_http_url(url)?;
    let addr = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS/address error for {host}:{port}: {e}"))?
        .next()
        .ok_or_else(|| format!("No socket address resolved for {host}:{port}"))?;

    let mut stream = TcpStream::connect_timeout(&addr, connect_timeout)
        .map_err(|e| format!("Connect {addr} failed: {e}"))?;
    // DLACZEGO: `connect_timeout` switches sockets to `O_NONBLOCK` internally during handshake;
    // explicitly restoring blocking mode prevents `WouldBlock` mid-transfer on PS Vita `SceNet`.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(12)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(8)));

    let req = format!(
        "GET {path} HTTP/1.0\r\nHost: {host}:{port}\r\nUser-Agent: RustCraft-OTA/1.0\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("HTTP request send failed: {e}"))?;

    let mut header_buf = Vec::with_capacity(1024);
    let mut temp = [0u8; 512];
    let header_end = loop {
        if header_buf.len() > 16 * 1024 {
            return Err("HTTP response headers too large".to_string());
        }
        let n = stream
            .read(&mut temp)
            .map_err(|e| format!("HTTP header read failed: {e}"))?;
        if n == 0 {
            return Err("Connection closed before HTTP headers completed".to_string());
        }
        header_buf.extend_from_slice(&temp[..n]);
        if let Some(pos) = header_buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };

    let header_str = String::from_utf8_lossy(&header_buf[..header_end]);
    let mut lines = header_str.lines();
    let status_line = lines.next().unwrap_or("");
    let status_code: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    let mut content_len = None;
    let mut location = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse::<u64>().ok();
            } else if k.trim().eq_ignore_ascii_case("location") {
                location = Some(v.trim().to_string());
            }
        }
    }

    if matches!(status_code, 301 | 302 | 303 | 307 | 308) {
        if let Some(loc) = location {
            validate_url_component(&loc, "redirect location")?;
            let next_url = if loc.starts_with("http://") {
                loc
            } else {
                format!("http://{host}:{port}/{}", loc.trim_start_matches('/'))
            };
            return open_http_get(&next_url, connect_timeout, redirect_depth + 1);
        }
    }

    if status_code != 200 {
        return Err(format!("HTTP {status_code} for {url}"));
    }

    let initial_body = header_buf[header_end..].to_vec();
    Ok((stream, initial_body, content_len))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn test_http_download_and_sha256_verification() {
        let payload = b"SCE\0RustCraft test eboot payload bytes 1234567890";
        let expected_sha = sha256_bytes(payload);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let payload_vec = payload.to_vec();

        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req = [0u8; 512];
            let _ = stream.read(&mut req);
            let header = format!(
                "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n",
                payload_vec.len()
            );
            stream.write_all(header.as_bytes()).unwrap();
            stream.write_all(&payload_vec).unwrap();
        });

        let tmp_path = std::env::temp_dir().join(format!("rustcraft_ota_test_{port}.bin"));
        let url = format!("http://127.0.0.1:{port}/vita/eboot.bin");
        http_download_verified(
            &url,
            &tmp_path,
            payload.len() as u64,
            &expected_sha,
            Duration::from_secs(2),
            |_, _| true,
        )
        .expect("verified download should succeed");

        assert_eq!(sha256_file(&tmp_path).unwrap(), expected_sha);
        let _ = std::fs::remove_file(&tmp_path);
        handle.join().unwrap();
    }

    #[test]
    fn test_interrupted_or_corrupt_download_cleans_temp_file() {
        let payload = b"corrupted partial stream";
        let wrong_sha = "0".repeat(64);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req = [0u8; 512];
            let _ = stream.read(&mut req);
            // Claim 1024 bytes in header, drop connection after 24 bytes!
            let header = "HTTP/1.0 200 OK\r\nContent-Length: 1024\r\n\r\n";
            stream.write_all(header.as_bytes()).unwrap();
            stream.write_all(payload).unwrap();
        });

        let tmp_path = std::env::temp_dir().join(format!("rustcraft_ota_fail_{port}.bin"));
        let url = format!("http://127.0.0.1:{port}/vita/eboot.bin");
        let res = http_download_verified(
            &url,
            &tmp_path,
            1024,
            &wrong_sha,
            Duration::from_secs(2),
            |_, _| true,
        );
        assert!(res.is_err(), "truncated download must fail");
        assert!(!tmp_path.exists(), "partial temp file must be deleted on error");
        handle.join().unwrap();
    }

    #[test]
    fn test_parse_http_url_rejects_crlf_and_whitespace() {
        assert!(parse_http_url("http://127.0.0.1:26658/a\r\nX-Injected: 1").is_err());
        assert!(parse_http_url("http://127.0.0.1:26658/a\nGET /evil HTTP/1.0").is_err());
        assert!(parse_http_url("http://127.0.0.1:26658/path with space").is_err());
    }
}
