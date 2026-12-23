# 远程 SSH 与 Web 服务

GitHunk 通过传输无关的二进制 RPC 协议（`githunk-server`）将 Git 执行与界面渲染彻底解耦。

## 零端口 Remote-SSH 模式

参考 VS Code 的远程 SSH 安全模型设计：

- 直接读取 `~/.ssh/config` 主机列表，强制 `StrictHostKeyChecking=yes` 与 `BatchMode=yes`。
- 客户端通过 SSH stdin/stdout 启动远端 `githunk-server proxy`，桥接本机受限 Unix Domain Socket（`0700` 目录、`0600` socket、`peer_cred().uid()` 校验）。
- **远端全程不开放 TCP 监听端口**，Git 凭据完全委托给目标主机自身的 Git 环境。

## 安全加固的 Web 服务（`githunk-server web`）

通过压缩二进制 WebSocket 帧在浏览器中直接运行共享工作台：

```bash
cargo web -- --root /path/to/repo --listen 127.0.0.1:4173
```

默认安全策略包括：
- 仅绑定回环地址并自动生成 256-bit 随机连接令牌。
- `/api/auth` 使用 `HttpOnly; SameSite=Strict` Cookie 并启用登录频率限制。
- 严格的 CSWSH `Origin` 校验、路径边界检查与受限模式 `GitCli`。
