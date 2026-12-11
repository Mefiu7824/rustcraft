//! Browser WebSocket transport and `relay://` E2E encrypted tunnel client (`WebNetStream`).
//! Exposes URL resolution helpers testable on native targets and non-blocking `Read`/`Write` on WASM.

use crate::features::net::relay::parse_invite_code;

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;
#[cfg(target_arch = "wasm32")]
use std::io::{self, Read, Write};
#[cfg(target_arch = "wasm32")]
use std::rc::Rc;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::closure::Closure;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;
#[cfg(target_arch = "wasm32")]
use web_sys::{BinaryType, CloseEvent, ErrorEvent, MessageEvent, WebSocket};

#[cfg(target_arch = "wasm32")]
use crate::features::net::relay::RelayCipher;

/// Resolved WebSocket endpoint and optional E2E relay invitation credentials.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebConnectTarget {
    pub ws_url: String,
    pub relay_auth: Option<(String, [u8; 32])>,
}

/// Returns the canonical connection type label (`ws`, `wss`, `ws-relay`, `wss-relay`) for a web target.
pub fn web_connection_type(target: &WebConnectTarget) -> &'static str {
    let is_tls = target.ws_url.starts_with("wss://");
    match (is_tls, target.relay_auth.is_some()) {
        (true, true) => "wss-relay",
        (true, false) => "wss",
        (false, true) => "ws-relay",
        (false, false) => "ws",
    }
}

/// Converts a user-entered server address (`relay://...`, `wss://...`, `ws://...`) into a browser WebSocket target.
pub fn resolve_web_connect_target(addr: &str, page_is_https: bool) -> Result<WebConnectTarget, String> {
    let trimmed = addr.trim();
    if trimmed.is_empty() {
        return Err("Server address cannot be empty".to_string());
    }

    if let Some(invite) = trimmed.strip_prefix("relay://") {
        let (relay_host_port, room_code) = invite
            .rsplit_once('/')
            .ok_or_else(|| "Relay address must be relay://host:port/invitation-code".to_string())?;
        let (room_id, secret) = parse_invite_code(room_code)?;
        let (host, port_opt) = match relay_host_port.rsplit_once(':') {
            Some((h, p)) if !h.is_empty() && !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => {
                (h, Some(p))
            }
            _ => (relay_host_port, None),
        };
        let is_local = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
        let ws_url = if page_is_https && !is_local {
            match port_opt {
                None | Some("26657") => format!("wss://{host}"),
                Some(port) => format!("wss://{host}:{port}"),
            }
        } else {
            format!("ws://{relay_host_port}")
        };
        return Ok(WebConnectTarget {
            ws_url,
            relay_auth: Some((room_id, secret)),
        });
    }

    if trimmed.starts_with("ws://") || trimmed.starts_with("wss://") {
        if let Some((base, candidate)) = trimmed.rsplit_once('/') {
            if let Ok((room_id, secret)) = parse_invite_code(candidate) {
                return Ok(WebConnectTarget {
                    ws_url: base.to_string(),
                    relay_auth: Some((room_id, secret)),
                });
            }
        }
        return Ok(WebConnectTarget {
            ws_url: trimmed.to_string(),
            relay_auth: None,
        });
    }

    for server in crate::features::net::DEFAULT_SERVERS {
        if trimmed.eq_ignore_ascii_case(&server.addr()) {
            if let Some(web_relay_addr) = server.web_relay_addr {
                return resolve_web_connect_target(web_relay_addr, page_is_https);
            }
        }
    }

    Err("In browser, use a relay:// invite or ws:// / wss:// address".to_string())
}

#[cfg(target_arch = "wasm32")]
enum WsPhase {
    Connecting,
    AwaitingRelayReady { room_id: String, secret: [u8; 32] },
    Open,
    Closed(Option<String>),
}

#[cfg(target_arch = "wasm32")]
struct WsInner {
    phase: WsPhase,
    rx_raw: Vec<u8>,
    rx_plain: Vec<u8>,
    cipher: Option<RelayCipher>,
}

