//! Pule wątków roboczych ładowania/generacji/kompresji `flate2` oraz zapisu chunków w tle dla `ServerWorld`.
//! Wszystkie odgałęzienia wielowątkowości sterowane są przez `capabilities().supports_threads` bez użycia `#[cfg]`.

use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::features::world::{
    encode_chunk_payload, Chunk, DimensionId, WorldGeneratorType,
};
use crate::platform::threading::{configure_worker_thread_affinity, worker_thread_count};
use crate::platform::traits::capabilities;

use super::persistence::{LevelMeta, WorldPersistence};

const SAVE_QUEUE_CAPACITY: usize = 512;

pub(super) enum ChunkWorkerJob {
    LoadOrGenerate {
        dim: DimensionId,
        cx: i32,
        cz: i32,
        seed: u32,
        generator_type: WorldGeneratorType,
    },
    Recompress {
        dim: DimensionId,
        cx: i32,
        cz: i32,
        edit_seq: u64,
        blocks: Arc<Vec<u8>>,
        biomes: Arc<[u8; 256]>,
        fluid_meta: Option<Arc<Vec<u8>>>,
    },
}

pub(super) enum ChunkWorkerResult {
    Loaded {
        dim: DimensionId,
        chunk: Chunk,
        compressed: Option<Arc<Vec<u8>>>,
    },
    Compressed {
        dim: DimensionId,
        cx: i32,
        cz: i32,
        edit_seq: u64,
        compressed: Arc<Vec<u8>>,
    },
}

pub(super) enum SaveWorkerJob {
    LevelMeta(LevelMeta),
    Chunk {
        dim: DimensionId,
        cx: i32,
        cz: i32,
        blocks: Arc<Vec<u8>>,
        biomes: Arc<[u8; 256]>,
        fluid_meta: Option<Arc<Vec<u8>>>,
        precompressed: Option<Arc<Vec<u8>>>,
    },
    Flush(Sender<Result<(), String>>),
}

pub(super) struct WorldWorkerPool {
    chunk_tx: Option<Sender<ChunkWorkerJob>>,
    chunk_rx: Option<Mutex<Receiver<ChunkWorkerResult>>>,
    save_tx: Option<SyncSender<SaveWorkerJob>>,
    handles: Vec<JoinHandle<()>>,
}

