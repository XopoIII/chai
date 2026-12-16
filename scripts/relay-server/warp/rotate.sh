#!/bin/sh
# Rotates the WARP egress used by nginx to an address not yet known to fail.
set -eu
exec 9>/run/chai-relay-warp-rotate.lock
if ! flock -n 9; then
    echo "rotation already running"
    exit 0
fi
bad=__BAD_LIST__
endpoints=__STATE_DIR__/endpoints
mkdir -p "$(dirname "$bad")" __STATE_DIR__
touch "$bad"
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
while [ "$attempt" -lt 16 ]; do
    index=$((index % count + 1))
    endpoint=$(sed -n "${index}p" "$endpoints")
    attempt=$((attempt + 1))
    sed -i "s#^Endpoint = .*#Endpoint = $endpoint#" __WG_CONF__
    systemctl restart wg-quick@__IFACE__
    sleep 1
    new=$(egress || true)
    if [ -n "$new" ] && [ "$new" != "$old" ] && ! grep -qxF "$new" "$bad"; then
        systemctl restart nginx
        echo "rotated $old -> $new"
        exit 0
    fi
done
echo "rotation failed: no clean egress after $attempt attempts (last ${new:-unknown})" >&2
exit 1
