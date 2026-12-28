# Running your own relay server

English · [Russian](ru/relay-server.md)

A relay is a TLS/SNI passthrough, not a VPN and not a MITM proxy. chai opens a TCP
connection to your server on port 443, sends the TLS handshake for the real hostname, and
your server forwards the bytes to the destination resolved from that hostname. The
certificate stays end to end, so the server never needs the private key and cannot read or
modify HTTPS traffic.

This guide covers a small Ubuntu/Debian VPS running nginx's stream module, plus the
optional egress tunnel and `relay_rotate` setup used when Google rejects the VPS address by
region. For the relay model, candidate lists and the 30-minute set-aside period, see
[relays](relays.md). For the client-side service, see [service](service.md).

## Requirements

- A public IPv4 address and root SSH access to the VPS.
- Inbound TCP 443 allowed, and the same port open outbound from the VPS.
- An SSH port for administration; do not expose a proxy or SOCKS port publicly.
- A DNS resolver on the VPS that can resolve the target hostnames.
- A clean egress network. A supported country in a GeoIP database is not enough: Google
  can reject a datacenter ASN or a previously flagged prefix with
  `400 User location is not supported for the API use` while a generic IP lookup reports a
  supported country.

## Quick install with the helper scripts

The repository includes a small kit in [`scripts/relay-server`](../scripts/relay-server)
that installs the same nginx stream configuration without copying the config by hand.

On the relay VPS:

```sh
git clone https://github.com/XopoIII/chai
cd chai
sudo ./scripts/relay-server/install.sh --dry-run
sudo ./scripts/relay-server/install.sh
```

The installer installs nginx and the stream module when needed, writes
`/etc/nginx/chai-relay.conf` from the template, adds its include line to
`/etc/nginx/nginx.conf`, tests and reloads nginx, and prints the relay IP with the
commands to run on the chai machine. It never changes the firewall: if UFW is active, run
`sudo ufw allow 443/tcp` yourself. Backups of replaced configs are kept in
`/var/backups/chai-relay`.

Re-run `sudo ./scripts/relay-server/install.sh` after upgrading chai to refresh the
managed allowlist when a release adds a routed hostname; the previous config is backed up
and nginx is tested and reloaded.

Useful commands:

```sh
sudo ./scripts/relay-server/install.sh --status   # inspect config, include line and port 443
sudo ./scripts/relay-server/install.sh --uninstall # remove config, include line and WARP helper
sudo ./scripts/relay-server/install.sh --egress warp # add the optional WARP egress tunnel
```

The optional WARP script (`warp.sh`) uses interface `chai-warp`, table `10100`, mark
`0x101` and nftables table `chai_relay_warp`; its endpoints live in
`/etc/chai-relay/warp/endpoints`. It routes only nginx worker TCP/443 traffic through
WireGuard. Run `sudo ./scripts/relay-server/warp.sh status` to inspect it,
`sudo ./scripts/relay-server/warp.sh rotate` to change the egress address, or
`sudo ./scripts/relay-server/warp.sh uninstall` to remove it. If the nearest
WARP exit is rejected, pass another endpoint with `--endpoint HOST:PORT` or add several
lines to `endpoints`; rotation cycles through them. Public NAT64 gateways are third-party
services with their own rules, and your own tunnel or a clean VPS network is more reliable.

On the machine that runs chai, after adding the relay address, create the dedicated
rotation key with the helper:

```sh
sudo ./scripts/relay-server/setup-rotation.sh --relay-ip RELAY_IP
```

It creates a root-only key, updates `relay_rotate =` in the system chai config when the
config exists, and prints the forced-command line to append to
`/root/.ssh/authorized_keys` on the relay VPS. Copy that line to the VPS, test the printed
`status` command, then restart the chai service. The manual instructions below explain
each piece in detail.

## Steps

1. Install nginx with the stream module and open only TCP 443:
   ```sh
   sudo apt-get update
   sudo apt-get install -y nginx libnginx-mod-stream curl
   sudo ufw allow 443/tcp
   ```
   Check that nginx has the stream module:
   ```sh
   nginx -V 2>&1 | tr ' ' '\n' | grep stream
   ls /etc/nginx/modules-enabled/
   ```
   Ubuntu installs `50-mod-stream.conf` with the packaged module. If the module is loaded
   manually, keep `load_module modules/ngx_stream_module.so;` before the stream block.

