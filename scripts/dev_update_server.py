#!/usr/bin/env python3
"""
RustCraft Over-The-Air (OTA) Development Update Server for PS Vita & Android.

- Responds to UDP LAN auto-discovery pings on port 26657 (`RUSTCRAFT_OTA_PING`).
- Serves `/manifest.txt`, `/vita/eboot.bin`, `/android/librustcraft.so`, and `/assets.zip`
  over multi-threaded HTTP on port 26658.
- Live-watches build outputs on disk: recompile with `./scripts/build_vita.sh --fast` or
  `./scripts/build_android.sh --fast` while this server stays running!
"""

import argparse
import datetime
import hashlib
import hmac
import os
import shutil
import socket
import sys
import threading
import time
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

OTA_DISCOVERY_PORT = 26657
OTA_HTTP_PORT = 26658
OTA_PING_PREFIX = "RUSTCRAFT_OTA_PING"
OTA_SERVER_PREFIX = "RUSTCRAFT_OTA_SERVER"

PROJECT_ROOT = Path(__file__).resolve().parent.parent


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while True:
            chunk = f.read(131072)
            if not chunk:
                break
            h.update(chunk)
    return h.hexdigest()


def format_mtime(mtime: float) -> str:
    return datetime.datetime.fromtimestamp(mtime).strftime("%Y-%m-%d %H:%M:%S")


def detect_lan_ips() -> list[str]:
    ips: list[str] = []
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            s.connect(("8.8.8.8", 80))
            ip = s.getsockname()[0]
            if ip and not ip.startswith("127."):
                ips.append(ip)
    except OSError:
        pass
    try:
        for info in socket.getaddrinfo(socket.gethostname(), None, socket.AF_INET):
            ip = info[4][0]
            if ip and not ip.startswith("127.") and ip not in ips:
                ips.append(ip)
    except OSError:
        pass
    return ips or ["127.0.0.1"]


