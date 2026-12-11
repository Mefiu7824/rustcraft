import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const PORT = Number(process.env.PORT || 3000);
const WEB_DIR = path.join(__dirname, 'web');
const ROADMAP_PATH = path.join(__dirname, 'ROADMAP.md');
const CARGO_PATH = path.join(__dirname, 'Cargo.toml');

const MIME_TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.mjs': 'application/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.wasm': 'application/wasm',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.ico': 'image/x-icon',
  '.opus': 'audio/ogg',
  '.ogg': 'audio/ogg',
  '.wav': 'audio/wav',
};

function hasWasmBuild() {
  return fs.existsSync(path.join(WEB_DIR, 'pkg', 'rustcraft.js'));
}

function readGitCommit() {
  try {
    const out = execFileSync('git', ['rev-parse', '--short=7', 'HEAD'], {
      cwd: __dirname,
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
    }).trim();
    if (out) return out;
  } catch {
    // Fallback when git binary is unavailable
  }
  return 'unknown';
}

function readPackageMeta() {
  const version = readGitCommit();
  try {
    const raw = fs.readFileSync(CARGO_PATH, 'utf8');
    const nameMatch = raw.match(/^\s*name\s*=\s*"([^"]+)"/m);
    return {
      name: nameMatch ? nameMatch[1] : 'rustcraft',
      version,
    };
  } catch {
    return { name: 'rustcraft', version };
  }
}

