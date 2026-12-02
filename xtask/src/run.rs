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

fn is_executable_file(p: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.is_file() && std::fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

/// Fails with `MissingTool` unless `bin` is an executable file on `PATH` or in
/// `$CARGO_HOME/bin` (default `~/.cargo/bin`), where cargo finds subcommands.
pub fn require(bin: &str) -> Result<(), GateError> {
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let cargo_home = std::env::var_os("CARGO_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".cargo")));
    if let Some(home) = cargo_home {
        dirs.push(home.join("bin"));
    }
    if dirs.iter().any(|d| is_executable_file(&d.join(bin))) {
        Ok(())
    } else {
        Err(GateError::MissingTool {
            bin: bin.to_string(),
        })
    }
}

/// Runs `bin` and returns its trimmed stdout. A non-zero exit is an error.
pub fn output(bin: &str, args: &[&str]) -> Result<String, GateError> {
    let command = std::iter::once(bin)
        .chain(args.iter().copied())
        .collect::<Vec<_>>()
        .join(" ");
    let out = Command::new(bin)
        .args(args)
        .stderr(std::process::Stdio::inherit())
        .output()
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
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(GateError::CommandFailed {
            command,
            status: out.status,
        })
    }
}
