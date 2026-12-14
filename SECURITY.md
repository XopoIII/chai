# Security policy

## Reporting a vulnerability

Open a private security advisory on GitHub:

<https://github.com/XopoIII/chai/security/advisories/new>

Please do not open a public issue for a vulnerability.

Include:

- affected version (`chai --version`);
- operating system;
- steps to reproduce;
- impact: what an attacker gains.

## Scope

`chai` is a local process supervisor and a loopback HTTP CONNECT proxy. It does not store
credentials, does not read conversation content and does not send telemetry.

Relevant areas:

- the CONNECT parser, the tunnel and the peer authentication in `src/proxy.rs` and
  `src/tunnel.rs`;
- the proxy token in `src/auth.rs` and the WSL block that carries it in `src/wsl/`;
- relay validation in `src/egress.rs`;
- journal writing and restoration in `src/journal.rs`;
- environment handling for the child process in `src/commands/run.rs`.

Out of scope: the behaviour of Google Antigravity, `agy`, third-party relays, and anything
that requires a modified system DNS configuration.

## Supported versions

Only the latest release receives fixes.
