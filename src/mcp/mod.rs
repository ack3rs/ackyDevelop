//! The MCP server (#34): lets a client such as Claude Code read the open
//! project and, when you allow it, change things. Off until it's switched on
//! in Settings.

pub mod bridge;
pub mod host;
pub mod protocol;
pub mod route;
pub mod secrets;
pub mod server;
pub mod tools;

/// Where running editors keep their sockets.
pub fn socket_dir() -> Option<std::path::PathBuf> {
    // Keep local IPC alongside user settings, outside any project a client
    // might inspect or commit.
    Some(crate::settings::config_dir()?.join("mcp"))
}
