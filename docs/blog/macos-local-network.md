---
title: "macOS Local Network: what the permission covers"
description: "The prompt is about devices on your LAN, not about the internet. When a denied permission can break a proxy path, and how to tell it apart from a region block."
date: 2026-12-10
order: 12
---

macOS asks whether an app may access the local network, and the prompt looks like one more
thing to approve. For a relay-based tool the honest answer is: usually it is not the
permission you need, and approving it blindly hides the real cause.

## What the permission covers

Local Network is about traffic to devices on the same network: other computers, routers,
printers, and the discovery protocols that find them. It is not a permission for the internet,
and it is not a firewall rule for incoming connections.

Two addresses matter here:

- `127.0.0.1` is loopback: the machine talking to itself. It is not the local network.
- A public IPv4 address, such as a relay, is the internet, not the local network.

chipai's own path is the first and the second: a loopback proxy on `127.0.0.1:8899` and a public
relay for the exit. Neither needs Local Network.

## When the permission does matter

It matters when a proxy address is a private one:

- another machine on the LAN runs the proxy, for example `192.168.1.20:8899`;
- a relay, a sniproxy or a test server lives on a box in the same network;
- an app tries to discover a service instead of connecting to a known address.

In those cases a denial produces a timeout or `Connection refused` for a private address, which
is a different failure from anything the region block produces.

## Check before you approve

```sh
chipai status               # the proxy is usually 127.0.0.1:8899
ifconfig | grep "inet "   # which private addresses this Mac has
```

If the address in the failing request is `127.0.0.1` or a public IP, Local Network is not the
cause. If it is `10.x`, `172.16-31.x` or `192.168.x`, it may be.

The setting lives in **System Settings > Privacy & Security > Local Network**. After changing
it, quit and reopen the app: a running process keeps the permission it started with.

## What it is not

- **Not the firewall.** The macOS firewall controls incoming connections; a denied incoming
  rule does not stop an outgoing proxy request.
- **Not Full Disk Access.** That one is about files.
- **Not the region block.** The region block answers with an HTTP status or a certificate-level
  refusal, not with a timeout to a private address.

## The practical rule

Start from the address in the error. Loopback and public addresses do not need Local Network;
private addresses might. Approve the prompt when a private address is involved, and look at
the relay, secure DNS or the service when it is not.

The loopback proxy, the scoped resolver rules and the browser caveats are described in
[the browser documentation](../browser-web.md).