/// Non-blocking browser `WebSocket` stream implementing `Read` and `Write` for `NetworkClient`.
#[cfg(target_arch = "wasm32")]
pub struct WebNetStream {
    ws: WebSocket,
    connection_type: &'static str,
    inner: Rc<RefCell<WsInner>>,
    _onopen: Closure<dyn FnMut()>,
    _onmessage: Closure<dyn FnMut(MessageEvent)>,
    _onerror: Closure<dyn FnMut(ErrorEvent)>,
    _onclose: Closure<dyn FnMut(CloseEvent)>,
}

#[cfg(target_arch = "wasm32")]
impl WebNetStream {
    pub fn connect(addr: &str) -> Result<Self, String> {
        let page_is_https = web_sys::window()
            .and_then(|w| w.location().protocol().ok())
            .map(|proto| proto == "https:")
            .unwrap_or(false);
        let target = resolve_web_connect_target(addr, page_is_https)?;
        let connection_type = web_connection_type(&target);

        let ws = WebSocket::new(&target.ws_url)
            .map_err(|err| format!("Could not open WebSocket '{}': {:?}", target.ws_url, err))?;
        ws.set_binary_type(BinaryType::Arraybuffer);

        let initial_phase = match target.relay_auth {
            Some((room_id, secret)) => WsPhase::AwaitingRelayReady { room_id, secret },
            None => WsPhase::Connecting,
        };
        let inner = Rc::new(RefCell::new(WsInner {
            phase: initial_phase,
            rx_raw: Vec::new(),
            rx_plain: Vec::new(),
            cipher: None,
        }));

        let onopen_inner = Rc::clone(&inner);
        let onopen_ws = ws.clone();
        let onopen = Closure::wrap(Box::new(move || {
            let mut st = onopen_inner.borrow_mut();
            match &st.phase {
                WsPhase::AwaitingRelayReady { room_id, .. } => {
                    let cmd = format!("JOIN {room_id}\n");
                    if let Err(err) = onopen_ws.send_with_u8_array(cmd.as_bytes()) {
                        st.phase = WsPhase::Closed(Some(format!("Relay JOIN send failed: {:?}", err)));
                    }
                }
                WsPhase::Connecting => {
                    st.phase = WsPhase::Open;
                }
                _ => {}
            }
        }) as Box<dyn FnMut()>);

        let onmsg_inner = Rc::clone(&inner);
        let onmessage = Closure::wrap(Box::new(move |ev: MessageEvent| {
            let bytes = if let Ok(ab) = ev.data().dyn_into::<js_sys::ArrayBuffer>() {
                js_sys::Uint8Array::new(&ab).to_vec()
            } else if let Some(text) = ev.data().as_string() {
                text.into_bytes()
            } else {
                return;
            };

            let mut st = onmsg_inner.borrow_mut();
            st.rx_raw.extend_from_slice(&bytes);

            if let WsPhase::AwaitingRelayReady { secret, .. } = &st.phase {
                let secret_copy = *secret;
                if let Some(newline_pos) = st.rx_raw.iter().position(|&b| b == b'\n') {
                    let mut line_bytes = st.rx_raw[..newline_pos].to_vec();
                    st.rx_raw.drain(..=newline_pos);
                    if line_bytes.last() == Some(&b'\r') {
                        line_bytes.pop();
                    }
                    let line = String::from_utf8_lossy(&line_bytes).into_owned();
                    let session_id = line
                        .strip_prefix("READY ")
                        .and_then(|v| v.parse::<u64>().ok())
                        .unwrap_or(0);
                    if session_id == 0 {
                        st.phase = WsPhase::Closed(Some(format!(
                            "Relay could not connect you to the host: {line}"
                        )));
                        return;
                    }
                    let mut cipher = RelayCipher::new(secret_copy, session_id, false);
                    let mut raw = std::mem::take(&mut st.rx_raw);
                    let mut plain = std::mem::take(&mut st.rx_plain);
                    let decrypt_res = cipher.decrypt_available(&mut raw, &mut plain);
                    st.rx_raw = raw;
                    st.rx_plain = plain;
                    if let Err(err) = decrypt_res {
                        st.phase = WsPhase::Closed(Some(err));
                        return;
                    }
                    st.cipher = Some(cipher);
                    st.phase = WsPhase::Open;
                }
                return;
            }

            if matches!(st.phase, WsPhase::Open) {
                if let Some(mut cipher) = st.cipher.take() {
                    let mut raw = std::mem::take(&mut st.rx_raw);
                    let mut plain = std::mem::take(&mut st.rx_plain);
                    let decrypt_res = cipher.decrypt_available(&mut raw, &mut plain);
                    st.rx_raw = raw;
                    st.rx_plain = plain;
                    st.cipher = Some(cipher);
                    if let Err(err) = decrypt_res {
                        st.phase = WsPhase::Closed(Some(err));
                    }
                } else {
                    let mut raw = std::mem::take(&mut st.rx_raw);
                    st.rx_plain.append(&mut raw);
                }
            }
        }) as Box<dyn FnMut(MessageEvent)>);

        let onerr_inner = Rc::clone(&inner);
        let onerror = Closure::wrap(Box::new(move |_ev: ErrorEvent| {
            let mut st = onerr_inner.borrow_mut();
            if !matches!(st.phase, WsPhase::Closed(_)) {
                st.phase = WsPhase::Closed(Some(
                    "WebSocket connection failed (check relay server / wss TLS)".to_string(),
                ));
            }
        }) as Box<dyn FnMut(ErrorEvent)>);

        let onclose_inner = Rc::clone(&inner);
        let onclose = Closure::wrap(Box::new(move |ev: CloseEvent| {
            let mut st = onclose_inner.borrow_mut();
            if matches!(st.phase, WsPhase::Closed(Some(_))) {
                return;
            }
            let was_open = matches!(st.phase, WsPhase::Open);
            if ev.was_clean() && was_open {
                st.phase = WsPhase::Closed(None);
            } else {
                let reason = ev.reason();
                if !reason.is_empty() {
                    st.phase = WsPhase::Closed(Some(reason));
                } else if !was_open {
                    st.phase = WsPhase::Closed(Some(format!(
                        "WebSocket closed (code {})",
                        ev.code()
                    )));
                } else {
                    st.phase = WsPhase::Closed(None);
                }
            }
        }) as Box<dyn FnMut(CloseEvent)>);

        ws.set_onopen(Some(onopen.as_ref().unchecked_ref()));
        ws.set_onmessage(Some(onmessage.as_ref().unchecked_ref()));
        ws.set_onerror(Some(onerror.as_ref().unchecked_ref()));
        ws.set_onclose(Some(onclose.as_ref().unchecked_ref()));

        Ok(Self {
            ws,
            connection_type,
            inner,
            _onopen: onopen,
            _onmessage: onmessage,
            _onerror: onerror,
            _onclose: onclose,
        })
    }

