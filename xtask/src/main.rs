//! Workspace task runner. Defines every quality gate once; hooks and CI call it.

mod conventional;
mod gate;
mod hooks;
mod run;
mod semver;
mod tools;
mod trunk;

use gate::{Ctx, Gate, Stage};
use std::process::ExitCode;

const USAGE: &str = "usage:
  cargo xtask gate <name> [args...]
  cargo xtask gate --list [--json] [--stage <pre-commit|commit-msg|pre-push|ci>]
  cargo xtask check
  cargo xtask setup
  cargo xtask tools --install-action-spec
  cargo xtask hook <pre-commit|commit-msg|pre-push> [args...]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("gate") => gate_cmd(&args[1..]),
        Some("check") if args.len() == 1 => check(),
        Some("setup") if args.len() == 1 => report(hooks::setup(), "setup"),
        Some("tools") if args.len() == 2 && args[1] == "--install-action-spec" => {
            println!("{}", tools::install_action_spec());
            ExitCode::SUCCESS
        }
        Some("hook") => hook_cmd(&args[1..]),
        _ => usage_error("unknown or missing command"),
    }
}

fn usage_error(msg: &str) -> ExitCode {
    eprintln!("error: {msg}\n{USAGE}");
    ExitCode::from(2)
}

fn report(result: Result<(), gate::GateError>, what: &str) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{what} failed: {e}");
            ExitCode::from(1)
        }
    }
}

fn hook_cmd(args: &[String]) -> ExitCode {
    let stage = args
        .first()
        .and_then(|s| Stage::parse(s))
        .filter(|s| *s != Stage::Ci);
    match stage {
        Some(stage) => report(hooks::run_hook(stage, args[1..].to_vec()), "hook"),
        None => usage_error("hook needs pre-commit, commit-msg or pre-push"),
    }
}

fn gate_cmd(args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        None => usage_error("missing gate name"),
        Some("--list") => list(&args[1..]),
        Some(name) => {
            let Some(g) = gate::find(name) else {
                let names: Vec<&str> = gate::GATES.iter().map(|g| g.name).collect();
                eprintln!(
                    "error: unknown gate `{name}`; valid gates: {}",
                    names.join(", ")
                );
                return ExitCode::from(2);
            };
            let ctx = Ctx {
                stage: Stage::Ci,
                args: args[1..].to_vec(),
            };
            match (g.run)(&ctx) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("gate `{}` failed: {e}", g.name);
                    ExitCode::from(1)
                }
            }
        }
    }
}

fn list(args: &[String]) -> ExitCode {
    let mut json = false;
    let mut stage = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => json = true,
            "--stage" => match it.next().and_then(|s| Stage::parse(s)) {
                Some(s) => stage = Some(s),
                None => return usage_error("--stage needs pre-commit, commit-msg, pre-push or ci"),
            },
            other => return usage_error(&format!("unknown option `{other}`")),
        }
    }
    let gates: Vec<&Gate> = match stage {
        Some(s) => gate::for_stage(s).collect(),
        None => gate::GATES.iter().collect(),
    };
    if json {
        println!("{}", gate::render_list_json(&gates));
    } else {
        for g in gates {
            println!("{:<10} {}", g.name, g.description);
        }
    }
    ExitCode::SUCCESS
}

fn check() -> ExitCode {
    let ctx = Ctx {
        stage: Stage::Ci,
        args: Vec::new(),
    };
    let mut results = Vec::new();
    for g in gate::for_stage(Stage::Ci).filter(|g| g.local_check) {
        eprintln!("==> {}", g.name);
        let outcome = (g.run)(&ctx);
        if let Err(e) = &outcome {
            eprintln!("gate `{}` failed: {e}", g.name);
        }
        results.push((g, outcome.is_ok()));
    }
    eprintln!("\nSummary:");
    let mut failed = false;
    for (g, ok) in &results {
        let label = match (ok, g.allow_failure) {
            (true, _) => "PASS",
            (false, true) => "FAIL (allowed)",
            (false, false) => "FAIL",
        };
        eprintln!("  {label:<14} {}", g.name);
        failed |= !ok && !g.allow_failure;
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
