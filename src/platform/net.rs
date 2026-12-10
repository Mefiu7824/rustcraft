//! Cross-platform non-blocking network byte stream (`NetStream`).
//! Uses TCP (`TcpStream` / `connect_guest`) on native targets and WebSocket (`WebNetStream`) on `wasm32`.

use std::io::{self, Read, Write};

#[cfg(not(target_arch = "wasm32"))]
use std::net::{TcpStream, ToSocketAddrs};

/// Unified non-blocking client stream hiding native TCP vs. browser WebSocket transport.
pub struct NetStream {
    #[cfg(not(target_arch = "wasm32"))]
    inner: TcpStream,
    #[cfg(target_arch = "wasm32")]
    inner: super::web::net::WebNetStream,
    connection_type: &'static str,
}

impl NetStream {
    pub fn connect(addr_str: &str) -> Result<Self, String> {
        #[cfg(target_arch = "wasm32")]
        {
            let inner = super::web::net::WebNetStream::connect(addr_str)?;
            let connection_type = inner.connection_type();
            Ok(Self {
                inner,
                connection_type,
            })
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (stream, connection_type) = if let Some(invite) = addr_str.strip_prefix("relay://") {
                let (relay_addr, room_code) = invite.rsplit_once('/').ok_or_else(|| {
                    "Relay address must be relay://host:port/invitation-code".to_string()
                })?;
                (
                    crate::features::net::relay::connect_guest(relay_addr, room_code)?,
                    "tcp-relay",
                )
            } else {
                let addr = addr_str
                    .to_socket_addrs()
                    .map_err(|e| format!("Invalid server address '{}': {}", addr_str, e))?
                    .next()
                    .ok_or_else(|| format!("Could not resolve address '{}'", addr_str))?;

                (
                    TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(4))
                        .map_err(|e| format!("Failed to connect to {}: {}", addr, e))?,
                    "tcp",
                )
            };

            stream
                .set_nonblocking(true)
                .map_err(|error| format!("Could not configure non-blocking socket: {error}"))?;
            stream
                .set_nodelay(true)
                .map_err(|error| format!("Could not enable TCP_NODELAY: {error}"))?;

            Ok(Self {
                inner: stream,
                connection_type,
            })
        }
    }

    pub fn connection_type(&self) -> &'static str {
        self.connection_type
    }
}

impl Read for NetStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Write for NetStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Non-blocking connection handle that resolves DNS/TCP/relay off the UI thread on native targets
/// and delegates directly to browser WebSocket creation on `wasm32`.
pub struct PendingNetConnect {
    #[cfg(not(target_arch = "wasm32"))]
    rx: std::sync::mpsc::Receiver<Result<NetStream, String>>,
    #[cfg(target_arch = "wasm32")]
    immediate: Option<Result<NetStream, String>>,
}

impl PendingNetConnect {
    pub fn start(addr_str: String) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(NetStream::connect(&addr_str));
            });
            Self { rx }
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self {
                immediate: Some(NetStream::connect(&addr_str)),
            }
        }
    }

    /// Returns `None` while the transport connection is still in progress.
    pub fn try_poll(&mut self) -> Option<Result<NetStream, String>> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            match self.rx.try_recv() {
                Ok(res) => Some(res),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Connection worker terminated unexpectedly".to_string()))
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.immediate.take()
        }
    }
}
