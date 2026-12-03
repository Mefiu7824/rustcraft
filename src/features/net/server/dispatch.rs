//! Przekazywanie zdarzeń wychodzących z `ServerCore` (`ServerOutgoing`) do gniazd TCP i pętli serwera.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::features::net::protocol::ServerPacket;
use crate::features::server::{ServerCore, ServerOutgoing};

use super::config::{kick_client, save_player_data, ConnectedClient};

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
                if let ServerPacket::Teleport {
                    x,
                    y,
                    z,
                    dimension,
                } = &packet
                {
                    if let Some(client) = clients.get_mut(&pid) {
                        client.x = *x;
                        client.y = *y;
                        client.z = *z;
                        client.dimension = *dimension;
                        client.last_move_at = std::time::Instant::now();
                        client.horizontal_move_budget = 1.0;
                        client.vertical_move_budget = 1.0;
                        client.last_safe_pos = (*x, *y, *z);
                        client.airborne_since = None;
                        client.airborne_start_y = *y;
                        if let Some(data) = &mut client.player_data {
                            data.x = *x;
                            data.y = *y;
                            data.z = *z;
                            data.dimension = *dimension;
                        }
                    }
                }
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
                kick_client(clients, player_id, &reason);
                core.remove_player(player_id);
            }
            ServerOutgoing::ConsoleLog(line) => {
                crate::server_info!("{}", line);
            }
            ServerOutgoing::RequestSaveAll => {
                let _ = core.save_world();
                for client in clients.values_mut().filter(|c| c.authenticated) {
                    if let Some(mut data) = client.player_data.clone() {
                        data.x = client.x;
                        data.y = client.y;
                        data.z = client.z;
                        data.dimension = core.player_dimension(client.id).unwrap_or(data.dimension);
                        data.gamemode = core.authoritative_gamemode(client.id);
                        core.write_server_inventory_into_player_data(client.id, &mut data);
                        if let Err(error) =
                            save_player_data(std::path::Path::new("playerdata"), &client.nickname, &data)
                        {
                            crate::log_error!(
                                "SERVER",
                                "Could not save player data for '{}': {}",
                                client.nickname,
                                error
                            );
                        }
                    }
                }
            }
            ServerOutgoing::RequestShutdown => {
                running.store(false, Ordering::Relaxed);
            }
            ServerOutgoing::LocalChunkArc { .. } => {}
        }
    }
}
