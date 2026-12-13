//! Gate types and the static registry. Every quality gate is defined here once;
//! hooks and CI both dispatch through it.

use std::fmt;
use std::process::ExitStatus;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    PreCommit,
    CommitMsg,
    PrePush,
    Ci,
}

impl Stage {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pre-commit" => Some(Self::PreCommit),
            "commit-msg" => Some(Self::CommitMsg),
            "pre-push" => Some(Self::PrePush),
            "ci" => Some(Self::Ci),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Os {
    Ubuntu,
    Macos,
}

impl Os {
    pub fn as_runner(self) -> &'static str {
        match self {
            Self::Ubuntu => "ubuntu-latest",
            Self::Macos => "macos-latest",
        }
    }
}

pub struct Ctx {
    pub stage: Stage,
    /// Extra arguments, e.g. the commit-msg file path.
    pub args: Vec<String>,
}

#[derive(Debug)]
pub enum GateError {
    MissingTool {
        bin: String,
    },
    CommandFailed {
        command: String,
        status: ExitStatus,
    },
    Io {
        command: String,
        source: std::io::Error,
    },
    SetupIncomplete {
        failed: Vec<String>,
    },
    /// Wrong arguments for a gate.
    Usage(String),
    /// A gate's own check failed; the message tells the author what to do.
    Violation(String),
}

impl fmt::Display for GateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingTool { bin } => {
                write!(
                    f,
                    "required tool `{bin}` not found on PATH (run `cargo xtask setup`)"
                )
            }
            Self::CommandFailed { command, status } => {
                write!(f, "`{command}` failed with {status}")
            }
            Self::Io { command, source } => write!(f, "could not run `{command}`: {source}"),
            Self::Usage(msg) | Self::Violation(msg) => f.write_str(msg),
            Self::SetupIncomplete { failed } => write!(
                f,
                "hooks configured, but these tools failed to install: {}",
                failed.join(", ")
            ),
        }
    }
}

impl std::error::Error for GateError {}

pub struct Gate {
    pub name: &'static str,
    pub description: &'static str,
    pub stages: &'static [Stage],
    pub ci_os: &'static [Os],
    /// CI `continue-on-error`.
    pub allow_failure: bool,
    /// Included when running `cargo xtask check` locally.
    pub local_check: bool,
    pub run: fn(&Ctx) -> Result<(), GateError>,
}

