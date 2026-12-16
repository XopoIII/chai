---
title: "SNI passthrough versus MITM: what a relay can and cannot see"
description: "Two proxies can look identical in a menu and differ completely in what they do to TLS. The difference decides your certificates, your privacy and what breaks."
date: 2026-12-10
order: 17
---

Two tools both call themselves a proxy. One forwards encrypted bytes; the other decrypts them,
reads the request and encrypts it again. The difference is not cosmetic: it decides who can
read your traffic and whether your certificates still belong to the site.

## SNI passthrough

chai opens a TCP connection to a relay address and sends the TLS handshake for the real
hostname. The relay forwards the bytes without decrypting them. The certificate still belongs
to the target site, and the relay cannot read or change the traffic.

What the relay does see: the destination hostname (it is in the handshake), the address and
port, the size and timing of the stream. What it does not see: URLs, headers, cookies, request
bodies.

That is also why `relay =` expects a bare public IPv4 address, not a `vless://` or `ss://`
link. Those speak a different protocol; an API relay station with an API key is not a
transparent relay either.

## MITM

A MITM proxy terminates TLS: the client connects to the proxy, the proxy presents its own
certificate, decrypts the request and opens a second connection to the site. For the browser
to accept it, the proxy's CA must be installed and trusted on the client.

This is how corporate TLS inspection works, and it is a legitimate tool in that setting. It is
also why it breaks elsewhere:

- certificate pinning and certificate transparency checks can fail;
- the client sees a certificate that does not belong to the site;
- every credential and every body passes through the proxy in clear;
- a proxy that can rewrite headers can also inject or remove content.

## Why chai refuses it

The project's rule is that TLS stays end to end and certificates are never replaced. A relay
that can read everything is a much larger trust decision than a relay that forwards bytes, and
it is not needed to choose a working exit country. The same rule is why chai does not patch
`loadCodeAssist` responses on the wire and does not touch accounts or payments.

## What this does not solve

Passthrough is not a magic pass:

- a relay in the wrong country still gets `400 User location is not supported`;
- a Cloudflare challenge can still appear for `claude.ai`, because the challenge is about the
  address, not the encryption;
- an account whose country is not supported still fails the client-side check until it is
  patched, and a server-side block stays a server-side block.

What it does guarantee is that nothing between you and the site can read the request, and that
the certificate in the browser is the site's own.

## How to tell them apart

Open the site's certificate in the browser: the issuer should be the site's CA (for example,
Google's), not a local or corporate one. A tool that asks you to install a root certificate is
doing MITM, whatever the menu calls it.

The relay model, the list format and the manual probes are in
[the relay documentation](../relays.md); the server setup is in
[Running your own relay server](../relay-server.md).
