//! Newer module versions in go.mod and go.work (#94): parse the files,
//! ask Go which modules have newer versions, and update them.

pub mod check;
pub mod parse;
pub mod service;
#[cfg(test)]
pub mod testing;
pub mod version;

pub use parse::{is_go_mod, is_go_work, parse_mod, parse_work};
pub use service::{LineState, Modules, Summary};
