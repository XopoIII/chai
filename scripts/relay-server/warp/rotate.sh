#!/bin/sh
# Rotates the WARP egress used by nginx to an address not yet known to fail.
set -eu
exec 9>/run/chai-relay-warp-rotate.lock
if ! flock -n 9; then
    echo "rotation already running" >&2
    exit 1
fi
bad=__BAD_LIST__
endpoints=__STATE_DIR__/endpoints
mkdir -p "$(dirname "$bad")" __STATE_DIR__
touch "$bad"
original=$(sed -n 's/^Endpoint = //p' __WG_CONF__ | head -n 1)
deadline=$(($(date +%s) + 18))
egress() {
    curl -sS --max-time 5 --interface __IFACE__ https://www.cloudflare.com/cdn-cgi/trace 2>/dev/null \
        | sed -n 's/^ip=//p' | head -n 1
}
old=$(egress || true)
if [ -n "$old" ] && ! grep -qxF "$old" "$bad"; then
    echo "$old" >> "$bad"
fi
if [ "$(wc -l < "$bad")" -gt 32 ]; then
    tail -n 32 "$bad" > "$bad.tmp"
    mv "$bad.tmp" "$bad"
fi
count=$(wc -l < "$endpoints")
if [ "$count" -lt 1 ]; then
    echo "rotation failed: no endpoints in $endpoints" >&2
    exit 1
fi
index=0
attempt=0
new=""
while [ "$attempt" -lt 16 ] && [ "$(date +%s)" -lt "$deadline" ]; do
    index=$((index % count + 1))
    endpoint=$(sed -n "${index}p" "$endpoints")
    attempt=$((attempt + 1))
    sed -i "s#^Endpoint = .*#Endpoint = $endpoint#" __WG_CONF__
    systemctl reset-failed wg-quick@__IFACE__ 2>/dev/null || true
    if ! systemctl restart wg-quick@__IFACE__; then
        echo "restart failed for $endpoint" >&2
        continue
    fi
    new=""
    while [ "$(date +%s)" -lt "$deadline" ]; do
        new=$(egress || true)
        [ -n "$new" ] && break
        sleep 1
    done
    if [ -n "$new" ] && [ "$new" != "$old" ] && ! grep -qxF "$new" "$bad"; then
        systemctl reset-failed nginx 2>/dev/null || true
        systemctl restart nginx
        echo "rotated $old -> $new"
        exit 0
    fi
done
echo "rotation failed: no clean egress after $attempt attempts (last ${new:-unknown})" >&2
if [ -n "$original" ]; then
    sed -i "s#^Endpoint = .*#Endpoint = $original#" __WG_CONF__
fi
systemctl reset-failed wg-quick@__IFACE__ nginx 2>/dev/null || true
systemctl restart wg-quick@__IFACE__ || true
systemctl reset-failed nginx 2>/dev/null || true
systemctl restart nginx || true
exit 1
