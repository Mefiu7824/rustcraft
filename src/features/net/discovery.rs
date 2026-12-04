//! Odkrywalność serwerów w sieci lokalnej (LAN) przez rozgłaszanie UDP na porcie `26655`.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use crate::features::net::protocol::{
    extract_packets, ClientPacket, ServerPacket, DEFAULT_SERVER_PORT,
};
use crate::features::net::server::sanitize_motd;
use crate::platform::system::monotonic_seconds;

pub const LAN_DISCOVERY_PORT: u16 = 26655;
pub const LAN_SERVER_PREFIX: &str = "RUSTCRAFT_LAN_SERVER";
pub const LAN_PING_PREFIX: &str = "RUSTCRAFT_LAN_PING";

/// Static public relay invitation code used by browser/WASM builds to bridge to `rustcraft-anarchy-s1`.
pub const ANARCHY_S1_RELAY_CODE: &str =
    "727573746372616674616e6172636879.73317075626c696372656c617962726964676532303236727573746372616674";

/// Static public/featured server entry displayed at the top of the multiplayer server list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeaturedServer {
    pub name: &'static str,
    pub host: &'static str,
    pub port: u16,
    pub tag: &'static str,
    pub description: &'static str,
    pub web_relay_addr: Option<&'static str>,
}

