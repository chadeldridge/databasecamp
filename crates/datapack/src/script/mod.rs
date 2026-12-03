//! Saved scripts: `.sql` files with an optional declared-variable header.

pub mod file;

pub use file::{Script, ScriptError, ScriptFile, load_script, parse_script};
