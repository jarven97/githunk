use std::path::Path;

use crate::{RpcError, RpcResponse};

/// Per-request server context passed to registered [`PluginRpcHandler`]s.
#[derive(Clone, Copy, Debug)]
pub struct PluginRpcContext<'a> {
    /// Scoped server data directory (already isolated per `--root` when configured).
    pub scoped_data_dir: &'a Path,
    /// Optional repository root restriction configured via `--root`.
    pub allowed_root: Option<&'a Path>,
    /// Whether the server is running in read-only mode.
    pub read_only: bool,
}

/// Server-side RPC extension implemented by plugins.
///
/// Plugins own their own method names and payload encoding inside
/// [`crate::RpcRequest::PluginRpc`], keeping the wire protocol and server
/// dispatcher completely agnostic of specific plugins.
pub trait PluginRpcHandler: Send + Sync {
    /// Stable plugin identifier matching `RpcRequest::PluginRpc::plugin_id`.
    fn plugin_id(&self) -> &'static str;

    /// Handles a plugin-scoped RPC method call.
    fn handle(
        &self,
        method: &str,
        payload: &[u8],
        ctx: PluginRpcContext<'_>,
    ) -> Result<RpcResponse, RpcError>;
}