pub static GATES: &[Gate] = &[
    Gate {
        name: "fmt",
        description: "rustfmt check",
        stages: &[Stage::PreCommit, Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: false,
        local_check: true,
        run: |_| crate::run::cargo(&["fmt", "--all", "--check"]),
    },
    Gate {
        name: "clippy",
        description: "clippy with warnings denied",
        stages: &[Stage::PreCommit, Stage::Ci],
        ci_os: &[Os::Ubuntu, Os::Macos],
        allow_failure: false,
        local_check: true,
        run: |_| {
            crate::run::cargo(&[
                "clippy",
                "--workspace",
                "--all-targets",
                "--locked",
                "--",
                "-D",
                "warnings",
            ])
        },
    },
    Gate {
        name: "test",
        description: "nextest and doctests",
        stages: &[Stage::PrePush, Stage::Ci],
        ci_os: &[Os::Ubuntu, Os::Macos],
        allow_failure: false,
        local_check: true,
        run: |_| {
            crate::run::require("cargo-nextest")?;
            crate::run::cargo(&[
                "nextest",
                "run",
                "--workspace",
                "--locked",
                "--no-tests=pass",
            ])?;
            crate::run::cargo(&["test", "--doc", "--workspace", "--locked"])
        },
    },
    Gate {
        name: "docs",
        description: "rustdoc with warnings denied",
        stages: &[Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: false,
        local_check: true,
        run: |_| {
            crate::run::tool_with_env(
                "cargo",
                &["doc", "--workspace", "--no-deps", "--locked"],
                &[("RUSTDOCFLAGS", "-D warnings")],
            )
        },
    },
    Gate {
        name: "deny",
        description: "cargo-deny advisories, licences and bans",
        stages: &[Stage::PrePush, Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: false,
        local_check: true,
        run: |_| {
            crate::run::require("cargo-deny")?;
            crate::run::cargo(&["deny", "check"])
        },
    },
    Gate {
        name: "typos",
        description: "spell check",
        stages: &[Stage::PreCommit, Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: false,
        local_check: true,
        run: |_| crate::run::tool("typos", &[]),
    },
    Gate {
        name: "msrv",
        description: "build against the minimum supported Rust version",
        stages: &[Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: false,
        local_check: true,
        run: |_| {
            crate::run::require("cargo-hack")?;
            crate::run::cargo(&[
                "hack",
                "check",
                "--rust-version",
                "--workspace",
                "--all-targets",
                "--ignore-private",
                "--locked",
            ])
        },
    },
    Gate {
        name: "semver",
        description: "semver compatibility against each crate's latest release tag (advisory)",
        stages: &[Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: true,
        local_check: true,
        run: crate::semver::run,
    },
    Gate {
        name: "secrets",
        description: "gitleaks secret scan",
        stages: &[Stage::PreCommit, Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: false,
        local_check: true,
        run: |ctx| {
            if ctx.stage == Stage::PreCommit {
                crate::run::tool(
                    "gitleaks",
                    &["git", "--pre-commit", "--staged", "--redact", "--no-banner"],
                )
            } else {
                crate::run::tool("gitleaks", &["git", "--redact", "--no-banner"])
            }
        },
    },
    Gate {
        name: "actionlint",
        description: "GitHub workflow lint",
        stages: &[Stage::PreCommit, Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: false,
        local_check: true,
        run: |_| {
            if std::path::Path::new(".github/workflows").is_dir() {
                crate::run::tool("actionlint", &[])
            } else {
                Ok(())
            }
        },
    },
    Gate {
        name: "shellcheck",
        description: "shellcheck on git hooks",
        stages: &[Stage::PreCommit, Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: false,
        local_check: true,
        run: |_| {
            let mut files: Vec<String> = std::fs::read_dir(".githooks")
                .map_err(|e| GateError::Io {
                    command: "read .githooks".to_string(),
                    source: e,
                })?
                .filter_map(Result::ok)
                .map(|e| e.path().to_string_lossy().into_owned())
                .collect();
            files.sort();
            let refs: Vec<&str> = files.iter().map(String::as_str).collect();
            crate::run::tool("shellcheck", &refs)
        },
    },
    Gate {
        name: "release-check",
        description: "package publishable crates and verify against local workspace",
        stages: &[Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: false,
        local_check: true,
        run: |_| {
            // Crates are not published yet (`publish = false` in release-plz.toml),
            // so package metadata/tarballs are checked without registry verification
            // and compilation is verified against the local workspace.
            crate::run::cargo(&[
                "package",
                "--workspace",
                "--no-verify",
                "--locked",
                "--exclude",
                "xtask",
                "--exclude",
                "dbc-gui",
            ])?;
            crate::run::cargo(&["check", "--workspace", "--locked"])
        },
    },
    Gate {
        name: "conventional",
        description: "Conventional Commits and branch names",
        stages: &[Stage::CommitMsg, Stage::PrePush, Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: false,
        local_check: true,
        run: crate::conventional::run,
    },
    Gate {
        name: "trunk",
        description: "trunk-based branch age and size limits",
        stages: &[Stage::PrePush, Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: false,
        local_check: true,
        run: crate::trunk::run,
    },
    Gate {
        name: "integration",
        description: "gear and session tests against real databases (Docker)",
        stages: &[Stage::Ci],
        ci_os: &[Os::Ubuntu],
        allow_failure: false,
        local_check: false,
        run: |_| {
            const FEATURES: &str =
                "dbc-gear-postgres/integration,dbc-gear-mysql/integration,dbc-pack/integration";
            crate::run::require("cargo-nextest")?;
            crate::run::cargo(&[
                "clippy",
                "--locked",
                "--all-targets",
                "-p",
                "dbc-gear-postgres",
                "-p",
                "dbc-gear-mysql",
                "-p",
                "dbc-pack",
                "--features",
                FEATURES,
                "--",
                "-D",
                "warnings",
            ])?;
            crate::run::cargo(&[
                "nextest",
                "run",
                "--locked",
                "-p",
                "dbc-gear-postgres",
                "-p",
                "dbc-gear-mysql",
                "-p",
                "dbc-pack",
                "--features",
                FEATURES,
                "--no-tests=fail",
            ])
        },
    },
];

pub fn find(name: &str) -> Option<&'static Gate> {
    GATES.iter().find(|g| g.name == name)
}

pub fn for_stage(stage: Stage) -> impl Iterator<Item = &'static Gate> {
    GATES.iter().filter(move |g| g.stages.contains(&stage))
}

/// One JSON object per (gate, os) pair.
pub fn render_list_json(gates: &[&Gate]) -> String {
    let items: Vec<String> = gates
        .iter()
        .flat_map(|g| {
            g.ci_os.iter().map(move |os| {
                format!(
                    r#"{{"name":"{}","os":"{}","allow_failure":{}}}"#,
                    g.name,
                    os.as_runner(),
                    g.allow_failure
                )
            })
        })
        .collect();
    format!("[{}]", items.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hook_gate_runs_in_ci() {
        for g in GATES {
            if g.stages.iter().any(|s| *s != Stage::Ci) {
                assert!(
                    g.stages.contains(&Stage::Ci),
                    "{} runs in a hook but not in CI",
                    g.name
                );
            }
        }
    }

    #[test]
    fn gate_names_are_unique_kebab_case() {
        let mut seen = std::collections::HashSet::new();
        for g in GATES {
            assert!(seen.insert(g.name), "duplicate gate {}", g.name);
            let mut chars = g.name.chars();
            assert!(
                chars.next().is_some_and(|c| c.is_ascii_lowercase()),
                "{}",
                g.name
            );
            assert!(
                chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "{}",
                g.name
            );
        }
    }

    #[test]
    fn every_ci_gate_has_an_os() {
        for g in for_stage(Stage::Ci) {
            assert!(!g.ci_os.is_empty(), "{} has no ci_os", g.name);
        }
    }

    #[test]
    fn list_json_expands_os_matrix() {
        let json = render_list_json(&[find("clippy").unwrap()]);
        assert_eq!(
            json,
            r#"[{"name":"clippy","os":"ubuntu-latest","allow_failure":false},{"name":"clippy","os":"macos-latest","allow_failure":false}]"#
        );
    }

    #[test]
    fn secrets_gate_differs_by_stage_but_exists_in_both() {
        let g = find("secrets").unwrap();
        assert!(g.stages.contains(&Stage::PreCommit) && g.stages.contains(&Stage::Ci));
    }

    #[test]
    fn pre_commit_contains_only_fast_gates() {
        let names: Vec<_> = for_stage(Stage::PreCommit).map(|g| g.name).collect();
        assert_eq!(
            names,
            [
                "fmt",
                "clippy",
                "typos",
                "secrets",
                "actionlint",
                "shellcheck"
            ]
        );
    }

    #[test]
    fn setup_incomplete_lists_failed_tools() {
        let e = GateError::SetupIncomplete {
            failed: vec!["a@1".to_string(), "b@2".to_string()],
        };
        assert!(e.to_string().ends_with("a@1, b@2"));
    }

    #[test]
    fn integration_gate_is_ci_ubuntu_only_and_not_local_check() {
        let g = find("integration").unwrap();
        assert_eq!(g.stages, &[Stage::Ci]);
        assert_eq!(g.ci_os, &[Os::Ubuntu]);
        assert!(!g.local_check);
        assert!(!g.allow_failure);
    }
}
