# 远程协议与安全模型

`githunk-server` 通过统一的二进制帧 RPC 协议将 Git 执行与 UI 渲染解耦，同时服务于原生 SSH/UDS 与浏览器 WebSocket 传输。

## 运行模式

| 模式 | 命令 | 传输方式 | 暴露端口 |
| --- | --- | --- | --- |
| Daemon | `githunk-server daemon` | 本地 Unix Domain Socket（目录 `0700`、socket `0600`、`peer_cred().uid()` 校验） | 无 |
| SSH Proxy | `githunk-server proxy` | SSH stdin/stdout 桥接至 daemon UDS | 无（复用 SSH 端口） |
| Web 服务 | `githunk-server web` | `axum` HTTP + WebSocket（`/ws`） | 默认仅 `127.0.0.1:4173` |

## 二进制帧协议（`githunk-plugin-remote-proto`）

- 增量零拷贝 `FrameDecoder`，最大帧 `MAX_FRAME_SIZE = 64 MiB`，最大并发 `MAX_IN_FLIGHT = 128`。
- 未认证阶段强制 `MAX_UNAUTH_FRAME_SIZE = 64 KiB`。
- 多路复用连接采用单写者 `mpsc` 批量发送。
- 原生端支持 `zstd` 压缩，WebAssembly 端使用 `deflate`。

## 纵深防御安全控制

### SSH 客户端（`githunk-plugin-remote-client`）

- `SshProxyConfig` 校验目标主机、远端二进制路径、socket 路径与私钥路径，拦截参数注入（如 `-oProxyCommand=...`）与控制字符。
- 强制 `-T`、`BatchMode=yes`、`StrictHostKeyChecking=yes` 并在目标主机前加 `--`。
- 远端命令参数使用 POSIX 单引号安全转义，同时保留前导 `~/` 家目录展开。

### Web 服务端（`apps/server`）

- 默认仅绑定 `127.0.0.1:4173`，并由操作系统 CSPRNG 自动生成 256-bit 连接令牌。
- 非 loopback 地址启动时拒绝 `--without-connection-token`。
- 支持 `--auth-token-file`，避免令牌暴露在进程列表中。
- `POST /api/auth` 采用滑动窗口限流（60 秒内失败 10 次返回 `429`），每连接独立 `SessionAuth` 常量时间比对，签发 `HttpOnly; SameSite=Strict` 会话 Cookie（HTTPS 下附加 `Secure`），`POST /api/logout` 清除会话。
- `/ws` 握手校验 `Origin` 与 `Host` 防止 CSWSH（不匹配返回 `403`）。
- 静态资源与 API 响应携带 `Cross-Origin-Opener-Policy: same-origin`、`Cross-Origin-Embedder-Policy: require-corp` 与 `Cache-Control: no-store`。

### 路径与子进程安全

- 所有远端和 Web 路径均经由 `githunk-plugin-remote-proto::path_safety`（`validate_repo_relative_path`、`validate_root_path`、`canonicalize_within_root`）校验。
- 服务端与不受信任仓库上下文默认使用 `GitCli::restricted()`，禁用不受信任的 hooks、外部 diff/fsmonitor、`protocol.ext` 及仓库级凭证/SSH 命令覆盖。
- 服务端 `CloneRepository` 拒绝非空 `options.custom_flags`。

### 官网边缘 Worker（`website/worker`）

- 将 `/playground/*` 与 `/zh/playground/*` 转发至独立部署的 `githunk-playground` Worker，并注入 `X-GitHunk-Locale` 请求头。
- 对 `/download/<platform-key>` 执行安全的 percent-decode（非法编码返回 `400`）。
- 强制校验 `r2://` 下载路径位于 `releases/` 下且无路径穿越或反斜杠，清洗 `Content-Disposition` 文件名，并仅允许 `https:` 协议的清单与重定向地址。
- 在 API、下载与错误响应中附带 `X-Content-Type-Options: nosniff`。