    pub fn connection_type(&self) -> &'static str {
        self.connection_type
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for WebNetStream {
    fn drop(&mut self) {
        self.ws.set_onopen(None);
        self.ws.set_onmessage(None);
        self.ws.set_onerror(None);
        self.ws.set_onclose(None);
        let _ = self.ws.close();
    }
}

#[cfg(target_arch = "wasm32")]
impl Read for WebNetStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut st = self.inner.borrow_mut();
        if !st.rx_plain.is_empty() {
            let n = buf.len().min(st.rx_plain.len());
            buf[..n].copy_from_slice(&st.rx_plain[..n]);
            st.rx_plain.drain(..n);
            return Ok(n);
        }
        match &st.phase {
            WsPhase::Closed(None) => Ok(0),
            WsPhase::Closed(Some(err)) => {
                Err(io::Error::new(io::ErrorKind::ConnectionReset, err.clone()))
            }
            WsPhase::Connecting | WsPhase::AwaitingRelayReady { .. } | WsPhase::Open => {
                Err(io::Error::from(io::ErrorKind::WouldBlock))
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl Write for WebNetStream {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let mut st = self.inner.borrow_mut();
        match &st.phase {
            WsPhase::Closed(Some(err)) => {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, err.clone()));
            }
            WsPhase::Closed(None) => {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "WebSocket closed"));
            }
            WsPhase::Connecting | WsPhase::AwaitingRelayReady { .. } => {
                return Err(io::Error::from(io::ErrorKind::WouldBlock));
            }
            WsPhase::Open => {}
        }

        if let Some(cipher) = st.cipher.as_mut() {
            let encrypted = cipher
                .encrypt_chunk(data)
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
            self.ws
                .send_with_u8_array(&encrypted)
                .map_err(|e| io::Error::new(io::ErrorKind::BrokenPipe, format!("{:?}", e)))?;
        } else {
            self.ws
                .send_with_u8_array(data)
                .map_err(|e| io::Error::new(io::ErrorKind::BrokenPipe, format!("{:?}", e)))?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::net::relay::generate_room_code;

    #[test]
    fn resolves_relay_and_websocket_urls_for_http_and_https() {
        let code = generate_room_code().unwrap();
        let (expected_id, expected_secret) = parse_invite_code(&code).unwrap();

        let https_target =
            resolve_web_connect_target(&format!("relay://relay.rustcraft.dsh.yt:26657/{code}"), true)
                .unwrap();
        assert_eq!(https_target.ws_url, "wss://relay.rustcraft.dsh.yt");
        assert_eq!(
            https_target.relay_auth,
            Some((expected_id.clone(), expected_secret))
        );

        let local_target =
            resolve_web_connect_target(&format!("relay://127.0.0.1:26657/{code}"), true).unwrap();
        assert_eq!(local_target.ws_url, "ws://127.0.0.1:26657");

        let custom_port =
            resolve_web_connect_target(&format!("relay://example.com:8443/{code}"), true).unwrap();
        assert_eq!(custom_port.ws_url, "wss://example.com:8443");

        let wss_invite =
            resolve_web_connect_target(&format!("wss://relay.example.com/{code}"), true).unwrap();
        assert_eq!(wss_invite.ws_url, "wss://relay.example.com");
        assert_eq!(wss_invite.relay_auth, Some((expected_id, expected_secret)));

        let direct = resolve_web_connect_target("wss://play.example.com/ws", true).unwrap();
        assert_eq!(direct.ws_url, "wss://play.example.com/ws");
        assert!(direct.relay_auth.is_none());

        assert!(resolve_web_connect_target("127.0.0.1:26656", true).is_err());

        assert_eq!(web_connection_type(&https_target), "wss-relay");
        assert_eq!(web_connection_type(&local_target), "ws-relay");

        if crate::features::net::DEFAULT_SERVERS[0].web_relay_addr.is_some() {
            let s1_https = resolve_web_connect_target("s1.rustcraft.dsh.yt:26655", true).unwrap();
            assert_eq!(s1_https.ws_url, "wss://relay.rustcraft.dsh.yt");
            assert!(s1_https.relay_auth.is_some());
            assert_eq!(web_connection_type(&s1_https), "wss-relay");

            let s1_http = resolve_web_connect_target("s1.rustcraft.dsh.yt:26655", false).unwrap();
            assert_eq!(s1_http.ws_url, "ws://relay.rustcraft.dsh.yt:26657");
            assert!(s1_http.relay_auth.is_some());
            assert_eq!(web_connection_type(&s1_http), "ws-relay");
        } else {
            assert!(resolve_web_connect_target("s1.rustcraft.dsh.yt:26655", true).is_err());
        }
        assert_eq!(web_connection_type(&direct), "wss");

        let direct_ws = resolve_web_connect_target("ws://127.0.0.1:26657/ws", false).unwrap();
        assert_eq!(web_connection_type(&direct_ws), "ws");
    }
}
