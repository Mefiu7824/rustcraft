//! Desktop Discord Rich Presence background worker (`discord-rich-presence` IPC).
//! Isolated strictly in `src/platform/desktop/` so console, mobile, and WASM builds stay untouched.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};

use crate::app::DiscordActivitySnapshot;

const MINOR_UPDATE_INTERVAL: Duration = Duration::from_secs(4);
const RECONNECT_INTERVAL: Duration = Duration::from_secs(10);
const WORKER_POLL_INTERVAL: Duration = Duration::from_secs(2);

enum DiscordCommand {
    Update(DiscordActivitySnapshot),
    Clear,
    Shutdown,
}

/// Non-blocking controller that forwards `DiscordActivitySnapshot` updates to a background IPC thread.
pub struct DiscordPresenceController {
    tx: Option<Sender<DiscordCommand>>,
    worker: Option<JoinHandle<()>>,
    last_sent: Option<DiscordActivitySnapshot>,
    last_send_at: Option<Instant>,
}

impl DiscordPresenceController {
    /// Starts the desktop Discord Rich Presence background worker unless disabled via CLI or empty ID.
    pub fn new(client_id: String, cli_disabled: bool) -> Self {
        let trimmed_id = client_id.trim().to_string();
        if cli_disabled || trimmed_id.is_empty() {
            crate::log_info!("DISCORD", "Discord Rich Presence disabled at startup");
            return Self {
                tx: None,
                worker: None,
                last_sent: None,
                last_send_at: None,
            };
        }

        let (tx, rx) = mpsc::channel();
        let spawn_res = thread::Builder::new()
            .name("rustcraft-discord-rpc".to_string())
            .spawn(move || worker_loop(trimmed_id, rx));

        match spawn_res {
            Ok(handle) => {
                crate::log_info!("DISCORD", "Discord Rich Presence worker started");
                Self {
                    tx: Some(tx),
                    worker: Some(handle),
                    last_sent: None,
                    last_send_at: None,
                }
            }
            Err(err) => {
                crate::log_warn!(
                    "DISCORD",
                    "Could not spawn Discord Rich Presence worker thread: {err}"
                );
                Self {
                    tx: None,
                    worker: None,
                    last_sent: None,
                    last_send_at: None,
                }
            }
        }
    }

    /// Queues a presence update if it differs from the last sent payload and respects Discord rate limits.
    pub fn update(&mut self, snapshot: &DiscordActivitySnapshot) {
        let Some(ref tx) = self.tx else {
            return;
        };

        if self.last_sent.as_ref() == Some(snapshot) {
            return;
        }

        if !snapshot.enabled {
            let was_enabled = self.last_sent.as_ref().is_some_and(|prev| prev.enabled);
            if was_enabled {
                let _ = tx.send(DiscordCommand::Clear);
            }
            self.last_sent = Some(snapshot.clone());
            self.last_send_at = Some(Instant::now());
            return;
        }

        let is_major = match &self.last_sent {
            None => true,
            Some(prev) => !prev.enabled || prev.session_kind != snapshot.session_kind,
        };
        let now = Instant::now();
        if !is_major {
            if let Some(last_at) = self.last_send_at {
                if now.duration_since(last_at) < MINOR_UPDATE_INTERVAL {
                    return;
                }
            }
        }

        if tx.send(DiscordCommand::Update(snapshot.clone())).is_ok() {
            self.last_sent = Some(snapshot.clone());
            self.last_send_at = Some(now);
        }
    }
}

impl Drop for DiscordPresenceController {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(DiscordCommand::Shutdown);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn worker_loop(client_id: String, rx: mpsc::Receiver<DiscordCommand>) {
    let mut client = DiscordIpcClient::new(&client_id);
    let mut connected = false;
    let mut latest_active: Option<DiscordActivitySnapshot> = None;
    let mut next_connect_attempt = Instant::now();

    loop {
        let mut should_shutdown = false;
        let mut dirty = false;

        match rx.recv_timeout(WORKER_POLL_INTERVAL) {
            Ok(cmd) => {
                process_command(
                    cmd,
                    &mut client,
                    &mut connected,
                    &mut latest_active,
                    &mut dirty,
                    &mut should_shutdown,
                );
                // Drain any queued bursts so only the newest snapshot is pushed over IPC.
                while let Ok(next_cmd) = rx.try_recv() {
                    process_command(
                        next_cmd,
                        &mut client,
                        &mut connected,
                        &mut latest_active,
                        &mut dirty,
                        &mut should_shutdown,
                    );
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                should_shutdown = true;
            }
        }

        if should_shutdown {
            if connected {
                let _ = client.clear_activity();
                let _ = client.close();
            }
            break;
        }

        let Some(ref active) = latest_active else {
            continue;
        };

        if !connected {
            let now = Instant::now();
            if now < next_connect_attempt {
                continue;
            }
            match client.connect() {
                Ok(()) => {
                    connected = true;
                    dirty = true;
                    crate::log_info!("DISCORD", "Connected to local Discord client");
                }
                Err(_) => {
                    next_connect_attempt = now + RECONNECT_INTERVAL;
                    continue;
                }
            }
        }

        if dirty && connected && !send_activity(&mut client, active) {
            let _ = client.close();
            connected = false;
            next_connect_attempt = Instant::now() + RECONNECT_INTERVAL;
            crate::log_debug!("DISCORD", "Lost Discord IPC connection; will retry in background");
        }
    }
}

fn process_command(
    cmd: DiscordCommand,
    client: &mut DiscordIpcClient,
    connected: &mut bool,
    latest_active: &mut Option<DiscordActivitySnapshot>,
    dirty: &mut bool,
    should_shutdown: &mut bool,
) {
    match cmd {
        DiscordCommand::Update(snapshot) => {
            *latest_active = Some(snapshot);
            *dirty = true;
        }
        DiscordCommand::Clear => {
            *latest_active = None;
            *dirty = false;
            if *connected {
                let _ = client.clear_activity();
                let _ = client.close();
                *connected = false;
                crate::log_info!("DISCORD", "Cleared Discord Rich Presence");
            }
        }
        DiscordCommand::Shutdown => {
            *should_shutdown = true;
        }
    }
}

fn send_activity(client: &mut DiscordIpcClient, snap: &DiscordActivitySnapshot) -> bool {
    let mut assets = activity::Assets::new()
        .large_image(snap.large_image)
        .large_text(&snap.large_text);
    if let Some(small_img) = snap.small_image {
        assets = assets.small_image(small_img);
        if let Some(ref small_txt) = snap.small_text {
            assets = assets.small_text(small_txt);
        }
    }

    let mut payload = activity::Activity::new()
        .details(&snap.details)
        .state(&snap.state)
        .assets(assets);

    if let Some(start) = snap.start_timestamp {
        payload = payload.timestamps(activity::Timestamps::new().start(start));
    }

    client.set_activity(payload).is_ok()
}
