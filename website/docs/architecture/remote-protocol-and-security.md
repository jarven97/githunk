# Remote Protocol & Security Model

`githunk-server` decouples Git execution from UI rendering using a framed binary RPC protocol shared by native SSH/UDS and browser WebSocket transports.

## Transport Modes

| Mode | Command | Transport | Exposed Ports |
| --- | --- | --- | --- |
| Daemon | `githunk-server daemon` | Local Unix Domain Socket (dir `0700`, socket `0600`, `peer_cred().uid()` check) | None |
| SSH Proxy | `githunk-server proxy` | SSH stdin/stdout bridged to daemon UDS | None (reuses SSH port) |
| Web Server | `githunk-server web` | `axum` HTTP + WebSocket (`/ws`) | `127.0.0.1:4173` by default |

## Binary RPC Framing (`githunk-plugin-remote-proto`)

- Incremental zero-copy `FrameDecoder` with `MAX_FRAME_SIZE = 64 MiB` and `MAX_IN_FLIGHT = 128`.
- Unauthenticated frames are strictly capped at `MAX_UNAUTH_FRAME_SIZE = 64 KiB`.
- Single-writer `mpsc` batching on multiplexed connections.
- Native transports support `zstd` compression; WebAssembly transports use `deflate`.

## Defense-in-Depth Security Controls

### SSH Client (`githunk-plugin-remote-client`)

- `SshProxyConfig` validates destination, remote binary, socket path, and identity file to block option injection (e.g. `-oProxyCommand=...`) and control characters.
- Enforces `-T`, `BatchMode=yes`, `StrictHostKeyChecking=yes`, and `--` before destination.
- Quotes remote command arguments with POSIX single-quoting while preserving leading `~/` home expansion.

### Web Server (`apps/server`)

- Binds to `127.0.0.1:4173` by default and generates a 256-bit OS CSPRNG connection token.
- Refuses `--without-connection-token` on non-loopback addresses at startup.
- Supports `--auth-token-file` so secrets never appear in process lists.
- `POST /api/auth` applies sliding-window rate limiting (10 failures per 60 seconds returns `429`), compares tokens in constant time per `SessionAuth`, and issues `HttpOnly; SameSite=Strict` cookies (`Secure` over HTTPS). `POST /api/logout` clears the session.
- `/ws` enforces `Origin` vs. `Host` validation to prevent CSWSH (`403` on mismatch).
- Static assets and API responses send `Cross-Origin-Opener-Policy: same-origin`, `Cross-Origin-Embedder-Policy: require-corp`, and `Cache-Control: no-store`.

### Path & Subprocess Safety

- All remote and web paths pass through `githunk-plugin-remote-proto::path_safety` (`validate_repo_relative_path`, `validate_root_path`, `canonicalize_within_root`).
- Server and untrusted repository contexts run `GitCli::restricted()`, blocking untrusted hooks, external diff/fsmonitor programs, `protocol.ext`, and repo-local credential/SSH command overrides.
- Server `CloneRepository` rejects non-empty `options.custom_flags`.

### Website Edge Worker (`website/worker`)

- Rewrites `/playground/*` and `/zh/playground/*` to the independently deployed `githunk-playground` Worker with `X-GitHunk-Locale`.
- Safely decodes `/download/<platform-key>` segments (returning `400` on malformed percent-encoding).
- Restricts `r2://` installer downloads strictly to `releases/` with no traversal segments or backslashes, sanitizes `Content-Disposition` filenames, and enforces `https:`-only manifest/redirect URLs.
- Adds `X-Content-Type-Options: nosniff` on API, download, and error responses.