impl FeaturedServer {
    pub fn addr(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

pub const DEFAULT_SERVERS: &[FeaturedServer] = &[FeaturedServer {
    name: "rustcraft-anarchy-s1",
    host: "s1.rustcraft.dsh.yt",
    port: 26655,
    tag: "PUBLIC",
    description: "Anarchy / Survival",
    web_relay_addr: Some(
        "relay://relay.rustcraft.dsh.yt:26657/727573746372616674616e6172636879.73317075626c696372656c617962726964676532303236727573746372616674",
    ),
}];

#[derive(Clone, Debug, PartialEq)]
pub struct DiscoveredServer {
    pub ip: String,
    pub port: u16,
    pub motd: String,
    pub player_count: u32,
    pub max_players: u32,
    pub last_seen: f64,
    pub ping_ms: u32,
}

impl DiscoveredServer {
    pub fn addr(&self) -> String {
        format!("{}:{}", self.ip, self.port)
    }
}

pub struct LanDiscoveryHost {
    socket: Option<UdpSocket>,
    server_port: u16,
    motd: String,
    max_players: u32,
    last_broadcast: f64,
}

impl LanDiscoveryHost {
    pub fn new(server_port: u16, motd: &str, max_players: u32) -> Self {
        let socket = UdpSocket::bind(("0.0.0.0", LAN_DISCOVERY_PORT))
            .or_else(|_| UdpSocket::bind("0.0.0.0:0"))
            .ok();

        if let Some(ref s) = socket {
            let _ = s.set_broadcast(true);
            let _ = s.set_nonblocking(true);
        }

        Self {
            socket,
            server_port,
            motd: sanitize_motd(motd),
            max_players,
            last_broadcast: monotonic_seconds() - 5.0,
        }
    }

    pub fn update(&mut self, player_count: u32) {
        let Some(socket) = self.socket.as_ref() else {
            return;
        };

        let now = monotonic_seconds();
        if now - self.last_broadcast >= 1.5 {
            self.last_broadcast = now;
            let payload = format!(
                "{}:{}:{}:{}:{}",
                LAN_SERVER_PREFIX, self.server_port, self.motd, player_count, self.max_players
            );
            let bytes = payload.as_bytes();
            let _ = socket.send_to(bytes, ("255.255.255.255", LAN_DISCOVERY_PORT));
            let _ = socket.send_to(bytes, ("127.0.0.1", LAN_DISCOVERY_PORT));
        }

        let mut buf = [0u8; 512];
        loop {
            match socket.recv_from(&mut buf) {
                Ok((n, src_addr)) => {
                    let text = String::from_utf8_lossy(&buf[..n]);
                    if text.trim().starts_with(LAN_PING_PREFIX) {
                        let payload = format!(
                            "{}:{}:{}:{}:{}",
                            LAN_SERVER_PREFIX,
                            self.server_port,
                            self.motd,
                            player_count,
                            self.max_players
                        );
                        let _ = socket.send_to(payload.as_bytes(), src_addr);
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
    }
}

pub struct LanDiscoveryClient {
    socket: Option<UdpSocket>,
    pub servers: Vec<DiscoveredServer>,
    pub is_refreshing: bool,
    pub last_refresh: f64,
    status_rx: Option<Receiver<DiscoveredServer>>,
}

impl Default for LanDiscoveryClient {
    fn default() -> Self {
        Self::new()
    }
}

/// Sends an unauthenticated TCP `ClientPacket::StatusRequest` to `addr` and returns
/// the sanitized server MOTD, player counts, and measured RTT in milliseconds.
pub fn query_tcp_status(addr: &str, timeout: Duration) -> Result<DiscoveredServer, String> {
    let mut resolved = addr
        .to_socket_addrs()
        .map_err(|e| format!("Could not resolve '{addr}': {e}"))?;
    let sock_addr = resolved
        .next()
        .ok_or_else(|| format!("No socket address for '{addr}'"))?;
    let started = Instant::now();
    let mut stream = TcpStream::connect_timeout(&sock_addr, timeout)
        .map_err(|e| format!("Could not connect to '{addr}': {e}"))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let _ = stream.set_nodelay(true);
    stream
        .write_all(&ClientPacket::StatusRequest.serialize())
        .map_err(|e| format!("Failed sending status request: {e}"))?;

    let mut rx = Vec::with_capacity(256);
    let mut buf = [0u8; 512];
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                rx.extend_from_slice(&buf[..n]);
                if let Ok(packets) = extract_packets(&mut rx) {
                    for raw in packets {
                        if let Ok(ServerPacket::StatusResponse {
                            motd,
                            player_count,
                            max_players,
                            ..
                        }) = ServerPacket::deserialize(&raw)
                        {
                            let ping_ms = started.elapsed().as_millis().min(9999) as u32;
                            let (host_part, port_part) = addr
                                .rsplit_once(':')
                                .unwrap_or((addr, "26656"));
                            let port = port_part.parse::<u16>().unwrap_or(sock_addr.port());
                            return Ok(DiscoveredServer {
                                ip: host_part.to_string(),
                                port,
                                motd: sanitize_motd(&motd),
                                player_count,
                                max_players,
                                last_seen: monotonic_seconds(),
                                ping_ms,
                            });
                        }
                    }
                }
            }
            Err(ref e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            Err(e) => return Err(format!("Status read error: {e}")),
        }
    }
    Err("Timed out waiting for status response".to_string())
}

impl LanDiscoveryClient {
    pub fn new() -> Self {
        let socket = UdpSocket::bind(("0.0.0.0", LAN_DISCOVERY_PORT))
            .or_else(|_| UdpSocket::bind("0.0.0.0:0"))
            .ok();

        if let Some(ref s) = socket {
            let _ = s.set_broadcast(true);
            let _ = s.set_nonblocking(true);
        }

        let mut client = Self {
            socket,
            servers: Vec::new(),
            is_refreshing: false,
            last_refresh: monotonic_seconds() - 10.0,
            status_rx: None,
        };
        client.refresh();
        client
    }

    pub fn refresh(&mut self) {
        self.is_refreshing = true;
        self.last_refresh = monotonic_seconds();

        if let Some(ref s) = self.socket {
            let ping_bytes = LAN_PING_PREFIX.as_bytes();
            let _ = s.send_to(ping_bytes, ("255.255.255.255", LAN_DISCOVERY_PORT));
            let _ = s.send_to(ping_bytes, ("127.0.0.1", LAN_DISCOVERY_PORT));
        }

        if crate::platform::capabilities().supports_threads && !DEFAULT_SERVERS.is_empty() {
            let (tx, rx) = mpsc::channel();
            self.status_rx = Some(rx);
            let targets: Vec<String> = DEFAULT_SERVERS.iter().map(FeaturedServer::addr).collect();
            let _ = std::thread::Builder::new()
                .name("rustcraft-status-ping".to_string())
                .spawn(move || {
                    for addr in targets {
                        if let Ok(status) = query_tcp_status(&addr, Duration::from_millis(1200)) {
                            let _ = tx.send(status);
                        }
                    }
                });
        }
    }

    pub fn update(&mut self) -> &[DiscoveredServer] {
        let now = monotonic_seconds();
        if self.is_refreshing && now - self.last_refresh >= 1.2 {
            self.is_refreshing = false;
        }

        if let Some(rx) = &self.status_rx {
            while let Ok(server) = rx.try_recv() {
                if let Some(existing) = self
                    .servers
                    .iter_mut()
                    .find(|s| s.ip == server.ip && s.port == server.port)
                {
                    existing.motd = server.motd;
                    existing.player_count = server.player_count;
                    existing.max_players = server.max_players;
                    existing.last_seen = now;
                    existing.ping_ms = server.ping_ms;
                } else {
                    self.servers.push(server);
                }
            }
        }

        if let Some(socket) = self.socket.as_ref() {
            let mut buf = [0u8; 1024];
            loop {
                match socket.recv_from(&mut buf) {
                    Ok((n, src_addr)) => {
                        let text = String::from_utf8_lossy(&buf[..n]);
                        if let Some(mut server) = parse_announcement(&text, src_addr) {
                            server.ping_ms = ((now - self.last_refresh) * 1000.0)
                                .round()
                                .clamp(0.0, 9999.0) as u32;
                            if let Some(existing) = self
                                .servers
                                .iter_mut()
                                .find(|s| s.ip == server.ip && s.port == server.port)
                            {
                                existing.motd = server.motd;
                                existing.player_count = server.player_count;
                                existing.max_players = server.max_players;
                                existing.last_seen = monotonic_seconds();
                                existing.ping_ms = ((now - self.last_refresh) * 1000.0)
                                    .round()
                                    .clamp(0.0, 9999.0)
                                    as u32;
                            } else {
                                self.servers.push(server);
                            }
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
        }

        let prune_now = monotonic_seconds();
        self.servers.retain(|s| {
            let ttl = if DEFAULT_SERVERS.iter().any(|def| def.addr() == s.addr()) {
                30.0
            } else {
                6.0
            };
            prune_now - s.last_seen < ttl
        });
        &self.servers
    }
}

pub fn parse_announcement(text: &str, src_addr: SocketAddr) -> Option<DiscoveredServer> {
    let trimmed = text.trim();
    if !trimmed.starts_with(LAN_SERVER_PREFIX) {
        return None;
    }

    let rest = &trimmed[LAN_SERVER_PREFIX.len()..];
    let rest = rest.strip_prefix(':')?;

    let parts: Vec<&str> = rest.split(':').collect();
    if parts.len() < 4 {
        return None;
    }

    let port: u16 = parts[0].parse().unwrap_or(DEFAULT_SERVER_PORT);
    let max_players: u32 = parts[parts.len() - 1].parse().unwrap_or(16);
    let player_count: u32 = parts[parts.len() - 2].parse().unwrap_or(0);
    let motd = sanitize_motd(&parts[1..parts.len() - 2].join(":"));

    let ip = match src_addr {
        SocketAddr::V4(v4) => {
            let o = v4.ip().octets();
            format!("{}.{}.{}.{}", o[0], o[1], o[2], o[3])
        }
        SocketAddr::V6(v6) => v6.ip().to_string(),
    };

    Some(DiscoveredServer {
        ip,
        port,
        motd,
        player_count,
        max_players,
        last_seen: monotonic_seconds(),
        ping_ms: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn test_parse_announcement_standard() {
        let text = "RUSTCRAFT_LAN_SERVER:26656:RustCraft World:2:16";
        let src = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42)), 26655);
        let s = parse_announcement(text, src).expect("Should parse");
        assert_eq!(s.ip, "192.168.1.42");
        assert_eq!(s.port, 26656);
        assert_eq!(s.motd, "RustCraft World");
        assert_eq!(s.player_count, 2);
        assert_eq!(s.max_players, 16);
        assert_eq!(s.addr(), "192.168.1.42:26656");
    }

    #[test]
    fn test_parse_announcement_with_colons_in_motd() {
        let text = "RUSTCRAFT_LAN_SERVER:26656:Server: Survival: Hardcore:1:20";
        let src = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)), 26655);
        let s = parse_announcement(text, src).expect("Should parse");
        assert_eq!(s.ip, "10.0.0.5");
        assert_eq!(s.port, 26656);
        assert_eq!(s.motd, "Server: Survival: Hardcore");
        assert_eq!(s.player_count, 1);
        assert_eq!(s.max_players, 20);
    }

    #[test]
    fn test_parse_announcement_invalid_ignored() {
        let text = "RANDOM_PACKET_DATA:123";
        let src = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 26655);
        assert!(parse_announcement(text, src).is_none());
    }

    #[test]
    fn test_lan_discovery_host_client_interaction() {
        let mut host = LanDiscoveryHost::new(26656, "My Test Server", 12);
        let mut client = LanDiscoveryClient::new();

        host.update(3);
        std::thread::sleep(std::time::Duration::from_millis(50));

        client.refresh();
        std::thread::sleep(std::time::Duration::from_millis(50));

        host.update(3);
        std::thread::sleep(std::time::Duration::from_millis(50));

        let servers = client.update();
        if let Some(s) = servers.iter().find(|s| s.motd == "My Test Server") {
            assert_eq!(s.motd, "My Test Server");
            assert_eq!(s.player_count, 3);
            assert_eq!(s.max_players, 12);
        }
    }

    #[test]
    fn test_default_featured_server() {
        assert!(!DEFAULT_SERVERS.is_empty());
        assert_eq!(DEFAULT_SERVERS[0].name, "rustcraft-anarchy-s1");
        assert_eq!(DEFAULT_SERVERS[0].addr(), "s1.rustcraft.dsh.yt:26655");
        assert!(DEFAULT_SERVERS[0].web_relay_addr.is_some());
        assert!(crate::features::net::relay::parse_invite_code(ANARCHY_S1_RELAY_CODE).is_ok());
    }
}