class ArtifactState:
    def __init__(
        self,
        explicit_vita: Path | None,
        explicit_android: Path | None,
        include_assets: bool,
        include_soundtracks: bool = False,
        signing_key: str = "",
    ):
        self.explicit_vita = explicit_vita
        self.explicit_android = explicit_android
        self.include_assets = include_assets
        self.include_soundtracks = include_soundtracks
        self.signing_key = signing_key
        self.lock = threading.Lock()

        self._file_cache: dict[str, tuple[int, int, str, str]] = {}
        self._assets_sig: tuple | None = None
        self._assets_info: tuple[Path, int, str] | None = None
        self._last_logged_vita: str = ""
        self._last_logged_android: str = ""
        self._last_logged_assets: str = ""

    def resolve_vita_eboot(self) -> Path | None:
        if self.explicit_vita:
            return self.explicit_vita if self.explicit_vita.is_file() else None
        candidates = [
            PROJECT_ROOT / "target/vita_build/eboot.bin",
            PROJECT_ROOT / "target/vita_build_debug/eboot.bin",
        ]
        existing = [p for p in candidates if p.is_file()]
        if not existing:
            return None
        return max(existing, key=lambda p: p.stat().st_mtime_ns)

    def resolve_android_so(self) -> Path | None:
        if self.explicit_android:
            return self.explicit_android if self.explicit_android.is_file() else None
        candidates = [
            PROJECT_ROOT / "android/app/src/main/jniLibs/arm64-v8a/librustcraft.so",
            PROJECT_ROOT / "target/aarch64-linux-android/release/librustcraft.so",
        ]
        existing = [p for p in candidates if p.is_file()]
        if not existing:
            return None
        return max(existing, key=lambda p: p.stat().st_mtime_ns)

    def _inspect_binary(self, path: Path | None) -> tuple[Path, int, str, str] | None:
        if path is None or not path.is_file():
            return None
        st = path.stat()
        key = str(path.resolve())
        cached = self._file_cache.get(key)
        if cached and cached[0] == st.st_size and cached[1] == st.st_mtime_ns:
            return path, st.st_size, cached[2], cached[3]
        digest = sha256_file(path)
        ver = format_mtime(st.st_mtime)
        self._file_cache[key] = (st.st_size, st.st_mtime_ns, digest, ver)
        return path, st.st_size, digest, ver

    def _ensure_assets_bundle(self) -> tuple[Path, int, str] | None:
        if not self.include_assets:
            return None
        folders = ("mods", "soundtracks") if self.include_soundtracks else ("mods",)
        entries: list[tuple[str, Path, int, int]] = []
        for folder_name in folders:
            root = PROJECT_ROOT / folder_name
            if not root.is_dir():
                continue
            for dirpath, _, filenames in os.walk(root):
                for fname in sorted(filenames):
                    fpath = Path(dirpath) / fname
                    try:
                        st = fpath.stat()
                    except OSError:
                        continue
                    rel = fpath.relative_to(PROJECT_ROOT).as_posix()
                    entries.append((rel, fpath, st.st_size, st.st_mtime_ns))

        if not entries:
            return None

        sig = tuple((rel, sz, mt) for rel, _, sz, mt in entries)
        if self._assets_sig == sig and self._assets_info and self._assets_info[0].is_file():
            return self._assets_info

        cache_dir = PROJECT_ROOT / "target/ota_cache"
        cache_dir.mkdir(parents=True, exist_ok=True)
        out_zip = cache_dir / "assets.zip"
        tmp_zip = cache_dir / "assets.zip.tmp"

        with zipfile.ZipFile(tmp_zip, "w") as zf:
            for rel, fpath, _, _ in entries:
                ext = fpath.suffix.lower()
                compress = (
                    zipfile.ZIP_STORED
                    if ext in (".ogg", ".opus", ".mp3", ".png", ".jpg")
                    else zipfile.ZIP_DEFLATED
                )
                zf.write(fpath, arcname=rel, compress_type=compress)

        tmp_zip.replace(out_zip)
        size = out_zip.stat().st_size
        digest = sha256_file(out_zip)
        self._assets_sig = sig
        self._assets_info = (out_zip, size, digest)
        return self._assets_info

    def snapshot(self) -> dict:
        with self.lock:
            vita = self._inspect_binary(self.resolve_vita_eboot())
            android = self._inspect_binary(self.resolve_android_so())
            assets = self._ensure_assets_bundle()

            if vita and vita[2] != self._last_logged_vita:
                if self._last_logged_vita:
                    ts = datetime.datetime.now().strftime("%H:%M:%S")
                    print(
                        f"[{ts}] ♻ Updated PS Vita binary detected: {vita[0].relative_to(PROJECT_ROOT)} "
                        f"({vita[1] / (1024 * 1024):.2f} MB, sha256={vita[2][:12]}...)"
                    )
                self._last_logged_vita = vita[2]

            if android and android[2] != self._last_logged_android:
                if self._last_logged_android:
                    ts = datetime.datetime.now().strftime("%H:%M:%S")
                    print(
                        f"[{ts}] ♻ Updated Android binary detected: {android[0].relative_to(PROJECT_ROOT)} "
                        f"({android[1] / (1024 * 1024):.2f} MB, sha256={android[2][:12]}...)"
                    )
                self._last_logged_android = android[2]

            if assets and assets[2] != self._last_logged_assets:
                if self._last_logged_assets:
                    ts = datetime.datetime.now().strftime("%H:%M:%S")
                    print(
                        f"[{ts}] ♻ Updated mods/soundtracks bundle: {assets[1] / (1024 * 1024):.2f} MB "
                        f"(sha256={assets[2][:12]}...)"
                    )
                self._last_logged_assets = assets[2]

            return {"vita": vita, "android": android, "assets": assets}

    def render_manifest(self) -> str:
        snap = self.snapshot()
        lines = ["format=1"]

        vita = snap["vita"]
        assets = snap["assets"]
        if vita:
            _, size, sha, ver = vita
            lines.extend([
                f"vita_sha256={sha}",
                f"vita_size={size}",
                f"vita_version={ver}",
                "vita_url=vita/eboot.bin",
            ])
        if assets:
            _, a_size, a_sha = assets
            lines.extend([
                f"vita_assets_sha256={a_sha}",
                f"vita_assets_size={a_size}",
                "vita_assets_url=assets.zip",
            ])

        android = snap["android"]
        if android:
            _, size, sha, ver = android
            lines.extend([
                f"android_sha256={sha}",
                f"android_size={size}",
                f"android_version={ver}",
                "android_url=android/librustcraft.so",
            ])
        if assets:
            _, a_size, a_sha = assets
            lines.extend([
                f"android_assets_sha256={a_sha}",
                f"android_assets_size={a_size}",
                "android_assets_url=assets.zip",
            ])

        if self.signing_key:
            canonical = "\n".join(lines).encode("utf-8")
            mac = hmac.new(self.signing_key.encode("utf-8"), canonical, hashlib.sha256).hexdigest()
            lines.append(f"manifest_hmac_sha256={mac}")
        return "\n".join(lines) + "\n"


