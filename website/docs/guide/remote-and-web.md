# Remote-SSH & Web Server

GitHunk separates Git execution from UI rendering through a transport-agnostic RPC layer (`githunk-server`).

## Zero-Port Remote-SSH

Inspired by VS Code's SSH remote architecture:

- Connects using your existing `~/.ssh/config` hosts with `StrictHostKeyChecking=yes` and `BatchMode=yes`.
- Bridges stdin/stdout through `githunk-server proxy` to a restricted local Unix Domain Socket (`0700` directory, `0600` socket, `peer_cred().uid()` check).
- **No remote TCP port is ever opened**, and Git credentials remain delegated to the target host's native Git environment.

## Hardened Web Server (`githunk-server web`)

Run GitHunk in any modern browser over compressed binary WebSocket frames:

```bash
cargo web -- --root /path/to/repo --listen 127.0.0.1:4173
```

Security defaults include:
- Loopback-only binding by default with an auto-generated 256-bit connection token.
- `HttpOnly; SameSite=Strict` session cookies and rate limiting on `/api/auth`.
- Strict CSWSH `Origin` validation, path boundary checks, and restricted Git CLI execution.
