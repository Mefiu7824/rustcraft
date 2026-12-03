//! Przekazywanie zdarzeń wychodzących z `ServerCore` (`ServerOutgoing`) do gniazd TCP i pętli serwera.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::features::net::protocol::ServerPacket;
use crate::features::server::{ServerCore, ServerOutgoing};

use super::config::{kick_client, persist_client_player_data, ConnectedClient};

pub(super) fn dispatch_core_outgoing(
    core: &mut ServerCore,
    clients: &mut HashMap<u32, ConnectedClient>,
    broadcast_packets: &mut Vec<ServerPacket>,
    time_of_day: &mut f32,
    running: &Arc<AtomicBool>,
) {
    for event in core.drain_outgoing() {
        match event {
            ServerOutgoing::ToPlayer(pid, packet) => {
                if let Some(client) = clients.get_mut(&pid) {
                    let _ = client.send_packet(&packet);
                }
            }
            ServerOutgoing::Broadcast(packet) => {
                if let ServerPacket::TimeSync { time_of_day: t } = &packet {
                    *time_of_day = *t;
                }
                broadcast_packets.push(packet);
            }
            ServerOutgoing::Kick { player_id, reason } => {
                kick_client(clients, core, player_id, &reason);
            }
            ServerOutgoing::ConsoleLog(line) => {
                crate::server_info!("{}", line);
            }
            ServerOutgoing::RequestSaveAll => {
                for client in clients.values().filter(|c| c.authenticated) {
                    persist_client_player_data(client, core);
                }
            }
            ServerOutgoing::RequestShutdown => {
                running.store(false, Ordering::Relaxed);
            }
            ServerOutgoing::LocalChunkArc { .. } => {}
        }
    }
}
