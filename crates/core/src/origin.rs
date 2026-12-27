use serde::{Deserialize, Serialize};

/// Origin of an opened repository or workspace entry, enabling mixed local
/// and remote/plugin tabs within the same window without path collisions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RepoOrigin {
    #[default]
    Local,
    /// Plugin-provided remote origin (for example, Remote-SSH) whose transport
    /// parameters are encoded and interpreted exclusively by the owning plugin.
    Plugin {
        /// Stable machine-readable kind identifier (e.g. `"remote_ssh"`), used
        /// for `ActivationPolicy::OnOriginKind` matching.
        kind: String,
        /// Stable connection identity key used to deduplicate repositories and
        /// route backend operations (e.g. `"ssh://user@host:2222"`).
        connection_key: String,
        /// Compact label displayed on mixed-origin tabs and badges.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_name: Option<String>,
        /// Plugin-owned serialized transport configuration (opaque to `githunk-core`).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        payload: String,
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
            Self::Plugin { .. } | Self::RemoteWeb { .. } | Self::Virtual { .. }
        )
    }

    pub fn is_plugin_kind(&self, expected: &str) -> bool {
        matches!(self, Self::Plugin { kind, .. } if kind == expected)
    }

    pub fn is_virtual(&self) -> bool {
        matches!(self, Self::Virtual { .. })
    }

    pub fn is_demo(&self) -> bool {
        matches!(self, Self::Demo)
    }

    /// Stable machine-readable origin kind identifier used for plugin
    /// `ActivationPolicy::OnOriginKind` matching and diagnostics.
    pub fn kind_id(&self) -> &str {
        match self {
            Self::Local => "local",
            Self::Plugin { kind, .. } => kind.as_str(),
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
            Self::Plugin { connection_key, .. } => connection_key.clone(),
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
            Self::Plugin {
                kind, display_name, ..
            } => Some(
                display_name
                    .clone()
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or_else(|| kind.clone()),
            ),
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
        let restored: RepoOrigin = serde_json::from_str(&json).expect("deserialize virtual origin");
        assert_eq!(restored, origin);
    }

    #[test]
    fn plugin_origin_metadata_and_serde_roundtrip() {
        let origin = RepoOrigin::Plugin {
            kind: "remote_ssh".to_owned(),
            connection_key: "ssh://dev@box:2222".to_owned(),
            display_name: Some("SSH · dev@box".to_owned()),
            payload: r#"{"destination":"dev@box","port":2222}"#.to_owned(),
        };
        assert!(origin.is_remote());
        assert!(origin.is_plugin_kind("remote_ssh"));
        assert!(!origin.is_local());
        assert_eq!(origin.kind_id(), "remote_ssh");
        assert_eq!(origin.connection_key(), "ssh://dev@box:2222");
        assert_eq!(origin.short_badge_label().as_deref(), Some("SSH · dev@box"));

        let json = serde_json::to_string(&origin).expect("serialize plugin origin");
        let restored: RepoOrigin = serde_json::from_str(&json).expect("deserialize plugin origin");
        assert_eq!(restored, origin);
    }
}
