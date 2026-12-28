mod auth;
mod daemon;
mod dispatch;
mod embedded_web;
mod proxy;
mod storage;
mod web;

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::dispatch::{ServerConfig, ServerState};

#[derive(Parser)]
#[command(
    name = "githunk-server",
    version,
    about = "GitHunk remote & web RPC server"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Bridge stdio directly to a local Unix domain socket daemon (zero TCP ports).
    Proxy {
        #[arg(long)]
        socket: PathBuf,
    },
    /// Run the persistent headless RPC daemon on a Unix domain socket.
    Daemon {
        #[arg(long)]
        socket: PathBuf,
        /// Restrict repository access to this root directory (omit to allow any local path).
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        read_only: bool,
        #[arg(long)]
        auth_token: Option<String>,
        /// Read the auth token from a file (keeps secrets out of process arguments).
        #[arg(long)]
        auth_token_file: Option<PathBuf>,
        /// Allow repository-configured git hooks, fsmonitor, and sshCommand.
        #[arg(long)]
        trust_repo_hooks: bool,
        /// Allow remote terminal command execution (requires writable mode).
        #[arg(long)]
        allow_terminal: bool,
        /// Explicitly disable remote terminal command execution (overrides --allow-terminal).
        #[arg(long)]
        disable_terminal: bool,
    },
    /// Serve the Web frontend and binary WebSocket RPC endpoint.
    Web {
        #[arg(long, default_value = "127.0.0.1:4173")]
        listen: SocketAddr,
        /// Restrict repository access to this root directory (optional on loopback; required on non-loopback).
        #[arg(long)]
        root: Option<PathBuf>,
        #[arg(long)]
        read_only: bool,
        #[arg(long)]
        auth_token: Option<String>,
        /// Read the connection token from a file (mirroring VS Code's --connection-token-file).
        #[arg(long)]
        auth_token_file: Option<PathBuf>,
        /// Disable connection token authentication (loopback listen addresses only).
        #[arg(long)]
        without_connection_token: bool,
        /// Allow repository-configured git hooks, fsmonitor, and sshCommand.
        #[arg(long)]
        trust_repo_hooks: bool,
        /// Allow remote terminal command execution (requires writable mode; disabled by default on non-loopback).
        #[arg(long)]
        allow_terminal: bool,
        /// Explicitly disable remote terminal command execution (even on loopback addresses).
        #[arg(long)]
        disable_terminal: bool,
        /// Trust reverse-proxy headers (X-Forwarded-For / X-Forwarded-Proto) for rate limiting and Secure cookies.
        #[arg(long)]
        trust_proxy: bool,
    },
}

fn resolve_effective_allow_terminal(
    read_only: bool,
    allow_terminal: bool,
    disable_terminal: bool,
    listen: Option<SocketAddr>,
    without_connection_token: bool,
) -> bool {
    if read_only || disable_terminal {
        return false;
    }
    allow_terminal
        || (!without_connection_token && listen.is_some_and(|addr| addr.ip().is_loopback()))
}

fn resolve_web_root(listen: SocketAddr, root: Option<PathBuf>) -> Result<Option<PathBuf>> {
    if root.is_none() && !listen.ip().is_loopback() {
        anyhow::bail!(
            "--root is required when listening on non-loopback address {listen}; omit --root only on loopback addresses"
        );
    }
    Ok(root)
}

fn raise_file_descriptor_headroom() {
    match githunk_git_core::ensure_file_descriptor_headroom() {
        Ok(report) => {
            if report.previous_soft != report.current_soft {
                log::info!(
                    "raised RLIMIT_NOFILE soft={:?} -> {:?} (hard={:?})",
                    report.previous_soft,
                    report.current_soft,
                    report.hard
                );
            }
        }
        Err(error) => {
            log::warn!("failed to raise RLIMIT_NOFILE: {error}");
        }
    }
}

fn attach_server_plugins(#[allow(unused_mut)] mut state: ServerState) -> ServerState {
    #[cfg(feature = "plugin-review")]
    {
        state =
            state.with_plugin_rpc(githunk_plugin_review_remote::LocalServerReviewRpcHandler::new());
    }
    state
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Proxy { socket } => proxy::run_proxy(&socket).await,
        Command::Daemon {
            socket,
            root,
            read_only,
            auth_token,
            auth_token_file,
            trust_repo_hooks,
            allow_terminal,
            disable_terminal,
        } => {
            raise_file_descriptor_headroom();
            let resolved_token =
                auth::resolve_daemon_auth_token(auth_token, auth_token_file.as_deref())?;
            let effective_allow_terminal = resolve_effective_allow_terminal(
                read_only,
                allow_terminal,
                disable_terminal,
                None,
                false,
            );
            let state = attach_server_plugins(ServerState::new(ServerConfig {
                allowed_root: root,
                read_only,
                auth_token: resolved_token,
                trust_repo_hooks,
                allow_terminal: effective_allow_terminal,
            }));
            daemon::run_daemon(&socket, state).await
        }
        Command::Web {
            listen,
            root,
            read_only,
            auth_token,
            auth_token_file,
            without_connection_token,
            trust_repo_hooks,
            allow_terminal,
            disable_terminal,
            trust_proxy,
        } => {
            let allowed_root = resolve_web_root(listen, root)?;
            raise_file_descriptor_headroom();
            let resolved = auth::resolve_web_auth_token(
                listen,
                auth_token,
                auth_token_file.as_deref(),
                without_connection_token,
            )?;
            if resolved.generated
                && let Some(token) = resolved.token.as_deref()
            {
                eprintln!("GitHunk Web listening on {listen}");
                eprintln!("Connection token (enter in browser sign-in prompt): {token}");
            }
            let effective_allow_terminal = resolve_effective_allow_terminal(
                read_only,
                allow_terminal,
                disable_terminal,
                Some(listen),
                without_connection_token,
            );
            let state = attach_server_plugins(ServerState::new(ServerConfig {
                allowed_root,
                read_only,
                auth_token: resolved.token,
                trust_repo_hooks,
                allow_terminal: effective_allow_terminal,
            }));
            web::run_web(listen, state, trust_proxy).await
        }
    }
}

#[cfg(test)]
mod tests;
