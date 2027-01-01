use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use githunk_plugin_terminal_pty::{PtyEngine, PtyEventReceiver, PtyHostAction};
use githunk_remote_proto::{RpcError, RpcErrorCode, WirePtyPollOutput, WirePtySessionInfo};

const MAX_PTY_SESSIONS: usize = 16;
const MAX_PTY_INPUT_BYTES: usize = 64 * 1024;

struct ManagedPtySession {
    engine: PtyEngine,
    rx: Option<PtyEventReceiver>,
}

/// Manages active headless OS PTY sessions on `githunk-server` for Remote-SSH and Web clients.
#[derive(Default)]
pub(super) struct PtySessionManager {
    next_id: AtomicU64,
    sessions: Mutex<HashMap<u64, ManagedPtySession>>,
}

impl PtySessionManager {
    pub(super) fn open(
        &self,
        cwd: PathBuf,
        cols: u16,
        rows: u16,
    ) -> Result<WirePtySessionInfo, RpcError> {
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        if sessions.len() >= MAX_PTY_SESSIONS {
            return Err(RpcError::new(
                RpcErrorCode::InvalidRequest,
                format!("maximum concurrent PTY sessions ({MAX_PTY_SESSIONS}) reached"),
            ));
        }
        let (mut engine, rx) = PtyEngine::spawn(cwd.clone());
        if let Some(error) = engine.spawn_error() {
            return Err(RpcError::new(
                RpcErrorCode::Internal,
                format!("failed to spawn remote PTY: {error}"),
            ));
        }
        let _ = engine.render_snapshot(cols.max(20), rows.max(2), 8.0, 16.0);
        let session_id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let info = WirePtySessionInfo {
            session_id,
            shell: engine.shell_name().to_owned(),
            cwd: cwd.to_string_lossy().into_owned(),
        };
        sessions.insert(session_id, ManagedPtySession { engine, rx });
        Ok(info)
    }

    pub(super) fn write_input(&self, session_id: u64, data: Vec<u8>) -> Result<(), RpcError> {
        if data.len() > MAX_PTY_INPUT_BYTES {
            return Err(RpcError::new(
                RpcErrorCode::InvalidRequest,
                "PTY input chunk exceeds 64 KiB limit",
            ));
        }
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let session = sessions.get_mut(&session_id).ok_or_else(|| {
            RpcError::new(
                RpcErrorCode::NotFound,
                format!("PTY session {session_id} not found"),
            )
        })?;
        session.engine.write_bytes(data);
        Ok(())
    }

    pub(super) fn resize(&self, session_id: u64, cols: u16, rows: u16) -> Result<(), RpcError> {
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let session = sessions.get_mut(&session_id).ok_or_else(|| {
            RpcError::new(
                RpcErrorCode::NotFound,
                format!("PTY session {session_id} not found"),
            )
        })?;
        let _ = session
            .engine
            .render_snapshot(cols.max(20), rows.max(2), 8.0, 16.0);
        Ok(())
    }

    pub(super) fn poll(&self, session_id: u64) -> Result<WirePtyPollOutput, RpcError> {
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let session = sessions.get_mut(&session_id).ok_or_else(|| {
            RpcError::new(
                RpcErrorCode::NotFound,
                format!("PTY session {session_id} not found"),
            )
        })?;
        let mut has_bell = false;
        if let Some(rx) = &mut session.rx {
            while let Ok(event) = rx.try_recv() {
                if let Some(PtyHostAction::Bell) = session.engine.apply_event(event) {
                    has_bell = true;
                }
            }
        }
        Ok(WirePtyPollOutput {
            screen_text: session.engine.screen_text(),
            title: session.engine.title().map(ToOwned::to_owned),
            exited: session.engine.exited(),
            has_bell,
        })
    }

    pub(super) fn close(&self, session_id: u64) -> Result<(), RpcError> {
        let mut sessions = self
            .sessions
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        sessions.remove(&session_id).ok_or_else(|| {
            RpcError::new(
                RpcErrorCode::NotFound,
                format!("PTY session {session_id} not found"),
            )
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn pty_session_manager_opens_writes_polls_resizes_and_closes() {
        let mgr = PtySessionManager::default();
        let cwd = std::env::temp_dir();
        let info = mgr.open(cwd, 80, 24).expect("open pty session");
        assert!(info.session_id >= 1);

        mgr.resize(info.session_id, 100, 30)
            .expect("resize pty session");
        mgr.write_input(info.session_id, b"echo GITHUNK_REMOTE_PTY_OK\n".to_vec())
            .expect("write input");

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut found = false;
        while Instant::now() < deadline {
            let polled = mgr.poll(info.session_id).expect("poll pty session");
            if polled.screen_text.contains("GITHUNK_REMOTE_PTY_OK") {
                found = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(found, "expected echoed marker in remote PTY screen_text");

        mgr.close(info.session_id).expect("close pty session");
        assert!(mgr.poll(info.session_id).is_err());
    }
}
