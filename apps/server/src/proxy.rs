use std::path::Path;

use anyhow::{Context, Result};

/// Bridges stdin/stdout directly to the local daemon Unix domain socket.
/// Opens zero TCP ports so SSH mode stays completely private over stdin/stdout.
#[cfg(unix)]
pub async fn run_proxy(socket_path: &Path) -> Result<()> {
    use tokio::net::UnixStream;

    let mut stream = UnixStream::connect(socket_path).await.with_context(|| {
        format!(
            "failed to connect to daemon socket {}",
            socket_path.display()
        )
    })?;
    let mut stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();

    let (mut sock_read, mut sock_write) = stream.split();
    let to_daemon = tokio::io::copy(&mut stdin, &mut sock_write);
    let from_daemon = tokio::io::copy(&mut sock_read, &mut stdout);

    tokio::select! {
        res = to_daemon => {
            res.context("stdin -> daemon copy failed")?;
        }
        res = from_daemon => {
            res.context("daemon -> stdout copy failed")?;
        }
    }
    Ok(())
}

#[cfg(not(unix))]
pub async fn run_proxy(_socket_path: &Path) -> Result<()> {
    anyhow::bail!("stdio -> UDS proxy mode is only supported on Unix platforms");
}
