// RustCraft Dedicated Web Worker: Off-main-thread WASM terrain generation & WebGL2 chunk meshing.
// Uses standard ES module Web Workers + zero-copy Transferable ArrayBuffers (no COOP/COEP headers required).
import init, {
  wasm_worker_generate_chunk,
  wasm_worker_mesh_chunk,
} from './pkg/rustcraft.js';

let ready = false;

init()
  .then(() => {
    ready = true;
    self.postMessage({ type: 'ready' });
  })
  .catch((err) => {
    self.postMessage({ type: 'error', message: String(err) });
  });

self.onmessage = (event) => {
  if (!ready) return;
  const msg = event.data;
  if (!msg) return;

  try {
    if (msg.type === 'gen') {
      const out = wasm_worker_generate_chunk(
        msg.dim,
        msg.cx,
        msg.cz,
        msg.seed >>> 0,
        msg.genType
      );
      self.postMessage({ type: 'gen_done', payload: out.buffer }, [out.buffer]);
    } else if (msg.type === 'mesh') {
      const jobView = new Uint8Array(msg.job);
      const out = wasm_worker_mesh_chunk(jobView);
      self.postMessage({ type: 'mesh_done', payload: out.buffer }, [out.buffer]);
    }
  } catch (err) {
    self.postMessage({ type: 'job_error', message: String(err) });
  }
};
