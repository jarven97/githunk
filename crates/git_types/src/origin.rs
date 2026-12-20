use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Origin of an opened repository or workspace entry, enabling mixed local
/// and remote SSH/Web tabs within the same window without path collisions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RepoOrigin {
    #[default]
    Local,
    RemoteSsh {
        destination: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remote_binary: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remote_socket: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        identity_file: Option<PathBuf>,
    },
    RemoteWeb {
        endpoint: String,
    },
    Demo,
}

impl RepoOrigin {
    pub fn is_local(&self) -> bool {
        matches!(self, Self::Local)
    }

    pub fn is_remote(&self) -> bool {
        matches!(self, Self::RemoteSsh { .. } | Self::RemoteWeb { .. })
    }

    pub fn is_ssh(&self) -> bool {
        matches!(self, Self::RemoteSsh { .. })
    }

    pub fn is_demo(&self) -> bool {
        matches!(self, Self::Demo)
    }

    /// Stable machine-readable origin kind identifier used for plugin
    /// `ActivationPolicy::OnOriginKind` matching and diagnostics.
    pub const fn kind_id(&self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::RemoteSsh { .. } => "remote_ssh",
            Self::RemoteWeb { .. } => "remote_web",
            Self::Demo => "demo",
        }
    }

    /// Stable connection identity key used to deduplicate repositories and
    /// route backend operations to the matching connection.
    pub fn connection_key(&self) -> String {
        match self {
            Self::Local => "local".to_owned(),
            Self::RemoteSsh {
                destination,
                port,
                remote_socket,
                ..
            } => {
                let mut key = format!("ssh://{destination}");
                if let Some(port) = port {
                    key.push_str(&format!(":{port}"));
                }
                if let Some(socket) = remote_socket
                    && !socket.is_empty()
                {
                    key.push('#');
                    key.push_str(socket);
                }
                key
            }
            Self::RemoteWeb { endpoint } => format!("web://{endpoint}"),
            Self::Demo => "demo".to_owned(),
        }
    }

    /// Compact label displayed on mixed-origin tabs and status indicators.
    pub fn short_badge_label(&self) -> Option<String> {
        match self {
            Self::Local => None,
            Self::RemoteSsh { destination, .. } => Some(format!("SSH · {destination}")),
            Self::RemoteWeb { .. } => Some("Web".to_owned()),
            Self::Demo => Some("Demo".to_owned()),
        }
    }

    pub fn ssh_destination(&self) -> Option<&str> {
        match self {
            Self::RemoteSsh { destination, .. } => Some(destination.as_str()),
            _ => None,
        }
    }
}
