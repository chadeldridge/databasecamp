//! Git hook entry points and developer setup.

use crate::gate::{self, Ctx, GateError, Stage};
use crate::run;
use crate::tools::{SYSTEM_TOOLS, TOOLS};
use std::process::Command;

/// Runs every gate registered for `stage`, stopping at the first failure.
pub fn run_hook(stage: Stage, args: Vec<String>) -> Result<(), GateError> {
    let ctx = Ctx { stage, args };
    for g in gate::for_stage(stage) {
        eprintln!("==> {}", g.name);
        (g.run)(&ctx)?;
    }
    Ok(())
}

/// True when `output` contains `version` as a whole whitespace-delimited token.
fn version_in(output: &str, version: &str) -> bool {
    output.split_whitespace().any(|t| t == version)
}

/// True when `<bin> --version` output mentions the pinned version. Cargo
/// subcommands are invoked through cargo, as some reject direct invocation.
fn installed_at(bin: &str, version: &str) -> bool {
    let mut cmd = match bin.strip_prefix("cargo-") {
        Some(sub) => {
            let mut c = Command::new("cargo");
            c.arg(sub);
            c
        }
        None => Command::new(bin),
    };
    cmd.arg("--version")
        .output()
        .is_ok_and(|o| version_in(&String::from_utf8_lossy(&o.stdout), version))
}

fn have_binstall() -> bool {
    run::require("cargo-binstall").is_ok()
}

/// Installs the pinned tools, checks system tools and points git at `.githooks`.
pub fn setup() -> Result<(), GateError> {
    let binstall = have_binstall();
    let mut failed: Vec<String> = Vec::new();
    for t in TOOLS {
        if installed_at(t.bin, t.version) {
            eprintln!("{} {} already installed", t.bin, t.version);
            continue;
        }
        let spec = format!("{}@{}", t.krate, t.version);
        let installed =
            binstall && run::cargo(&["binstall", "--no-confirm", "--locked", &spec]).is_ok();
        if !installed {
            // Build with stable: some tools need a newer rustc than the pinned project toolchain.
            if let Err(e) = run::cargo(&["+stable", "install", "--locked", &spec]) {
                eprintln!(
                    "error: could not install {spec}: {e}{}",
                    install_note(t.krate)
                );
                failed.push(spec);
            }
        }
    }
    for (bin, hint) in SYSTEM_TOOLS {
        if run::require(bin).is_err() {
            eprintln!("warning: `{bin}` not found on PATH; install with: {hint}");
        }
    }
    run::tool("git", &["config", "core.hooksPath", ".githooks"])?;
    if failed.is_empty() {
        Ok(())
    } else {
        Err(GateError::SetupIncomplete { failed })
    }
}

/// Extra guidance printed when a tool's source build fails.
fn install_note(krate: &str) -> &'static str {
    match krate {
        "release-plz" => {
            " (release-plz 0.4.3 needs rustc 1.97 or newer; run `rustup update stable`)"
        }
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_token_matches_exactly() {
        assert!(version_in("cargo-hack 0.6.46\n", "0.6.46"));
        assert!(!version_in("cargo-hack 10.6.46", "0.6.46"));
        assert!(!version_in("x 0.6.460", "0.6.46"));
    }
}
