//! Newer module versions in go.mod and go.work (#94): parse the files,
//! ask Go which modules have newer versions, and update them.

pub mod parse;
pub mod version;
pub mod check;
pub mod service;

pub use parse::{GoMod, GoWork, Require, Use, is_go_mod, is_go_work, parse_mod, parse_work};
pub use service::{LineState, ModCount, Modules, Summary};