def run_udp_discovery_daemon(http_port: int, discovery_port: int, stop_event: threading.Event) -> None:
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
    try:
        sock.bind(("0.0.0.0", discovery_port))
    except OSError as exc:
        print(f"⚠ Could not bind UDP discovery port {discovery_port}: {exc}", file=sys.stderr)
        return

    sock.settimeout(0.5)
    announce = f"{OTA_SERVER_PREFIX}:{http_port}".encode("utf-8")
    last_bcast = 0.0

    while not stop_event.is_set():
        now = time.monotonic()
        if now - last_bcast >= 1.2:
            last_bcast = now
            try:
                sock.sendto(announce, ("255.255.255.255", discovery_port))
            except OSError:
                pass

        try:
            data, addr = sock.recvfrom(512)
        except socket.timeout:
            continue
        except OSError:
            break

        msg = data.decode("utf-8", errors="ignore").strip()
        if msg.startswith(OTA_PING_PREFIX):
            try:
                sock.sendto(announce, addr)
                ts = datetime.datetime.now().strftime("%H:%M:%S")
                device = msg.split(":", 1)[1] if ":" in msg else "device"
                print(f"[{ts}] 📡 Discovery ping from {device} ({addr[0]}) -> offered port {http_port}")
            except OSError:
                pass

    sock.close()


def make_http_handler(state: ArtifactState):
    class OtaRequestHandler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.0"

        def log_message(self, fmt: str, *args) -> None:
            pass

        def do_GET(self) -> None:
            clean_path = self.path.split("?", 1)[0]
            client_ip = self.client_address[0]
            ts = datetime.datetime.now().strftime("%H:%M:%S")

            if clean_path in ("/", "/index.html"):
                body = self._render_status_html().encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
                return

            if clean_path == "/manifest.txt":
                manifest_bytes = state.render_manifest().encode("utf-8")
                print(f"[{ts}] 🔍 Manifest check from {client_ip}")
                self.send_response(200)
                self.send_header("Content-Type", "text/plain; charset=utf-8")
                self.send_header("Content-Length", str(len(manifest_bytes)))
                self.end_headers()
                self.wfile.write(manifest_bytes)
                return

            snap = state.snapshot()
            target_info = None
            label = ""
            if clean_path == "/vita/eboot.bin" and snap["vita"]:
                target_info = (snap["vita"][0], snap["vita"][1])
                label = "PS Vita eboot.bin"
            elif clean_path == "/android/librustcraft.so" and snap["android"]:
                target_info = (snap["android"][0], snap["android"][1])
                label = "Android librustcraft.so"
            elif clean_path == "/assets.zip" and snap["assets"]:
                target_info = (snap["assets"][0], snap["assets"][1])
                label = "Assets bundle (mods + soundtracks)"

            if target_info is None:
                self.send_error(404, "Artifact not built yet")
                return

            file_path, file_size = target_info
            print(f"[{ts}] ⬇ Sending {label} ({file_size / (1024 * 1024):.2f} MB) -> {client_ip} ...")
            t0 = time.monotonic()
            try:
                self.send_response(200)
                self.send_header("Content-Type", "application/octet-stream")
                self.send_header("Content-Length", str(file_size))
                self.end_headers()
                with file_path.open("rb") as f:
                    shutil.copyfileobj(f, self.wfile, length=131072)
                dt = max(0.001, time.monotonic() - t0)
                mbps = (file_size / (1024 * 1024)) / dt
                print(f"[{ts}] ✓ Completed {label} -> {client_ip} in {dt:.2f}s ({mbps:.1f} MB/s)")
            except (BrokenPipeError, ConnectionResetError):
                print(f"[{ts}] ⚠ Transfer aborted by {client_ip} ({label})")

        def _render_status_html(self) -> str:
            manifest = state.render_manifest()
            return (
                "<!doctype html><html><head><meta charset='utf-8'>"
                "<title>RustCraft OTA Server</title>"
                "<style>body{background:#12161f;color:#e0e6ed;font-family:monospace;padding:24px}"
                "pre{background:#1d2432;padding:16px;border-radius:8px;border-left:4px solid #4ad974}</style>"
                "</head><body><h2>RustCraft OTA Auto-Update Server</h2>"
                f"<pre>{manifest}</pre></body></html>"
            )

    return OtaRequestHandler


class ReusableThreadingHTTPServer(ThreadingHTTPServer):
    allow_reuse_address = True
    daemon_threads = True


def is_port_already_serving(port: int) -> bool:
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=0.35):
            return True
    except OSError:
        return False


