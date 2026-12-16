#!/usr/bin/env sh
# Create a dedicated SSH key for chai relay_rotate and update the local chai config.
# Run on the machine that runs the chai service, after installing the relay server
# with install.sh --egress warp and allowing root SSH to the relay VPS.
set -eu

MODE_DRY_RUN=0
MODE_NO_CONFIG=0
RELAY_IP=
KNOWN_HOSTS=

usage() {
    cat <<'EOF'
Usage: setup-rotation.sh --relay-ip <IP> [--dry-run] [--no-config] [--known-hosts <path>]

Creates a dedicated root-only SSH key for chai relay_rotate, prints the forced
command line for the relay VPS's /root/.ssh/authorized_keys, and updates the
system chai config with relay_rotate =.

Options:
  --relay-ip <IP>      public IPv4 address of your relay VPS (required)
  --known-hosts <path> SSH known_hosts file readable by the service account
  --no-config          only create the key and print the lines; do not edit config
  --dry-run            print the planned paths and lines without changing anything
  -h, --help           show this help
EOF
}

say() {
    printf '%s\n' "$*"
}

die() {
    printf 'relay-server rotation: %s\n' "$*" >&2
    exit 1
}

while [ $# -gt 0 ]; do
    case "$1" in
        --relay-ip)
            [ $# -ge 2 ] || die "--relay-ip requires an IPv4 address"
            RELAY_IP=$2
            shift
            ;;
        --relay-ip=*) RELAY_IP=${1#--relay-ip=} ;;
        --known-hosts)
            [ $# -ge 2 ] || die "--known-hosts requires a path"
            KNOWN_HOSTS=$2
            shift
            ;;
        --known-hosts=*) KNOWN_HOSTS=${1#--known-hosts=} ;;
        --no-config) MODE_NO_CONFIG=1 ;;
        --dry-run) MODE_DRY_RUN=1 ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; die "unknown option: $1" ;;
    esac
    shift
done

[ -n "$RELAY_IP" ] || { usage >&2; die "--relay-ip is required"; }
printf '%s\n' "$RELAY_IP" | grep -Eq '^([0-9]{1,3}\.){3}[0-9]{1,3}$' \
    || die "--relay-ip must be a public IPv4 address"

OS=$(uname -s)
if [ "$OS" = Darwin ]; then
    KEY_DIR=/usr/local/etc/chai
    CONFIG=/usr/local/etc/chai/config.conf
else
    KEY_DIR=/etc/chai
    CONFIG=/etc/chai/config.conf
fi
KEY_PATH="$KEY_DIR/rotate_key"

if [ -z "$KNOWN_HOSTS" ]; then
    INVOKER_HOME=${HOME:-/root}
    if [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != root ]; then
        if [ "$OS" = Darwin ]; then
            INVOKER_HOME=$(dscl . -read "/Users/$SUDO_USER" NFSHomeDirectory 2>/dev/null | awk '{ print $2 }' || true)
        else
            INVOKER_HOME=$(getent passwd "$SUDO_USER" 2>/dev/null | cut -d: -f6 || true)
        fi
        [ -n "$INVOKER_HOME" ] || INVOKER_HOME=${HOME:-/root}
    fi
    KNOWN_HOSTS="$INVOKER_HOME/.ssh/known_hosts"
fi

if [ "$MODE_DRY_RUN" -eq 1 ]; then
    say "[dry-run] would create $KEY_PATH if missing (mode 600)"
    say "[dry-run] would use known_hosts: $KNOWN_HOSTS"
    say "[dry-run] would update relay_rotate = in $CONFIG if present, or print the line"
    exit 0
fi

if [ "$(id -u)" -ne 0 ]; then
    die "run this with sudo so the key is readable only by the chai service"
fi
command -v ssh-keygen >/dev/null 2>&1 || die "ssh-keygen is required"

install -d -m 700 "$KEY_DIR"
if [ ! -f "$KEY_PATH" ]; then
    ssh-keygen -q -t ed25519 -N '' -f "$KEY_PATH" -C chai-relay-rotate
fi
chmod 600 "$KEY_PATH"
PUB=$(cat "$KEY_PATH.pub")
AUTH_LINE="command=\"/usr/local/sbin/chai-relay-warp-sshd.sh\",no-port-forwarding,no-agent-forwarding,no-pty,no-X11-forwarding $PUB"
ROTATE_LINE="relay_rotate = /usr/bin/ssh -i $KEY_PATH -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$KNOWN_HOSTS root@$RELAY_IP rotate"

if [ "$MODE_NO_CONFIG" -eq 0 ] && [ -f "$CONFIG" ]; then
    backup="$CONFIG.bak.$(date +%Y%m%d%H%M%S)"
    cp -a "$CONFIG" "$backup"
    temporary=$(mktemp)
    awk -v line="$ROTATE_LINE" '
        BEGIN { done = 0 }
        /^relay_rotate =/ {
            if (!done) { print line; done = 1 }
            next
        }
        { print }
        END { if (!done) print line }
    ' "$CONFIG" > "$temporary"
    cat "$temporary" > "$CONFIG"
    rm -f "$temporary"
    chmod 600 "$CONFIG"
    say "Updated $CONFIG (backup: $backup)"
else
    say "Add this line to $CONFIG:"
    say "  $ROTATE_LINE"
fi

if ! ssh-keygen -F "$RELAY_IP" -f "$KNOWN_HOSTS" >/dev/null 2>&1; then
    say ""
    say "Host key for $RELAY_IP is not in $KNOWN_HOSTS yet."
    say "From the user account that connects to the VPS, run:"
    say "  ssh-keyscan -t ed25519 $RELAY_IP >> $KNOWN_HOSTS"
fi

say ""
say "On the relay VPS, append this line to /root/.ssh/authorized_keys:"
say "  $AUTH_LINE"
say ""
say "Test the forced command from this machine:"
say "  sudo ssh -i $KEY_PATH -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$KNOWN_HOSTS root@$RELAY_IP status"
say ""
say "Expected output includes ip=..., loc=..., warp=on. Then restart chai:"
say "  sudo chai service restart"
