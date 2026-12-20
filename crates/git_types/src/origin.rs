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
    /// Plugin-provided virtual / clone-less repository (for example, a direct
    /// remote GitHub or GitLab workspace backed by a plugin VFS provider).
    Virtual {
        provider_id: String,
        locator: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_name: Option<String>,
    },
    Demo,
}

impl RepoOrigin {
    pub fn is_local(&self) -> bool {
        matches!(self, Self::Local)
    }

    pub fn is_remote(&self) -> bool {
        matches!(
            self,
            Self::RemoteSsh { .. } | Self::RemoteWeb { .. } | Self::Virtual { .. }
        )
    }

    pub fn is_ssh(&self) -> bool {
        matches!(self, Self::RemoteSsh { .. })
    }

    pub fn is_virtual(&self) -> bool {
        matches!(self, Self::Virtual { .. })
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
            Self::Virtual { .. } => "virtual",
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
            Self::Virtual {
                provider_id,
                locator,
                ..
            } => format!("virtual:{provider_id}:{locator}"),
            Self::Demo => "demo".to_owned(),
        }
    }

    /// Compact label displayed on mixed-origin tabs and status indicators.
    pub fn short_badge_label(&self) -> Option<String> {
        match self {
            Self::Local => None,
            Self::RemoteSsh { destination, .. } => Some(format!("SSH · {destination}")),
            Self::RemoteWeb { .. } => Some("Web".to_owned()),
            Self::Virtual {
                provider_id,
                display_name,
                ..
            } => Some(
                display_name
                    .clone()
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| provider_id.clone()),
            ),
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

#[cfg(test)]
mod tests {
    use super::RepoOrigin;

    #[test]
    fn virtual_origin_metadata_and_serde_roundtrip() {
        let origin = RepoOrigin::Virtual {
            provider_id: "forge-vfs".to_owned(),
            locator: "github/github.com/jarven97/githunk".to_owned(),
            display_name: Some("GitHub".to_owned()),
        };
        assert!(origin.is_remote());
        assert!(origin.is_virtual());
        assert!(!origin.is_local());
        assert_eq!(origin.kind_id(), "virtual");
        assert_eq!(
            origin.connection_key(),
            "virtual:forge-vfs:github/github.com/jarven97/githunk"
        );
        assert_eq!(origin.short_badge_label().as_deref(), Some("GitHub"));

        let json = serde_json::to_string(&origin).expect("serialize virtual origin");
        let restored: RepoOrigin =
            serde_json::from_str(&json).expect("deserialize virtual origin");
        assert_eq!(restored, origin);
    }
}