function parseRoadmap() {
  try {
    const text = fs.readFileSync(ROADMAP_PATH, 'utf8');
    const lines = text.split(/\r?\n/);
    const sections = [];
    let currentSection = null;
    let currentTask = null;

    for (const line of lines) {
      const secMatch = line.match(/^##\s+\d+\.\s+(.+)$/);
      if (secMatch) {
        const title = secMatch[1].trim();
        if (/^(Housekeeping|P0|P1|P2|P3|P4)/.test(title)) {
          currentSection = { title, tasks: [] };
          sections.push(currentSection);
          currentTask = null;
        } else {
          currentSection = null;
          currentTask = null;
        }
        continue;
      }

      if (!currentSection) continue;

      const taskMatch = line.match(/^- \[([ x~])\] \*\*([A-Z0-9-]+)\s+[—-]\s+(.+?)\*\*(.*)$/);
      if (taskMatch) {
        const [, mark, id, title, tail] = taskMatch;
        const status = mark === 'x' ? 'done' : mark === '~' ? 'in_progress' : 'todo';
        currentTask = {
          id,
          title: title.trim(),
          status,
          tags: (tail.match(/`([^`]+)`/g) || []).map((t) => t.slice(1, -1)),
          note: '',
        };
        currentSection.tasks.push(currentTask);
        continue;
      }

      const statusNote = line.match(/^\s+-\s+\*Status:\*\s*(.+)$/);
      if (statusNote && currentTask) {
        currentTask.note = statusNote[1].trim();
      }
    }

    const allTasks = sections.flatMap((s) => s.tasks);
    return {
      sections,
      counts: {
        total: allTasks.length,
        done: allTasks.filter((t) => t.status === 'done').length,
        in_progress: allTasks.filter((t) => t.status === 'in_progress').length,
        todo: allTasks.filter((t) => t.status === 'todo').length,
      },
    };
  } catch (err) {
    return { sections: [], counts: { total: 0, done: 0, in_progress: 0, todo: 0 }, error: String(err) };
  }
}

function escapeHtml(str) {
  return String(str)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;');
}

function renderDashboardHtml() {
  const meta = readPackageMeta();
  const roadmap = parseRoadmap();
  const wasmReady = hasWasmBuild();

  const statusLabel = {
    done: 'Verified',
    in_progress: 'Implemented (needs local cargo check)',
    todo: 'Pending',
  };

  const sectionsHtml = roadmap.sections
    .map((sec) => {
      const tasksHtml = sec.tasks
        .map((t) => {
          const noteHtml = t.note ? `<p class="task-note">${escapeHtml(t.note)}</p>` : '';
          return `
            <article class="task task-${t.status}" data-status="${t.status}">
              <div class="task-top">
                <span class="task-id">${escapeHtml(t.id)}</span>
                <span class="task-state state-${t.status}">${escapeHtml(statusLabel[t.status])}</span>
              </div>
              <h3 class="task-title">${escapeHtml(t.title)}</h3>
              ${noteHtml}
            </article>
          `;
        })
        .join('');
      return `
        <section class="group">
          <h2>${escapeHtml(sec.title)}</h2>
          <div class="task-grid">${tasksHtml}</div>
        </section>
      `;
    })
    .join('');

  return `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>RustCraft — Roadmap &amp; Build Workspace</title>
  <meta name="description" content="Multi-platform Rust voxel sandbox engine with roadmap tracker and WebAssembly web shell." />
  <style>
    :root {
      color-scheme: dark;
      --bg: #0f1318;
      --surface: #171d25;
      --surface-2: #1f2732;
      --border: #2a3443;
      --text: #e6edf5;
      --muted: #93a3b8;
      --accent: #d97736;
      --done: #3fb97a;
      --wip: #e3a73b;
      --todo: #7688a1;
    }
    * { box-sizing: border-box; }
    body {
      margin: 0;
      font-family: ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
      background: var(--bg);
      color: var(--text);
      line-height: 1.5;
    }
    .wrap {
      max-width: 1100px;
      margin: 0 auto;
      padding: 32px 24px 64px;
    }
    header {
      display: flex;
      flex-wrap: wrap;
      justify-content: space-between;
      align-items: flex-end;
      gap: 20px;
      padding-bottom: 24px;
      border-bottom: 1px solid var(--border);
    }
    .eyebrow {
      font-size: 12px;
      letter-spacing: 0.12em;
      text-transform: uppercase;
      color: var(--accent);
      font-weight: 700;
    }
    h1 {
      margin: 6px 0 4px;
      font-size: 32px;
      letter-spacing: -0.02em;
    }
    .sub {
      margin: 0;
      color: var(--muted);
      max-width: 640px;
      font-size: 14px;
    }
    .stats {
      display: flex;
      gap: 12px;
      flex-wrap: wrap;
    }
    .stat {
      background: var(--surface);
      border: 1px solid var(--border);
      border-radius: 8px;
      padding: 10px 14px;
      min-width: 112px;
    }
    .stat strong {
      display: block;
      font-size: 22px;
      line-height: 1.1;
    }
    .stat span {
      font-size: 12px;
      color: var(--muted);
    }
    .toolbar {
      display: flex;
      flex-wrap: wrap;
      justify-content: space-between;
      align-items: center;
      gap: 12px;
      margin: 24px 0;
    }
    .filters {
      display: flex;
      gap: 8px;
      flex-wrap: wrap;
    }
    .btn {
      background: var(--surface);
      border: 1px solid var(--border);
      color: var(--text);
      padding: 8px 14px;
      border-radius: 6px;
      font-size: 13px;
      font-weight: 600;
      cursor: pointer;
      text-decoration: none;
    }
    .btn.active, .btn:hover {
      border-color: var(--accent);
      background: var(--surface-2);
    }
    .commands {
      background: var(--surface);
      border: 1px solid var(--border);
      border-radius: 10px;
      padding: 18px 20px;
      margin-bottom: 28px;
    }
    .commands h2 {
      margin: 0 0 10px;
      font-size: 15px;
    }
    pre {
      margin: 0;
      padding: 12px 14px;
      background: #0b0e12;
      border: 1px solid var(--border);
      border-radius: 6px;
      overflow-x: auto;
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 13px;
      color: #c9d8eb;
    }
    .group {
      margin-top: 28px;
    }
    .group h2 {
      font-size: 18px;
      margin: 0 0 12px;
      color: #f0f4fa;
    }
    .task-grid {
      display: grid;
      grid-template-columns: repeat(auto-fill, minmax(310px, 1fr));
      gap: 12px;
    }
    .task {
      background: var(--surface);
      border: 1px solid var(--border);
      border-left: 3px solid var(--todo);
      border-radius: 8px;
      padding: 14px 16px;
    }
    .task-done { border-left-color: var(--done); }
    .task-in_progress { border-left-color: var(--wip); }
    .task-top {
      display: flex;
      justify-content: space-between;
      align-items: center;
      gap: 8px;
      margin-bottom: 6px;
    }
    .task-id {
      font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
      font-size: 12px;
      font-weight: 700;
      color: var(--accent);
    }
    .task-state {
      font-size: 11px;
      font-weight: 600;
      color: var(--muted);
    }
    .state-done { color: var(--done); }
    .state-in_progress { color: var(--wip); }
    .task-title {
      margin: 0;
      font-size: 14px;
      font-weight: 600;
    }
    .task-note {
      margin: 8px 0 0;
      font-size: 12px;
      color: var(--muted);
    }
    .hidden { display: none !important; }
  </style>
</head>
<body>
  <div class="wrap">
    <header>
      <div>
        <div class="eyebrow">Rust Engine Workspace &bull; ${escapeHtml(meta.version)}</div>
        <h1>RustCraft</h1>
        <p class="sub">
          Native Rust multi-platform voxel engine (Desktop, Android, PS Vita, WebAssembly).
          ${wasmReady ? 'WebAssembly bundle detected in web/pkg/.' : 'Compile the WASM bundle locally with ./scripts/build_web.sh to launch the playable browser build here.'}
        </p>
      </div>
      <div class="stats">
        <div class="stat"><strong>${roadmap.counts.in_progress + roadmap.counts.done}</strong><span>Implemented</span></div>
        <div class="stat"><strong>${roadmap.counts.todo}</strong><span>Remaining</span></div>
        <div class="stat"><strong>${roadmap.counts.total}</strong><span>Total Tasks</span></div>
      </div>
    </header>

    <div class="toolbar">
      <div class="filters" role="group" aria-label="Filter roadmap tasks">
        <button class="btn active" data-filter="all" type="button">All (${roadmap.counts.total})</button>
        <button class="btn" data-filter="in_progress" type="button">Implemented (${roadmap.counts.in_progress})</button>
        <button class="btn" data-filter="done" type="button">Verified (${roadmap.counts.done})</button>
        <button class="btn" data-filter="todo" type="button">Pending (${roadmap.counts.todo})</button>
      </div>
      <div>
        <a class="btn" href="/web/index.html">Open Web Shell</a>
      </div>
    </div>

    <section class="commands">
      <h2>Local Cargo Verification &amp; WebAssembly Build</h2>
      <pre>cargo check --all-targets
cargo test --lib
cargo check --target wasm32-unknown-unknown --lib
cargo check --target aarch64-linux-android --lib
./scripts/build_web.sh</pre>
    </section>

    <main id="roadmap-list">${sectionsHtml}</main>
  </div>

  <script>
    const buttons = document.querySelectorAll('[data-filter]');
    const cards = document.querySelectorAll('.task');
    buttons.forEach((btn) => {
      btn.addEventListener('click', () => {
        buttons.forEach((b) => b.classList.remove('active'));
        btn.classList.add('active');
        const filter = btn.dataset.filter;
        cards.forEach((card) => {
          const show = filter === 'all' || card.dataset.status === filter;
          card.classList.toggle('hidden', !show);
        });
      });
    });
  </script>
</body>
</html>`;
}

function serveStaticFile(filePath, res) {
  const resolved = path.resolve(filePath);
  const webDirPrefix = WEB_DIR.endsWith(path.sep) ? WEB_DIR : WEB_DIR + path.sep;
  if (resolved !== WEB_DIR && !resolved.startsWith(webDirPrefix)) {
    res.writeHead(403, { 'Content-Type': 'text/plain; charset=utf-8' });
    res.end('Forbidden');
    return;
  }
  fs.stat(resolved, (err, stat) => {
    if (err || !stat.isFile()) {
      res.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' });
      res.end('Not found');
      return;
    }
    const ext = path.extname(resolved).toLowerCase();
    res.writeHead(200, {
      'Content-Type': MIME_TYPES[ext] || 'application/octet-stream',
      'Cache-Control': 'no-cache',
    });
    fs.createReadStream(resolved).pipe(res);
  });
}

const server = http.createServer((req, res) => {
  let pathname;
  try {
    const reqUrl = new URL(req.url || '/', `http://${req.headers.host || 'localhost'}`);
    pathname = decodeURIComponent(reqUrl.pathname);
  } catch {
    res.writeHead(400, { 'Content-Type': 'text/plain; charset=utf-8' });
    res.end('Bad Request');
    return;
  }

  if (pathname === '/api/roadmap') {
    const body = JSON.stringify({ meta: readPackageMeta(), wasmReady: hasWasmBuild(), roadmap: parseRoadmap() });
    res.writeHead(200, { 'Content-Type': 'application/json; charset=utf-8' });
    res.end(body);
    return;
  }

  if (pathname === '/' || pathname === '/index.html') {
    if (hasWasmBuild()) {
      serveStaticFile(path.join(WEB_DIR, 'index.html'), res);
    } else {
      res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-cache' });
      res.end(renderDashboardHtml());
    }
    return;
  }

  if (pathname.startsWith('/web/')) {
    const rel = pathname.slice('/web/'.length) || 'index.html';
    serveStaticFile(path.join(WEB_DIR, rel), res);
    return;
  }

  // Fallback for root-relative web assets (style.css, app.js, pkg/*, soundtracks/*)
  serveStaticFile(path.join(WEB_DIR, pathname.replace(/^\/+/, '')), res);
});

const HOST = process.env.HOST || '127.0.0.1';
server.listen(PORT, HOST, () => {
  console.log(`RustCraft dev server listening on http://${HOST}:${PORT}`);
});