2. Add the stream include to `/etc/nginx/nginx.conf` once, outside the `http { ... }`
   block:
   ```nginx
   include /etc/nginx/stream-enabled/*.conf;
   ```
   Create `/etc/nginx/stream-enabled/` and add `/etc/nginx/stream-enabled/chai-relay.conf`
   with an allowlist and a default reject. Only the names chai routes should be forwarded;
   an unknown SNI must never become an open proxy:
   ```nginx
   stream {
       # Use the VPS resolver. systemd-resolved uses 127.0.0.53; change this if the
       # package is not installed. ipv6=off keeps egress on IPv4.
       resolver 127.0.0.53 valid=60s ipv6=off;
       resolver_timeout 5s;

       map $ssl_preread_server_name $chai_target {
           default "";
           ~*^(.+\.)?google\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?google$ $ssl_preread_server_name;
           ~*^(.+\.)?googleapis\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?gstatic\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?google\.dev$ $ssl_preread_server_name;
           ~*^(.+\.)?googleusercontent\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?ai\.studio$ $ssl_preread_server_name;
           ~*^(.+\.)?deepmind\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?openai\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?chatgpt\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?oaistatic\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?oaiusercontent\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?sora\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?anthropic\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?claude\.ai$ $ssl_preread_server_name;
           ~*^(.+\.)?claude\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?github\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?githubcopilot\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?githubusercontent\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?microsoft\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?microsoft$ $ssl_preread_server_name;
           ~*^(.+\.)?bing\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?copilot\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?grok\.com$ $ssl_preread_server_name;
           ~*^(.+\.)?x\.ai$ $ssl_preread_server_name;
           ~*^(.+\.)?antigravity\.google$ $ssl_preread_server_name;
           ~*^(.+\.)?flowmusic\.app$ $ssl_preread_server_name;
           ~*^(.+\.)?producer\.ai$ $ssl_preread_server_name;
       }

       map $chai_target $chai_upstream {
           default $chai_target:443;
           "" 127.0.0.1:9;
       }

       server {
           listen 443;
           ssl_preread on;
           proxy_pass $chai_upstream;
           proxy_connect_timeout 10s;
           proxy_timeout 300s;
           proxy_socket_keepalive on;
           access_log off;
       }
   }
   ```
   The `127.0.0.1:9` target makes nginx close an unknown SNI instead of forwarding it.
   `resolver` values must be reachable from the VPS; if systemd-resolved is not used,
   replace `127.0.0.53` with the VPS DNS server. Do not enable TLS termination, a fake
   certificate or an HTTP `proxy_pass` for this relay.

3. Check and reload nginx, then verify the listener and the VPS resolver:
   ```sh
   sudo nginx -t
   sudo systemctl reload nginx
   ss -tlnp | grep ':443'
   getent ahosts daily-cloudcode-pa.googleapis.com
   ```

4. Verify from your workstation with a direct TLS probe, then add the address to chai:
   ```sh
   curl --resolve daily-cloudcode-pa.googleapis.com:443:RELAY_IP \
     -sS -o /dev/null -w '%{http_code} %{remote_ip}\n' \
     https://daily-cloudcode-pa.googleapis.com/
   chai relay check RELAY_IP
   chai relay add RELAY_IP
   chai check
   ```
   `curl` normally returns `404` or `401` without an OAuth token; that proves TLS and the
   passthrough, not model eligibility. `chai relay check` probes every routed surface.
   `chai check` runs `agy models`; it does not prove that a real Gemini generation is
   allowed, so also test a prompt through the service:
   ```sh
   agy --model gemini-4-neon-high -p "Reply with exactly OK" --print-timeout 25s
   ```
   Expected result is `OK`. A `400 User location is not supported for the API use` here
   while TLS probes pass means the VPS egress is rejected, not that nginx is wrong.

5. Keep the server minimal. Do not run caching proxies, expose DNS recursion, or forward
   arbitrary hostnames. Firewall all ports except SSH and 443. Keep the config in version
   control or in your server backup; a `relay =` entry remains valid as long as the IP and
   the allowlist do.

## When the relay is rejected by region

`400 User location is not supported for the API use` is decided by the API from the
egress address. It is not fixed by changing DNS, browsers, cookies or the local patch. Test
the VPS itself before blaming the client:

```sh
ssh root@RELAY_IP 'curl -4 -sS -o /dev/null -w "v4 %{http_code} %{remote_ip}\n" https://daily-cloudcode-pa.googleapis.com/; curl -6 -sS -o /dev/null -w "v6 %{http_code} %{remote_ip}\n" https://daily-cloudcode-pa.googleapis.com/'
```

Both IPv4 and IPv6 of the same VPS can be rejected even when the address is located in a
supported country. Replacing the IP inside the same ASN or `/24` is not guaranteed to help;
ask a provider for another subnet/ASN or move to a provider whose egress works. A fresh
WARP or tunnel exit can change the address without replacing the VPS, but Cloudflare WARP
egress addresses are shared and can be flagged again; a clean VPS egress is the most
stable long-term solution.

### Where a clean egress comes from

The relay address itself is not the egress address: Google sees where the relay's outbound
connection leaves the network. A working source is one stable address in a supported
country, tested with a real generation request, not only TLS.