impl WorldWorkerPool {
    pub(super) fn new(persistence: WorldPersistence) -> Self {
        if !capabilities().supports_threads {
            return Self {
                chunk_tx: None,
                chunk_rx: None,
                save_tx: None,
                handles: Vec::new(),
            };
        }

        let num_threads = worker_thread_count(2, 4, 1).max(1);
        let (req_tx, req_rx) = mpsc::channel::<ChunkWorkerJob>();
        let (res_tx, res_rx) = mpsc::channel::<ChunkWorkerResult>();
        let req_rx = Arc::new(Mutex::new(req_rx));
        let mut handles = Vec::with_capacity(num_threads + 1);

        for i in 0..num_threads {
            let rx_clone = Arc::clone(&req_rx);
            let tx_clone = res_tx.clone();
            let load_persistence = persistence.clone();
            if let Ok(handle) = std::thread::Builder::new()
                .name(format!("server_chunk_gen_{i}"))
                .spawn(move || {
                    configure_worker_thread_affinity(i, false);
                    while let Some(job) = rx_clone.lock().ok().and_then(|rx| rx.recv().ok()) {
                        let result = match job {
                            ChunkWorkerJob::LoadOrGenerate {
                                dim,
                                cx,
                                cz,
                                seed,
                                generator_type,
                            } => {
                                let chunk = load_persistence
                                    .load_chunk(dim, cx, cz)
                                    .unwrap_or_else(|| {
                                        Chunk::generate_for_dimension(
                                            cx,
                                            cz,
                                            seed,
                                            generator_type,
                                            dim,
                                        )
                                    });
                                let compressed = match encode_chunk_payload(
                                    &chunk.blocks,
                                    &chunk.biomes,
                                    chunk.fluid_meta.as_deref().map(Vec::as_slice),
                                ) {
                                    Ok(bytes) => Some(Arc::new(bytes)),
                                    Err(err) => {
                                        crate::server_error!(
                                            "[SERVER] Failed to pre-compress loaded chunk ({}, {}, {:?}): {}",
                                            cx,
                                            cz,
                                            dim,
                                            err
                                        );
                                        None
                                    }
                                };
                                Some(ChunkWorkerResult::Loaded {
                                    dim,
                                    chunk,
                                    compressed,
                                })
                            }
                            ChunkWorkerJob::Recompress {
                                dim,
                                cx,
                                cz,
                                edit_seq,
                                blocks,
                                biomes,
                                fluid_meta,
                            } => match encode_chunk_payload(
                                &blocks,
                                &biomes,
                                fluid_meta.as_deref().map(Vec::as_slice),
                            ) {
                                Ok(bytes) => Some(ChunkWorkerResult::Compressed {
                                    dim,
                                    cx,
                                    cz,
                                    edit_seq,
                                    compressed: Arc::new(bytes),
                                }),
                                Err(err) => {
                                    crate::server_error!(
                                        "[SERVER] Failed to re-compress chunk ({}, {}, {:?}): {}",
                                        cx,
                                        cz,
                                        dim,
                                        err
                                    );
                                    None
                                }
                            },
                        };
                        if let Some(res) = result {
                            if tx_clone.send(res).is_err() {
                                break;
                            }
                        }
                    }
                })
            {
                handles.push(handle);
            }
        }

        let (save_tx, save_rx) = mpsc::sync_channel::<SaveWorkerJob>(SAVE_QUEUE_CAPACITY);
        let save_persistence = persistence;
        if let Ok(save_handle) = std::thread::Builder::new()
            .name("server_chunk_save".to_string())
            .spawn(move || {
                configure_worker_thread_affinity(num_threads, false);
                let mut pending_err: Option<String> = None;
                while let Ok(job) = save_rx.recv() {
                    match job {
                        SaveWorkerJob::LevelMeta(meta) => {
                            if let Err(err) = save_persistence.save_level_meta(&meta) {
                                crate::server_error!(
                                    "[SERVER] Background save_level_meta failed: {}",
                                    err
                                );
                                if pending_err.is_none() {
                                    pending_err = Some(err);
                                }
                            }
                        }
                        SaveWorkerJob::Chunk {
                            dim,
                            cx,
                            cz,
                            blocks,
                            biomes,
                            fluid_meta,
                            precompressed,
                        } => {
                            if let Err(err) = save_persistence.save_chunk_parts(
                                dim,
                                cx,
                                cz,
                                &blocks,
                                &biomes,
                                fluid_meta.as_deref().map(Vec::as_slice),
                                precompressed.as_deref().map(Vec::as_slice),
                            ) {
                                crate::server_error!(
                                    "[SERVER] Background save_chunk ({}, {}, {:?}) failed: {}",
                                    cx,
                                    cz,
                                    dim,
                                    err
                                );
                                if pending_err.is_none() {
                                    pending_err = Some(err);
                                }
                            }
                        }
                        SaveWorkerJob::Flush(ack_tx) => {
                            let res = match pending_err.take() {
                                Some(err) => Err(err),
                                None => Ok(()),
                            };
                            let _ = ack_tx.send(res);
                        }
                    }
                }
            })
        {
            handles.push(save_handle);
        }

        Self {
            chunk_tx: Some(req_tx),
            chunk_rx: Some(Mutex::new(res_rx)),
            save_tx: Some(save_tx),
            handles,
        }
    }

    #[inline]
    pub(super) fn is_threaded(&self) -> bool {
        self.chunk_tx.is_some()
    }

    pub(super) fn send_chunk_job(&self, job: ChunkWorkerJob) -> bool {
        self.chunk_tx
            .as_ref()
            .is_some_and(|tx| tx.send(job).is_ok())
    }

    pub(super) fn poll_chunk_results(&self, max: usize) -> Vec<ChunkWorkerResult> {
        let mut drained = Vec::with_capacity(max);
        if let Some(rx_mutex) = &self.chunk_rx {
            if let Ok(rx) = rx_mutex.lock() {
                while drained.len() < max {
                    match rx.try_recv() {
                        Ok(item) => drained.push(item),
                        Err(_) => break,
                    }
                }
            }
        }
        drained
    }

    pub(super) fn try_enqueue_save(&self, job: SaveWorkerJob) -> Result<(), SaveWorkerJob> {
        match &self.save_tx {
            Some(tx) => tx.try_send(job).map_err(|err| match err {
                mpsc::TrySendError::Full(j) | mpsc::TrySendError::Disconnected(j) => j,
            }),
            None => Err(job),
        }
    }

    pub(super) fn enqueue_save_blocking(&self, job: SaveWorkerJob) -> bool {
        self.save_tx
            .as_ref()
            .is_some_and(|tx| tx.send(job).is_ok())
    }

    pub(super) fn flush_saves(&self) -> Result<(), String> {
        let Some(tx) = &self.save_tx else {
            return Ok(());
        };
        let (ack_tx, ack_rx) = mpsc::channel();
        tx.send(SaveWorkerJob::Flush(ack_tx))
            .map_err(|_| "Background save worker disconnected".to_string())?;
        ack_rx
            .recv()
            .map_err(|_| "Background save worker failed to acknowledge flush".to_string())?
    }
}

impl Drop for WorldWorkerPool {
    fn drop(&mut self) {
        self.chunk_tx.take();
        self.save_tx.take();
        self.chunk_rx.take();
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}
