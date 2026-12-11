---
title: "Antigravity and WSL2: the proxy address problem"
description: "Why every HTTPS tool in the distribution fails at once, how mirrored and NAT networking differ, and the one command that rewrites the block."
date: 2026-12-10
order: 11
---

Inside WSL, every HTTPS tool fails at the same moment:

```text
ECONNREFUSED 127.0.0.1:8899
```

or a timeout, while the same URL opens on Windows. Nothing is wrong with the network: the
distribution is looking for the proxy at an address that does not exist in its own namespace.

## Mirrored and NAT put the host in different places

```sh
wslinfo --networking-mode
ip route show default
echo "$HTTPS_PROXY"
```

- In **mirrored** mode the Windows host is `127.0.0.1`, and the default gateway is the LAN
  router.
- In **NAT** mode the host is the default gateway, and `127.0.0.1` is the distribution itself.

A block written for one mode is wrong in the other. Releases before 0.17.2 always wrote the
default gateway, so an old block survives a switch to mirrored networking and points at the
router.

## Ask the proxy, not the documentation

```sh
curl -x "$HTTPS_PROXY" -sS -o /dev/null -w '%{http_code}\n' https://github.com/
```

`000` with `Could not connect` means nothing listens on that address. `chipai wsl install`
rewrites the block for the current networking mode: it probes the proxy and falls back to the
other host, and leaves the shell direct when neither answers. Open a new shell afterwards,
because an already-running shell keeps its environment.

If the block is current but the proxy is down, `chipai service start` brings it back. The block
deliberately leaves the shell direct while nothing answers, so a new terminal is enough once
the service is up.

## The second WSL problem: a stale environment

VS Code Server and its Copilot extension are started once and keep the environment they were
born with. A proxy block rewritten after that does not reach them, and the log shows
`Connection refused` while `chipai status` looks fine. Check the process environment:

```sh
tr '\0' '\n' < /proc/<pid>/environ | grep -i proxy
```

Close VS Code, run `wsl --shutdown`, open it again. `chipai doctor` reports a stale proxy block;
`chipai doctor --fix` rewrites it.

## Which `chipai` runs inside WSL

Inside the distribution, `chipai` is a wrapper around the Windows binary, written by `chipai
install` and `chipai wsl install` into `~/.bashrc`, `~/.zshrc`, `~/.profile` and the fish
config. A native Linux `chipai` in WSL takes precedence over the wrapper, so two different
binaries can answer the same command name. `chipai doctor` shows which one runs.

## What does not help

- Adding the proxy to a single command's environment and nothing else: the next tool misses it.
- Restarting Windows: the block is a file in the distribution, not a Windows service.
- Switching networking mode again: each switch needs the block rewritten once.

The service, the shell block and the WSL details are in
[the service documentation](../service.md).
