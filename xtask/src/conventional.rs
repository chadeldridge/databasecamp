//! Conventional Commits, branch-name and PR-title checks.

use crate::gate::{Ctx, GateError, Stage};
use crate::run;
use std::fmt;

pub const TYPES: &[&str] = &[
    "feat", "fix", "docs", "style", "refactor", "perf", "test", "build", "ci", "chore", "revert",
];

#[derive(Debug, PartialEq, Eq)]
pub struct ConventionalError(pub String);

impl fmt::Display for ConventionalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConventionalError {}

impl From<ConventionalError> for GateError {
    fn from(e: ConventionalError) -> Self {
        Self::Violation(e.0)
    }
}

/// Branches that are not subject to naming or trunk rules.
pub fn is_exempt(name: &str) -> bool {
    name == "main" || name.starts_with("dependabot/") || name.starts_with("release-plz-")
}

/// `^(TYPES)/([0-9]+-)?[a-z0-9]+(-[a-z0-9]+)*$`, or an exempt branch.
pub fn check_branch(name: &str) -> Result<(), ConventionalError> {
    if is_exempt(name) {
        return Ok(());
    }
    if name.is_empty() {
        return Err(ConventionalError(
            "cannot determine the branch: detached HEAD; check out a branch first".to_string(),
        ));
    }
    let valid = name.split_once('/').is_some_and(|(ty, slug)| {
        // An optional numeric prefix is itself a valid slug segment, so the
        // slug rule alone covers `([0-9]+-)?[a-z0-9]+(-[a-z0-9]+)*`.
        TYPES.contains(&ty)
            && slug.split('-').all(|seg| {
                !seg.is_empty()
                    && seg
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
    });
    if valid {
        Ok(())
    } else {
        Err(ConventionalError(format!(
            "branch `{name}` must look like `<type>/[<issue>-]<kebab-description>` with type one of: {} \
             (for example `feat/142-bigquery-dry-run`); rename it with `git branch -m`",
            TYPES.join(", ")
        )))
    }
}

/// A `BREAKING CHANGE:` footer requires `!` before the title's first `:`.
pub fn check_breaking_agrees(title: &str, body: &str) -> Result<(), ConventionalError> {
    let has_footer = body
        .lines()
        .any(|l| l.starts_with("BREAKING CHANGE:") || l.starts_with("BREAKING-CHANGE:"));
    let has_bang = title.split_once(':').is_some_and(|(h, _)| h.ends_with('!'));
    if has_footer && !has_bang {
        Err(ConventionalError(
            "the body has a BREAKING CHANGE footer, so the title must mark it with `!` \
             before the colon, e.g. `feat(pack)!: ...`"
                .to_string(),
        ))
    } else {
        Ok(())
    }
}

pub fn squash_message(title: &str, body: &str) -> String {
    if body.trim().is_empty() {
        title.to_string()
    } else {
        format!("{title}\n\n{body}")
    }
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

pub fn current_branch() -> Result<String, GateError> {
    run::output("git", &["branch", "--show-current"])
}

pub fn run(ctx: &Ctx) -> Result<(), GateError> {
    match ctx.stage {
        Stage::CommitMsg => {
            let file = ctx.args.first().ok_or_else(|| {
                GateError::Usage("commit-msg needs the commit message file path".to_string())
            })?;
            run::tool("committed", &["--commit-file", file])
        }
        Stage::PrePush | Stage::PreCommit => Ok(check_branch(&current_branch()?)?),
        Stage::Ci => match env("GITHUB_EVENT_NAME").as_str() {
            "pull_request" => run_pull_request(),
            "push" => run::tool("committed", &["HEAD~1..HEAD"]),
            // Local simulation: check the branch and its commits against origin/main.
            _ => {
                check_branch(&current_branch()?)?;
                run::tool("committed", &["origin/main..HEAD", "--no-merge-commit"])
            }
        },
    }
}

/// Commit range holding only the PR's own commits. On `pull_request` Actions
/// checks out a synthetic merge commit, whose second parent is the PR head.
fn pr_range(base: &str, head_is_merge: bool) -> String {
    let tip = if head_is_merge { "HEAD^2" } else { "HEAD" };
    format!("origin/{base}..{tip}")
}

fn run_pull_request() -> Result<(), GateError> {
    check_branch(&env("GITHUB_HEAD_REF"))?;
    // `git rev-parse` fails quietly when HEAD has no second parent.
    let is_merge = run::output("git", &["rev-parse", "-q", "--verify", "HEAD^2"]).is_ok();
    let range = pr_range(&env("GITHUB_BASE_REF"), is_merge);
    run::tool("committed", &[&range, "--no-merge-commit"])?;
    let (title, body) = (env("PR_TITLE"), env("PR_BODY"));
    let file = std::env::temp_dir().join(format!("dbc-squash-{}.txt", std::process::id()));
    std::fs::write(&file, squash_message(&title, &body)).map_err(|e| GateError::Io {
        command: "write squash message".to_string(),
        source: e,
    })?;
    let result = run::tool("committed", &["--commit-file", &file.to_string_lossy()]);
    let _ = std::fs::remove_file(&file);
    result?;
    Ok(check_breaking_agrees(&title, &body)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_head_has_clear_message() {
        let e = check_branch("").unwrap_err();
        assert!(e.to_string().contains("detached HEAD"), "{e}");
    }

    #[test]
    fn accepts_typed_branches() {
        for b in ["feat/142-bigquery-dry-run", "fix/pg-tls", "ci/pin-actions"] {
            assert!(check_branch(b).is_ok(), "{b}");
        }
    }

    #[test]
    fn rejects_bad_branches() {
        for b in [
            "feature/x",
            "feat/",
            "feat/Upper",
            "feat/x--y",
            "feat/-x",
            "wip",
        ] {
            assert!(check_branch(b).is_err(), "{b}");
        }
    }

    #[test]
    fn exempt_branches_pass() {
        for b in [
            "main",
            "dependabot/cargo/tokio-1.55",
            "release-plz-2026-12-01T00-00-00Z",
        ] {
            assert!(check_branch(b).is_ok());
        }
    }

    #[test]
    fn breaking_footer_requires_bang() {
        assert!(check_breaking_agrees("feat(pack): x", "BREAKING CHANGE: removed y").is_err());
        assert!(check_breaking_agrees("feat(pack)!: x", "BREAKING CHANGE: removed y").is_ok());
        assert!(check_breaking_agrees("feat(pack)!: x", "").is_ok());
    }

    #[test]
    fn squash_message_joins_title_and_body() {
        assert_eq!(squash_message("fix: a", "b"), "fix: a\n\nb");
        assert_eq!(squash_message("fix: a", "  "), "fix: a");
    }

    #[test]
    fn pr_range_skips_the_synthetic_merge() {
        assert_eq!(pr_range("main", true), "origin/main..HEAD^2");
        assert_eq!(pr_range("main", false), "origin/main..HEAD");
    }

    #[test]
    fn commit_msg_without_args_is_a_usage_error() {
        let ctx = Ctx {
            stage: Stage::CommitMsg,
            args: Vec::new(),
        };
        assert!(matches!(run(&ctx), Err(GateError::Usage(_))));
    }
}
