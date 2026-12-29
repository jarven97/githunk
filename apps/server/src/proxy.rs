use std::path::Path;
#[cfg(unix)]
use std::time::{Duration, Instant};

#[cfg(unix)]
use anyhow::Context;
use anyhow::Result;

#[cfg(unix)]
const AUTOSTART_WAIT_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(unix)]
const AUTOSTART_POLL_INTERVAL: Duration = Duration::from_millis(50);

#[cfg(unix)]
fn spawn_detached_daemon(socket_path: &Path) -> Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let exe = std::env::current_exe()
        .context("failed to resolve current githunk-server executable path")?;
    let mut cmd = Command::new(exe);
    cmd.arg("daemon")
        .arg("--socket")
        .arg(socket_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let _child = cmd.spawn().with_context(|| {
        format!(
            "failed to auto-start githunk-server daemon for {}",
            socket_path.display()
        )
    })?;
    Ok(())
}

#[cfg(unix)]
async fn connect_or_autostart_with<T, C, Fut>(
    socket_path: &Path,
    mut connect: C,
    spawn_daemon: impl FnOnce(&Path) -> Result<()>,
    wait_timeout: Duration,
    poll_interval: Duration,
) -> Result<T>
where
    C: FnMut(&Path) -> Fut,
    Fut: std::future::Future<Output = std::io::Result<T>>,
{
    use std::io::ErrorKind;

    match connect(socket_path).await {
        Ok(stream) => return Ok(stream),
        Err(err)
            if matches!(
                err.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            ) => {}
        Err(err) => {
            return Err(err).with_context(|| {
                format!(
                    "failed to connect to daemon socket {}",
                    socket_path.display()
                )
            });
        }
    }

    spawn_daemon(socket_path)?;

    let deadline = Instant::now() + wait_timeout;
    let last_err = loop {
        match connect(socket_path).await {
            Ok(stream) => return Ok(stream),
            Err(err) => {
                if Instant::now() >= deadline {
                    break err;
                }
                tokio::time::sleep(poll_interval).await;
            }
        }
    };

    anyhow::bail!(
        "failed to connect to auto-started daemon socket {} after {:?}: {}",
        socket_path.display(),
        wait_timeout,
        last_err
    )
}

/// Bridges stdin/stdout directly to the local daemon Unix domain socket.
/// Automatically starts a detached `githunk-server daemon` if none is listening yet.
/// Opens zero TCP ports so SSH mode stays completely private over stdin/stdout.
#[cfg(unix)]
pub async fn run_proxy(socket_path: &Path) -> Result<()> {
    let mut stream = connect_or_autostart_with(
        socket_path,
        |path| {
            let owned = path.to_path_buf();
            async move { tokio::net::UnixStream::connect(&owned).await }
        },
        spawn_detached_daemon,
        AUTOSTART_WAIT_TIMEOUT,
        AUTOSTART_POLL_INTERVAL,
    )
    .await?;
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[tokio::test]
    async fn proxy_auto_starts_daemon_when_socket_is_missing() {
        let ready = Arc::new(AtomicBool::new(false));
        let attempts = Arc::new(AtomicUsize::new(0));
        let spawns = Arc::new(AtomicUsize::new(0));

        let ready_for_connect = Arc::clone(&ready);
        let attempts_for_connect = Arc::clone(&attempts);
        let ready_for_spawn = Arc::clone(&ready);
        let spawns_for_spawn = Arc::clone(&spawns);

        let connected = connect_or_autostart_with(
            Path::new("/tmp/githunk-test.sock"),
            move |_path| {
                let ready = Arc::clone(&ready_for_connect);
                let attempts = Arc::clone(&attempts_for_connect);
                async move {
                    let n = attempts.fetch_add(1, Ordering::SeqCst);
                    if ready.load(Ordering::SeqCst) && n >= 2 {
                        Ok("connected")
                    } else {
                        Err(Error::new(ErrorKind::NotFound, "socket not ready"))
                    }
                }
            },
            move |_path| {
                spawns_for_spawn.fetch_add(1, Ordering::SeqCst);
                ready_for_spawn.store(true, Ordering::SeqCst);
                Ok(())
            },
            Duration::from_secs(1),
            Duration::from_millis(5),
        )
        .await
        .expect("should connect after auto-start");

        assert_eq!(connected, "connected");
        assert_eq!(spawns.load(Ordering::SeqCst), 1);
        assert!(attempts.load(Ordering::SeqCst) >= 3);
    }

    #[tokio::test]
    async fn proxy_auto_starts_daemon_on_stale_socket_connection_refused() {
        let ready = Arc::new(AtomicBool::new(false));
        let spawns = Arc::new(AtomicUsize::new(0));

        let ready_for_connect = Arc::clone(&ready);
        let ready_for_spawn = Arc::clone(&ready);
        let spawns_for_spawn = Arc::clone(&spawns);

        let connected = connect_or_autostart_with(
            Path::new("/tmp/githunk-stale.sock"),
            move |_path| {
                let ready = Arc::clone(&ready_for_connect);
                async move {
                    if ready.load(Ordering::SeqCst) {
                        Ok("connected")
                    } else {
                        Err(Error::new(ErrorKind::ConnectionRefused, "stale socket"))
                    }
                }
            },
            move |_path| {
                spawns_for_spawn.fetch_add(1, Ordering::SeqCst);
                ready_for_spawn.store(true, Ordering::SeqCst);
                Ok(())
            },
            Duration::from_secs(1),
            Duration::from_millis(5),
        )
        .await
        .expect("should auto-start on ConnectionRefused");

        assert_eq!(connected, "connected");
        assert_eq!(spawns.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn proxy_reuses_existing_daemon_without_spawning() {
        let spawns = Arc::new(AtomicUsize::new(0));
        let spawns_for_spawn = Arc::clone(&spawns);

        let connected = connect_or_autostart_with(
            Path::new("/tmp/githunk-existing.sock"),
            |_path| async { Ok("connected") },
            move |_path| {
                spawns_for_spawn.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            Duration::from_secs(1),
            Duration::from_millis(5),
        )
        .await
        .expect("should connect directly to existing daemon");

        assert_eq!(connected, "connected");
        assert_eq!(spawns.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn proxy_does_not_auto_start_on_permission_denied() {
        let spawns = Arc::new(AtomicUsize::new(0));
        let spawns_for_spawn = Arc::clone(&spawns);

        let err = connect_or_autostart_with::<&str, _, _>(
            Path::new("/tmp/githunk-denied.sock"),
            |_path| async { Err(Error::new(ErrorKind::PermissionDenied, "denied")) },
            move |_path| {
                spawns_for_spawn.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            Duration::from_secs(1),
            Duration::from_millis(5),
        )
        .await
        .expect_err("permission denied must not trigger auto-start");

        assert!(err.to_string().contains("/tmp/githunk-denied.sock"));
        assert_eq!(spawns.load(Ordering::SeqCst), 0);
    }
}