def export_static_directory(state: ArtifactState, out_dir: Path) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    snap = state.snapshot()
    (out_dir / "manifest.txt").write_text(state.render_manifest(), encoding="utf-8")
    if snap["vita"]:
        (out_dir / "vita").mkdir(parents=True, exist_ok=True)
        shutil.copy2(snap["vita"][0], out_dir / "vita/eboot.bin")
    if snap["android"]:
        (out_dir / "android").mkdir(parents=True, exist_ok=True)
        shutil.copy2(snap["android"][0], out_dir / "android/librustcraft.so")
    if snap["assets"]:
        shutil.copy2(snap["assets"][0], out_dir / "assets.zip")
    print(f"✓ Exported static OTA repository to: {out_dir}")


def main() -> None:
    parser = argparse.ArgumentParser(description="RustCraft PS Vita & Android OTA Auto-Update Server")
    parser.add_argument("--port", type=int, default=OTA_HTTP_PORT, help=f"HTTP port (default: {OTA_HTTP_PORT})")
    parser.add_argument(
        "--discovery-port",
        type=int,
        default=OTA_DISCOVERY_PORT,
        help=f"UDP LAN discovery port (default: {OTA_DISCOVERY_PORT})",
    )
    parser.add_argument("--vita-eboot", type=Path, default=None, help="Explicit path to PS Vita eboot.bin")
    parser.add_argument("--android-so", type=Path, default=None, help="Explicit path to Android librustcraft.so")
    parser.add_argument("--no-assets", action="store_true", help="Skip syncing mods/ bundle")
    parser.add_argument(
        "--with-soundtracks",
        action="store_true",
        help="Also include soundtracks/ (~43 MB) in the OTA assets.zip bundle",
    )
    parser.add_argument("--export-dir", type=Path, default=None, help="Export static OTA directory and exit")
    parser.add_argument(
        "--signing-key",
        type=str,
        default=os.environ.get("RUSTCRAFT_OTA_SIGNING_KEY", ""),
        help="HMAC-SHA256 secret key used to sign /manifest.txt (or set RUSTCRAFT_OTA_SIGNING_KEY)",
    )
    args = parser.parse_args()

    state = ArtifactState(
        args.vita_eboot,
        args.android_so,
        include_assets=not args.no_assets,
        include_soundtracks=args.with_soundtracks,
        signing_key=args.signing_key,
    )

    if args.export_dir is not None:
        export_static_directory(state, args.export_dir)
        return

    if is_port_already_serving(args.port):
        print(
            f"✓ OTA server is already running on port {args.port} — "
            "it automatically picked up your new build from disk!"
        )
        return

    snap = state.snapshot()
    ips = detect_lan_ips()

    print("=" * 72)
    print("  RustCraft OTA Auto-Update Server (PS Vita & Android)")
    print("=" * 72)
    for ip in ips:
        print(f"  • LAN HTTP URL      : http://{ip}:{args.port}")
    print(f"  • UDP Discovery     : 0.0.0.0:{args.discovery_port} (Zero-Config Wi-Fi)")
    if snap["vita"]:
        p, sz, sha, ver = snap["vita"]
        print(f"  • PS Vita eboot.bin : {p.relative_to(PROJECT_ROOT)} ({sz / (1024 * 1024):.2f} MB | {ver} | {sha[:12]})")
    else:
        print("  • PS Vita eboot.bin : (not built yet — run ./scripts/build_vita.sh --fast)")
    if snap["android"]:
        p, sz, sha, ver = snap["android"]
        print(f"  • Android .so       : {p.relative_to(PROJECT_ROOT)} ({sz / (1024 * 1024):.2f} MB | {ver} | {sha[:12]})")
    else:
        print("  • Android .so       : (not built yet — run ./scripts/build_android.sh --fast)")
    if snap["assets"]:
        _, sz, sha = snap["assets"]
        print(f"  • Assets (mods+ost) : {sz / (1024 * 1024):.2f} MB (sha256={sha[:12]})")
    print("-" * 72)
    print("  Tip: Keep this running! Rebuilds via --fast are picked up automatically.")
    print(f"  Optional manual URL (updater.txt): url=http://{ips[0]}:{args.port}")
    print("=" * 72)

    stop_event = threading.Event()
    udp_thread = threading.Thread(
        target=run_udp_discovery_daemon,
        args=(args.port, args.discovery_port, stop_event),
        daemon=True,
    )
    udp_thread.start()

    def watch_loop() -> None:
        while not stop_event.is_set():
            time.sleep(1.5)
            try:
                state.snapshot()
            except Exception:
                pass

    watcher = threading.Thread(target=watch_loop, daemon=True)
    watcher.start()

    server = ReusableThreadingHTTPServer(("0.0.0.0", args.port), make_http_handler(state))
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\nShutting down OTA server...")
    finally:
        stop_event.set()
        server.server_close()


if __name__ == "__main__":
    main()
