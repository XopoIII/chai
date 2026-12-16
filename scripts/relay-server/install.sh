#!/usr/bin/env sh
# Install, inspect or remove a chai relay server using nginx stream SNI passthrough.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
NGINX_CONF=/etc/nginx/nginx.conf
RELAY_CONF=/etc/nginx/chai-relay.conf
TEMPLATE="$SCRIPT_DIR/nginx-chai-relay.conf"
BACKUP_DIR=/var/backups/chai-relay
MARKER='# Managed by chai relay-server.'

MODE=install
EGRESS=direct
DRY_RUN=0
STAMP=$(date +%Y%m%d%H%M%S)

usage() {
    cat <<'EOF'
Usage: install.sh [--dry-run] [--uninstall] [--status] [--egress direct|warp]

Installs nginx stream SNI passthrough for chai on an Ubuntu/Debian VPS.
Only TCP 443 is served; unknown SNI names are closed through 127.0.0.1:9.

Options:
  --dry-run            print what would change, without changing anything
  --uninstall          remove the chai relay config, include line and optional WARP hooks
  --status             show the current relay config and listener state
  --egress direct|warp install a direct relay or add the optional WARP egress tunnel
  -h, --help           show this help

The script never changes the firewall. If UFW is active, allow TCP 443 yourself:
  sudo ufw allow 443/tcp
EOF
}

need_root() {
    if [ "$(id -u)" -ne 0 ]; then
        echo "relay-server: run this action with sudo" >&2
        exit 1
    fi
}

need_linux() {
    if [ "$(uname -s)" != "Linux" ]; then
        echo "relay-server: this installer targets a Linux VPS" >&2
        exit 1
    fi
}

say() {
    printf '%s\n' "$*"
}

die() {
    printf 'relay-server: %s\n' "$*" >&2
    exit 1
}

detect_resolver() {
    if command -v systemctl >/dev/null 2>&1 && systemctl is-active --quiet systemd-resolved 2>/dev/null; then
        say 127.0.0.53
        return
    fi
    if [ -r /etc/resolv.conf ]; then
        resolver=$(awk '/^nameserver[[:space:]]+/ { if ($2 ~ /^[0-9]+(\.[0-9]+){3}$/) { print $2; exit } }' /etc/resolv.conf)
        if [ -n "$resolver" ]; then
            say "$resolver"
            return
        fi
    fi
    say 1.1.1.1
}

public_ip() {
    ip=$(ip -4 route get 1.1.1.1 2>/dev/null | awk '{ for (i = 1; i <= NF; i++) if ($i == "src") { print $(i + 1); exit } }' || true)
    if [ -z "$ip" ]; then
        ip=$(hostname -I 2>/dev/null | awk '{ print $1 }' || true)
    fi
    if [ -n "$ip" ]; then
        say "$ip"
    else
        say "<VPS_IP>"
    fi
}

stream_available() {
    command -v nginx >/dev/null 2>&1 || return 1
    if nginx -V 2>&1 | grep -q -- '--with-stream'; then
        return 0
    fi
    grep -Rqs 'ngx_stream_module' /etc/nginx/modules-enabled 2>/dev/null
}

install_packages() {
    if command -v nginx >/dev/null 2>&1 && stream_available; then
        return
    fi
    command -v apt-get >/dev/null 2>&1 || die "install nginx with the stream module first"
    say "Installing nginx and the stream module..."
    apt-get update -qq
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq nginx libnginx-mod-stream >/dev/null
    stream_available || die "nginx is installed but the stream module is still unavailable"
}