- **A second VPS in a supported country.** This is the most predictable option: a small
  instance with a dedicated IPv4 from a provider such as Hetzner, Vultr, DigitalOcean,
  Linode or Oracle Cloud. Prefer a provider/ASN whose ranges are not already flagged by
  Google; test the address with `agy` before moving traffic.
- **A static residential or ISP proxy in a supported country.** It costs more, but its IP
  ranges are less likely to be treated as shared datacenter or VPN pools. Use a static
  outbound endpoint, not a rotating per-request proxy, and route only nginx worker HTTPS
  through it.
- **A WireGuard exit node on a trusted network in a supported country.** A home router, a
  small machine behind a supported-country ISP, or a service such as Tailscale/ZeroTier
  acting as exit node gives you a stable egress without exposing a VPS IP.
- **Not shared WARP or free VPN pools.** Cloudflare WARP and similar shared exits rotate
  through a small flagged pool; adding more endpoints to a flagged pool changes the
  address without changing the ASN/range reputation.

Keep `relay = RELAY_IP` unchanged when only the egress changes: nginx on the relay forwards
through the new tunnel or proxy, while clients keep connecting to the same relay address.
Check the new path with a real prompt, not only a TLS probe:

```sh
chai run --relay RELAY_IP -- -p "Reply with exactly: OK" --print-timeout 45s
```

`OK` means the egress is accepted; `400 User location is not supported for the API use`
means the new address or range is still refused.

### Route only nginx through a clean tunnel

If you need to keep the VPS and use a clean tunnel egress, route only nginx worker
connections to TCP 443 through a WireGuard interface. All other VPS traffic, including
SSH, DNS and package updates, must stay on the normal route. The steps below show a
generic WireGuard profile; a `wgcf` WARP profile is only a quick example, and a clean
second VPS or static proxy is preferable when WARP exits are refused.

1. Install `wireguard-tools` and create a WireGuard profile for the tunnel (a clean VPS
   or proxy profile is preferred; `wgcf` is shown as an example). Keep the profile
   root-only:
   ```sh
   sudo install -d -m 700 /etc/wireguard/warp
   ```
   Generate a WARP profile with `wgcf register --accept-tos` and `wgcf generate`, then
   create a WireGuard config such as `/etc/wireguard/chai-warp.conf` with `Table = off`,
   an address such as `172.16.0.2/32`, `AllowedIPs = 0.0.0.0/0`, and the peer's
   `Endpoint`. The helper script names the interface `chai-warp` and the files
   `/etc/chai-relay/warp/*`; the snippets below use those names. The default
   nearest WARP exit can itself be rejected; this installation used US endpoints and must
   be tested with `agy` rather than assumed to work. Remove `DNS =` from the profile so
   wg-quick does not overwrite the VPS resolver.
2. Mark only nginx's outbound HTTPS connections and route them through the tunnel. Check
   the nginx worker UID first (`id -u www-data`, normally `33`):
   ```sh
   nft add table inet chai_relay_warp
   nft 'add chain inet chai_relay_warp output { type route hook output priority mangle; policy accept; }'
   nft 'add rule inet chai_relay_warp output meta skuid 33 tcp dport 443 meta mark set 0x101'
   nft 'add chain inet chai_relay_warp postrouting { type nat hook postrouting priority srcnat; policy accept; }'
   nft 'add rule inet chai_relay_warp postrouting oifname "chai-warp" snat ip to 172.16.0.2'
   ip route replace default dev chai-warp table 10100
   ip rule add fwmark 0x101 table 10100 priority 10100
   ```
   The `type route` output hook is what makes the packet mark affect the route lookup.
   Keep these rules in an idempotent script and restore them when the tunnel starts; test
   that a probe through nginx reports the tunnel address while a direct request from the
   VPS reports the VPS address.

3. Restart nginx after changing the tunnel so old keepalive upstream sockets are dropped.
   Add `systemctl try-restart --no-block nginx` to the tunnel start script, or use a
   systemd drop-in on `nginx.service` so it starts after the tunnel unit.

### Automatic rotation with relay_rotate

The local chai service can rotate the VPS egress when a fresh log line reports a region
refusal or when two connections through the active configured relay fail. Configure
`relay_rotate =` in the service config (`/usr/local/etc/chai/config.conf` on macOS,
`/etc/chai/config.conf` on Linux):

```ini
relay_rotate = /usr/bin/ssh -i /usr/local/etc/chai/rotate_key -o IdentitiesOnly=yes -o BatchMode=yes -o ConnectTimeout=5 -o StrictHostKeyChecking=yes -o UserKnownHostsFile=/Users/you/.ssh/known_hosts root@RELAY_IP rotate
```

The service runs the command with a 25 second timeout and a 20 second cooldown. On
success the configured relay stays first and its set-aside mark is cleared; on failure
the normal Smart DNS fallback takes over. The command runs as the service account, so
use absolute paths and a key readable only by that account.

