#!/usr/bin/env bash
set -Eeuo pipefail

SERVICE_NAME="rustcraft-anarchy-s1"
SERVICE_USER="rustcraft-anarchy-s1"
INSTALL_DIR="/usr/local/bin"
INSTALL_BINARY="$INSTALL_DIR/rustcraft-server"
DATA_DIR="/var/lib/rustcraft-anarchy-s1"

DEFAULT_URL="https://cdn.dsh.yt/cdn/rustcraft/server/amd64/rustcraft-server-x86_64-unknown-linux-gnu.tar.gz"
DEFAULT_PORT="26655"
MAX_PLAYERS="32"
DIFFICULTY="normal"
SEED_NAME="rustcraft"
SEED_NUM="258611388"
SPAWN_X="8.5"
SPAWN_Y="28.1"
SPAWN_Z="8.5"
MOTD="rustcraft-anarchy-s1"
RELAY_ADDRESS="relay.rustcraft.dsh.yt:26657"
RELAY_CODE="${RUSTCRAFT_RELAY_CODE:-}"

URL="${RUSTCRAFT_SERVER_URL:-$DEFAULT_URL}"
EXPECTED_SHA256="${RUSTCRAFT_ARCHIVE_SHA256:-}"
ALLOW_UNVERIFIED=0
PORT="$DEFAULT_PORT"
FORCE_CONFIG=0

usage() {
    cat <<EOF
Usage: sudo $0 [--url URL] [--sha256 HEX] [--relay-code CODE] [--port PORT] [--force-config]

Download rustcraft-server from CDN and install it as a systemd/OpenRC service
($SERVICE_NAME) suitable for Ubuntu 24.04 Proxmox LXC containers.

Defaults:
  URL:         $DEFAULT_URL
  Port:        $DEFAULT_PORT
  Max players: $MAX_PLAYERS
  Difficulty:  $DIFFICULTY
  Seed:        $SEED_NAME ($SEED_NUM)
  Data dir:    $DATA_DIR

Options:
  --url URL          Override HTTPS download URL (or set RUSTCRAFT_SERVER_URL)
  --sha256 HEX       Expected SHA-256 checksum of archive (or set RUSTCRAFT_ARCHIVE_SHA256)
  --allow-unverified Skip SHA-256 verification (NOT recommended)
  --relay-code CODE  Set relay-code (or set RUSTCRAFT_RELAY_CODE)
  --port PORT        Override TCP server port (default: $DEFAULT_PORT)
  --force-config     Overwrite existing $DATA_DIR/server.properties
  -h, --help      Show this help message
EOF
}

