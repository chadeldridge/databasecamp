//! Process runner used by gates.

use crate::gate::GateError;
use std::io::ErrorKind;
use std::process::Command;

pub fn cargo(args: &[&str]) -> Result<(), GateError> {
    tool("cargo", args)
}

pub fn tool(bin: &str, args: &[&str]) -> Result<(), GateError> {
    tool_with_env(bin, args, &[])
}

pub fn tool_with_env(bin: &str, args: &[&str], env: &[(&str, &str)]) -> Result<(), GateError> {
    let command = std::iter::once(bin)
        .chain(args.iter().copied())
        .collect::<Vec<_>>()
        .join(" ");
    eprintln!("$ {command}");
    let status = Command::new(bin)
        .args(args)
        .envs(env.iter().copied())
        .status()
        .map_err(|e| {
            if e.kind() == ErrorKind::NotFound {
                GateError::MissingTool {
                    bin: bin.to_string(),
                }
            } else {
                GateError::Io {
                    command: command.clone(),
                    source: e,
                }
            }
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(GateError::CommandFailed { command, status })
    }
}

/// Fails with `MissingTool` unless `bin` is an executable file on `PATH`.
/// Needed for cargo subcommands, where cargo itself is always present.
pub fn require(bin: &str) -> Result<(), GateError> {
    let found = std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| {
            let p = dir.join(bin);
            p.is_file()
                && std::fs::metadata(&p).is_ok_and(|m| {
                    use std::os::unix::fs::PermissionsExt;
                    m.permissions().mode() & 0o111 != 0
                })
        })
    });
    if found {
        Ok(())
    } else {
        Err(GateError::MissingTool {
            bin: bin.to_string(),
        })
    }
}