write_include() {
    if grep -qxF "include $RELAY_CONF;" "$NGINX_CONF"; then
        return
    fi
    backup="$BACKUP_DIR/nginx.conf.$STAMP"
    cp -a "$NGINX_CONF" "$backup"
    temporary=$(mktemp)
    awk -v line="include $RELAY_CONF;" '
        BEGIN { done = 0 }
        !done && /^[[:space:]]*events[[:space:]]*\{/ { print line; done = 1 }
        { print }
        END { if (!done) print line }
    ' "$NGINX_CONF" > "$temporary"
    cat "$temporary" > "$NGINX_CONF"
    rm -f "$temporary"
    say "Added $RELAY_CONF to $NGINX_CONF (backup: $backup)"
}

remove_include() {
    [ -f "$NGINX_CONF" ] || return 0
    grep -qxF "include $RELAY_CONF;" "$NGINX_CONF" || return 0
    backup="$BACKUP_DIR/nginx.conf.$STAMP"
    cp -a "$NGINX_CONF" "$backup"
    temporary=$(mktemp)
    grep -vxF "include $RELAY_CONF;" "$NGINX_CONF" > "$temporary" || true
    cat "$temporary" > "$NGINX_CONF"
    rm -f "$temporary"
    say "Removed $RELAY_CONF from $NGINX_CONF (backup: $backup)"
}

reload_nginx() {
    command -v systemctl >/dev/null 2>&1 || die "systemd is required to manage nginx"
    if systemctl is-active --quiet nginx; then
        systemctl reload nginx
    else
        systemctl enable --now nginx
    fi
}

write_template() {
    resolver=$(detect_resolver)
    temporary=$(mktemp)
    sed "s/__RESOLVER__/$resolver/g" "$TEMPLATE" > "$temporary"
    if [ -f "$RELAY_CONF" ] && ! grep -qF "$MARKER" "$RELAY_CONF"; then
        rm -f "$temporary"
        die "$RELAY_CONF already exists and is not managed by chai relay-server; move it aside first"
    fi
    if [ -f "$RELAY_CONF" ]; then
        cp -a "$RELAY_CONF" "$BACKUP_DIR/chai-relay.conf.$STAMP"
    fi
    cat "$temporary" > "$RELAY_CONF"
    rm -f "$temporary"
    chmod 644 "$RELAY_CONF"
    say "Wrote $RELAY_CONF using resolver $resolver"
}

print_next() {
    ip=$(public_ip)
    say ""
    say "Relay server is ready."
    say "  relay = $ip"
    say ""
    say "Next steps on the machine that runs chai:"
    say "  chai relay check $ip"
    say "  chai relay add $ip"
    say "  chai check"
    say "  agy --model gemini-4-neon-high -p \"Reply with exactly OK\" --print-timeout 25s"
    say ""
    say "If UFW is active, allow TCP 443 on this VPS:"
    say "  sudo ufw allow 443/tcp"
    say ""
    say "The API can still reject the VPS egress by region. If a real Gemini request"
    say "returns 400 User location is not supported, see docs/relay-server.md: use a"
    say "clean VPS network or re-run this installer with --egress warp."
}

status() {
    say "chai relay server status"
    if ! command -v nginx >/dev/null 2>&1; then
        nginx_state=missing
    elif command -v systemctl >/dev/null 2>&1; then
        nginx_state=$(systemctl is-active nginx 2>/dev/null || say inactive)
    else
        nginx_state=installed
    fi
    say "  nginx:          $nginx_state"
    if [ -f "$RELAY_CONF" ] && grep -qF "$MARKER" "$RELAY_CONF"; then
        say "  config:         present ($RELAY_CONF)"
    else
        say "  config:         missing"
    fi
    if grep -qxF "include $RELAY_CONF;" "$NGINX_CONF" 2>/dev/null; then
        say "  nginx include:  present"
    else
        say "  nginx include:  missing"
    fi
    if command -v ss >/dev/null 2>&1; then
        if ss -ltn 2>/dev/null | grep -q ':443 '; then
            say "  port 443:       listening"
        else
            say "  port 443:       not listening"
        fi
    fi
    say "  public IPv4:    $(public_ip)"
    if [ -f /etc/chai-relay/warp/installed ]; then
        say "  egress:         WARP helper installed"
    else
        say "  egress:         direct"
    fi
}

install_relay() {
    if [ "$EGRESS" != direct ] && [ "$EGRESS" != warp ]; then
        die "--egress accepts direct or warp"
    fi
    if [ "$DRY_RUN" -eq 1 ]; then
        resolver=$(detect_resolver)
        say "[dry-run] would install nginx + libnginx-mod-stream if missing"
        say "[dry-run] would render $TEMPLATE -> $RELAY_CONF with resolver $resolver"
        say "[dry-run] would ensure include $RELAY_CONF in $NGINX_CONF"
        say "[dry-run] would validate with nginx -t and reload nginx"
        if [ "$EGRESS" = warp ]; then
            say "[dry-run] would install optional WARP egress via $SCRIPT_DIR/warp.sh install"
        fi
        say "[dry-run] would print relay = $(public_ip) and chai relay add steps"
        return
    fi
    need_root
    need_linux
    command -v systemctl >/dev/null 2>&1 || die "systemd is required"
    install_packages
    [ -f "$NGINX_CONF" ] || die "nginx config $NGINX_CONF not found"
    install -d -m 700 "$BACKUP_DIR"
    write_template
    write_include
    if ! nginx -t; then
        say "relay-server: nginx -t failed; restoring the previous relay config" >&2
        if [ -f "$BACKUP_DIR/chai-relay.conf.$STAMP" ]; then
            cp -a "$BACKUP_DIR/chai-relay.conf.$STAMP" "$RELAY_CONF"
        else
            rm -f "$RELAY_CONF"
        fi
        if [ -f "$BACKUP_DIR/nginx.conf.$STAMP" ]; then
            cp -a "$BACKUP_DIR/nginx.conf.$STAMP" "$NGINX_CONF"
        fi
        exit 1
    fi
    reload_nginx
    say "nginx reloaded"
    if [ "$EGRESS" = warp ]; then
        sh "$SCRIPT_DIR/warp.sh" install
    fi
    print_next
}

uninstall_relay() {
    need_root
    need_linux
    if [ -f "$RELAY_CONF" ]; then
        if grep -qF "$MARKER" "$RELAY_CONF"; then
            rm -f "$RELAY_CONF"
            say "Removed $RELAY_CONF"
        else
            die "$RELAY_CONF is not managed by chai relay-server; leaving it untouched"
        fi
    fi
    remove_include
    if command -v nginx >/dev/null 2>&1; then
        if nginx -t; then
            if command -v systemctl >/dev/null 2>&1 && systemctl is-active --quiet nginx; then
                systemctl reload nginx
            fi
        else
            say "warning: nginx -t still fails; inspect $NGINX_CONF" >&2
        fi
    fi
    if [ -f /etc/chai-relay/warp/installed ] && [ -f "$SCRIPT_DIR/warp.sh" ]; then
        sh "$SCRIPT_DIR/warp.sh" uninstall
    fi
    say "Backups are kept in $BACKUP_DIR"
    say "If you added a UFW rule for 443, remove it manually if no other service uses it."
}

while [ $# -gt 0 ]; do
    case "$1" in
        --dry-run) DRY_RUN=1 ;;
        --uninstall) MODE=uninstall ;;
        --status) MODE=status ;;
        --egress)
            [ $# -ge 2 ] || die "--egress requires direct or warp"
            EGRESS=$2
            shift
            ;;
        --egress=*) EGRESS=${1#--egress=} ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; die "unknown option: $1" ;;
    esac
    shift
done

case "$MODE" in
    install) install_relay ;;
    uninstall) uninstall_relay ;;
    status) status ;;
esac