A provider upstream used for Google hosts can start answering a captcha redirect instead
of the site. The client only runs `relay_rotate` after a region refusal or failed
connections, not after a captcha redirect, so run a small server-side health timer as
well: probe the active provider for `gemini.google.com` (a `200`, not a captcha redirect),
`daily-cloudcode-pa.googleapis.com` and `aicode.googleapis.com` (both answer `404` at `/`)
every minute, and rotate the upstream when a probe fails. The root probes prove the host
path, not the model's region: an authenticated AICode/Mendel refusal can still happen while
`daily` works, so keep a client-side `aicode_fallback` trigger as well. Keep OAuth hosts
direct when the provider does not serve them. Have the
rotation helper log each decision with `logger -t chai-relay-upstream` (or to a file), and
after a rotation confirm from the VPS with `ss -tnp` that new Google connections really
leave through the selected upstream instead of an old hardcoded default in nginx.

On the VPS, create a dedicated key whose public half is restricted by a forced command in
`/root/.ssh/authorized_keys`:

```text
command="/usr/local/sbin/chai-relay-warp-sshd.sh",no-port-forwarding,no-agent-forwarding,no-pty,no-X11-forwarding ssh-ed25519 AAAA... chai-relay-rotate
```

The forced command should accept only `status` for a read-only egress check and `rotate`
to call the rotation script. A rotation script should use `flock`, record the current
egress IP, add it to a bounded bad-IP list, switch to a different tunnel endpoint or
interface until the egress IP changes, restart nginx, and print the old and new addresses.
Reset failed systemd state before each restart (`systemctl reset-failed`), poll the tunnel
for the new egress IP instead of reading it once, keep the whole rotation inside the 25-second
command budget, and keep `StartLimitIntervalSec=0` on `wg-quick` and `nginx` drop-ins:
repeated restarts during one rotation can otherwise leave both units in `start-limit-hit`.
A concurrent run must exit nonzero: a zero exit makes the local service treat an unfinished
rotation as a success. On failure restore the previous endpoint and the units. The bundled
`scripts/relay-server/warp.sh` installs this setup. The local `relay_rotate` command then
keeps the same `relay = RELAY_IP` first, while the VPS changes only its upstream exit.

Do not put an SSH private key in the world-readable config. Keep the key mode `600`,
restrict the forced command to the rotation helper, and test the read-only `status` path
before relying on automatic rotation. If your provider offers a clean dedicated egress or
another subnet, prefer that over a shared tunnel that can be flagged again.

Cloudflare WARP is a shared exit pool and its addresses can be refused across several
countries; a rotation that keeps finding every WARP address rejected means the pool itself
is flagged, not that the script is broken. In that case move the relay to a clean dedicated
egress (another VPS or a proxy in a supported country) instead of adding more WARP
endpoints.

## Troubleshooting

| Symptom | Check | What it means |
| --- | --- | --- |
| `chai relay check` returns `000`, timeout or reset | `nginx -t`, `ss -tlnp`, firewall, resolver, SNI allowlist | TLS did not complete; nginx, port 443, DNS or the target name is the problem |
| TLS probe returns `404` from the VPS, but `agy` gives `400 User location is not supported` | test a real Gemini prompt, not only `agy models`; test IPv4 and IPv6 of the VPS | TLS works; the API rejects the egress address by region/ASN |
| Browser fails while CLI works | check `chai web --dry-run` and the routed domain group | Browser DNS rules or the relay's name allowlist is missing a hostname |
| `403` on `claude.ai` in a probe | browser challenge for the relay exit; retry in a page | This is not always a dead relay; follow [relays](relays.md) |
| `404` on an API root | expected for some APIs; inspect the hostname and path | Not a location refusal |
| `502` from `127.0.0.1:8899` | local proxy log and relay check | The proxy could not open a relay connection |
| Rotation command fails | SSH key permissions, `authorized_keys` forced command, `status` command, server rotation log, `systemctl is-active wg-quick@chai-warp nginx`, `wg show` | The service falls back to Smart DNS after the failed rotation; `start-limit-hit` means systemd blocked a rapid restart |
| Rotation succeeds but traffic still uses the old upstream | `ss -tnp` on the VPS, the nginx map that `proxy_pass` reads | The map that `proxy_pass` reads must use the rotated address; a hardcoded default makes rotation a no-op, and OAuth hosts bypassed in a later map must be routed direct before the Google regex captures them |
| `agy` asks to sign in after an outage | `chai check`, proxy log, relay `status` | An expired OAuth token cannot refresh through a broken relay and the client shows the login screen; restore the egress and reopen `agy` |

For the client configuration, probe output and set-aside state, see
[relays](relays.md), [troubleshooting](troubleshooting.md) and [verify](verify.md).