while [[ "$#" -gt 0 ]]; do
    case "$1" in
        --url)
            [[ "$#" -ge 2 ]] || { echo "Error: --url requires a value." >&2; exit 2; }
            URL="$2"
            shift 2
            ;;
        --sha256)
            [[ "$#" -ge 2 ]] || { echo "Error: --sha256 requires a 64-char hex digest." >&2; exit 2; }
            EXPECTED_SHA256="$2"
            shift 2
            ;;
        --allow-unverified)
            ALLOW_UNVERIFIED=1
            shift
            ;;
        --relay-code)
            [[ "$#" -ge 2 ]] || { echo "Error: --relay-code requires a value." >&2; exit 2; }
            RELAY_CODE="$2"
            shift 2
            ;;
        --port)
            [[ "$#" -ge 2 ]] || { echo "Error: --port requires a value." >&2; exit 2; }
            PORT="$2"
            shift 2
            ;;
        --force-config)
            FORCE_CONFIG=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Error: unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if [[ ! "$PORT" =~ ^[0-9]{1,5}$ ]] || ((10#$PORT < 1 || 10#$PORT > 65535)); then
    echo "Error: port must be a number from 1 to 65535." >&2
    exit 2
fi

if [[ "$URL" != https://* ]]; then
    echo "Error: download URL must use https://." >&2
    exit 2
fi

if [[ "$ALLOW_UNVERIFIED" -ne 1 ]]; then
    if [[ ! "$EXPECTED_SHA256" =~ ^[0-9a-fA-F]{64}$ ]]; then
        echo "Error: pass --sha256 <64-hex-digest> (or set RUSTCRAFT_ARCHIVE_SHA256) to verify the download, or pass --allow-unverified to bypass." >&2
        exit 2
    fi
fi

if ((EUID != 0)); then
    echo "Error: run this installer as root (for example: sudo $0)." >&2
    exit 1
fi

NOLOGIN="/usr/sbin/nologin"
if [[ ! -x "$NOLOGIN" ]]; then
    NOLOGIN="/sbin/nologin"
fi
if [[ ! -x "$NOLOGIN" ]]; then
    NOLOGIN="/bin/false"
fi

SERVICE_MANAGER=""
if command -v systemctl >/dev/null 2>&1 && [[ -d /run/systemd/system ]]; then
    SERVICE_MANAGER="systemd"
elif command -v rc-update >/dev/null 2>&1 && command -v rc-service >/dev/null 2>&1; then
    SERVICE_MANAGER="openrc"
else
    echo "Error: no active systemd or OpenRC service manager was found." >&2
    echo "Run this inside a systemd/OpenRC LXC container, or start its init system first." >&2
    exit 1
fi

ensure_dependencies() {
    local missing=()
    command -v tar >/dev/null 2>&1 || missing+=(tar)
    if ! command -v curl >/dev/null 2>&1 && ! command -v wget >/dev/null 2>&1; then
        missing+=(curl)
    fi
    if [[ ! -e /etc/ssl/certs/ca-certificates.crt ]]; then
        missing+=(ca-certificates)
    fi

    if ((${#missing[@]} > 0)); then
        if command -v apt-get >/dev/null 2>&1; then
            echo "==> Installing missing dependencies (${missing[*]})..."
            export DEBIAN_FRONTEND=noninteractive
            apt-get update -qq
            apt-get install -y --no-install-recommends "${missing[@]}"
        else
            echo "Error: missing required tools (${missing[*]}) and apt-get is unavailable." >&2
            exit 1
        fi
    fi

    if ! command -v install >/dev/null 2>&1; then
        echo "Error: the 'install' utility is required." >&2
        exit 1
    fi
}

ensure_dependencies

WORK_DIR="$(mktemp -d /tmp/rustcraft-anarchy-s1.XXXXXX)"
cleanup() {
    rm -rf "$WORK_DIR"
}
trap cleanup EXIT

ARCHIVE_PATH="$WORK_DIR/rustcraft-server.tar.gz"
EXTRACT_DIR="$WORK_DIR/extract"
mkdir -p "$EXTRACT_DIR"

echo "==> Downloading RustCraft server from $URL..."
if command -v curl >/dev/null 2>&1; then
    curl -fsSL --retry 3 --retry-delay 2 "$URL" -o "$ARCHIVE_PATH"
elif command -v wget >/dev/null 2>&1; then
    wget -qO "$ARCHIVE_PATH" "$URL"
else
    echo "Error: neither curl nor wget is available." >&2
    exit 1
fi

if [[ ! -s "$ARCHIVE_PATH" ]]; then
    echo "Error: downloaded archive is empty: $ARCHIVE_PATH" >&2
    exit 1
fi

if [[ "$ALLOW_UNVERIFIED" -ne 1 ]]; then
    echo "==> Verifying archive SHA-256 checksum..."
    if command -v sha256sum >/dev/null 2>&1; then
        ACTUAL_SHA256="$(sha256sum "$ARCHIVE_PATH" | awk '{print $1}')"
    elif command -v shasum >/dev/null 2>&1; then
        ACTUAL_SHA256="$(shasum -a 256 "$ARCHIVE_PATH" | awk '{print $1}')"
    else
        echo "Error: neither sha256sum nor shasum is available to verify archive integrity." >&2
        exit 1
    fi
    if [[ "${ACTUAL_SHA256,,}" != "${EXPECTED_SHA256,,}" ]]; then
        echo "Error: SHA-256 mismatch! Expected ${EXPECTED_SHA256,,}, got ${ACTUAL_SHA256,,}" >&2
        exit 1
    fi
fi

echo "==> Extracting server package..."
tar -xzf "$ARCHIVE_PATH" -C "$EXTRACT_DIR"

SOURCE_BINARY="$(find "$EXTRACT_DIR" -maxdepth 3 -type f -name 'rustcraft-server' | head -n 1 || true)"
if [[ -z "$SOURCE_BINARY" || ! -s "$SOURCE_BINARY" ]]; then
    echo "Error: 'rustcraft-server' executable not found inside archive." >&2
    exit 1
fi
chmod +x "$SOURCE_BINARY"

if ! id -u "$SERVICE_USER" >/dev/null 2>&1; then
    if command -v useradd >/dev/null 2>&1; then
        useradd --system --no-create-home --shell "$NOLOGIN" "$SERVICE_USER"
    elif command -v adduser >/dev/null 2>&1; then
        adduser -S -D -H -s "$NOLOGIN" "$SERVICE_USER"
    else
        echo "Error: cannot create the restricted '$SERVICE_USER' service account." >&2
        exit 1
    fi
fi

SERVICE_GROUP="$(id -gn "$SERVICE_USER")"
install -d -o "$SERVICE_USER" -g "$SERVICE_GROUP" -m 0750 "$DATA_DIR"
install -d -o "$SERVICE_USER" -g "$SERVICE_GROUP" -m 0750 "$DATA_DIR/logs"

CONFIG_PATH="$DATA_DIR/server.properties"
if [[ ! -f "$CONFIG_PATH" || "$FORCE_CONFIG" -eq 1 ]]; then
    echo "==> Writing $CONFIG_PATH..."
    cat > "$CONFIG_PATH" <<EOF
# RustCraft Dedicated Server configuration ($SERVICE_NAME)
server-port=$PORT
# seed: $SEED_NAME
level-seed=$SEED_NUM
motd=$MOTD
max-players=$MAX_PLAYERS
pvp=true
gamemode=survival
difficulty=$DIFFICULTY
view-distance=8
spawn-x=$SPAWN_X
spawn-y=$SPAWN_Y
spawn-z=$SPAWN_Z
logs-dir=logs
max-log-size-mb=20
relay-address=$RELAY_ADDRESS
relay-code=$RELAY_CODE
EOF
else
    echo "==> Keeping existing $CONFIG_PATH (pass --force-config to overwrite)."
fi
chown "$SERVICE_USER:$SERVICE_GROUP" "$CONFIG_PATH"
chmod 0640 "$CONFIG_PATH"

if [[ "$SERVICE_MANAGER" == "systemd" ]] && systemctl is-active --quiet "$SERVICE_NAME.service"; then
    echo "==> Stopping existing $SERVICE_NAME.service before binary update..."
    systemctl stop "$SERVICE_NAME.service"
elif [[ "$SERVICE_MANAGER" == "openrc" ]] && rc-service "$SERVICE_NAME" status >/dev/null 2>&1; then
    echo "==> Stopping existing $SERVICE_NAME service before binary update..."
    rc-service "$SERVICE_NAME" stop
fi

install -d -m 0755 "$INSTALL_DIR"
install -o root -g root -m 0755 "$SOURCE_BINARY" "$INSTALL_BINARY"

if [[ "$SERVICE_MANAGER" == "systemd" ]]; then
    UNIT_PATH="/etc/systemd/system/$SERVICE_NAME.service"
    install -d -m 0755 /etc/systemd/system
    cat > "$UNIT_PATH" <<EOF
[Unit]
Description=RustCraft Dedicated Server ($SERVICE_NAME)
Wants=network-online.target
After=network-online.target

[Service]
Type=simple
User=$SERVICE_USER
Group=$SERVICE_GROUP
WorkingDirectory=$DATA_DIR
ExecStart=$INSTALL_BINARY --server --port $PORT --seed $SEED_NUM
Restart=on-failure
RestartSec=3
NoNewPrivileges=true
LimitNOFILE=65536

[Install]
WantedBy=multi-user.target
EOF
    chmod 0644 "$UNIT_PATH"
    systemctl daemon-reload
    systemctl enable "$SERVICE_NAME.service"
    systemctl restart "$SERVICE_NAME.service"
    echo "Installed and started $SERVICE_NAME.service on TCP port $PORT (seed: $SEED_NAME / $SEED_NUM, max-players: $MAX_PLAYERS, difficulty: $DIFFICULTY)."
    echo "Status: systemctl status $SERVICE_NAME.service"
    echo "Logs:   journalctl -u $SERVICE_NAME.service -f"
elif [[ "$SERVICE_MANAGER" == "openrc" ]]; then
    INIT_PATH="/etc/init.d/$SERVICE_NAME"
    install -d -m 0755 /etc/init.d
    cat > "$INIT_PATH" <<EOF
#!/sbin/openrc-run
description="RustCraft Dedicated Server ($SERVICE_NAME)"
command="$INSTALL_BINARY"
command_args="--server --port $PORT --seed $SEED_NUM"
command_user="$SERVICE_USER"
command_background=true
pidfile="/run/\${RC_SVCNAME}.pid"
directory="$DATA_DIR"

depend() {
    need net
}
EOF
    chmod 0755 "$INIT_PATH"
    rc-update add "$SERVICE_NAME" default
    rc-service "$SERVICE_NAME" start
    echo "Installed and started the OpenRC service $SERVICE_NAME on TCP port $PORT."
    echo "Status: rc-service $SERVICE_NAME status"
fi

echo "Allow inbound TCP port $PORT in the Proxmox/host firewall and forward $PORT -> this LXC if behind NAT."
