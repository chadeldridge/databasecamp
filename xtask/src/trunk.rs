//! Trunk-based development limits: branch age and change size.

use crate::conventional::{current_branch, is_exempt};
use crate::gate::{Ctx, GateError, Stage};
use crate::run;
use std::time::{Duration, SystemTime};

pub const WARN_AGE: Duration = Duration::from_hours(48);
pub const MAX_AGE: Duration = Duration::from_hours(120);
pub const WARN_LINES: u64 = 400;
pub const MAX_LINES: u64 = 800;
pub const EXCEPTION_LABEL: &str = "trunk-exception";
pub const SIZE_EXCLUDES: &[&str] = &[
    "Cargo.lock",
    "**/CHANGELOG.md",
    "**/tests/fixtures/**",
    "**/snapshots/**",
];

#[derive(PartialEq, Eq, Debug)]
pub enum Verdict {
    Ok,
    Warn(String),
    Fail(String),
}

/// `oldest_author_time` is the oldest author date in `origin/main..HEAD`
/// (author dates survive rebase).
pub fn check_age(oldest_author_time: SystemTime, now: SystemTime) -> Verdict {
    let age = now.duration_since(oldest_author_time).unwrap_or_default();
    let days = age.as_secs() / 86_400;
    if age > MAX_AGE {
        Verdict::Fail(format!(
            "this branch is {days} days old (limit 5); merge or close this branch; \
             ship unfinished work behind a feature flag"
        ))
    } else if age > WARN_AGE {
        Verdict::Warn(format!(
            "this branch is {days} days old (warning at 2, failure at 5); merge it soon"
        ))
    } else {
        Verdict::Ok
    }
}

/// Supports an exact path, `**/NAME` (basename at any depth) and `**/DIR/**`.
fn excluded(path: &str) -> bool {
    SIZE_EXCLUDES.iter().any(|pat| {
        if let Some(dir) = pat.strip_prefix("**/").and_then(|p| p.strip_suffix("/**")) {
            path.starts_with(&format!("{dir}/")) || path.contains(&format!("/{dir}/"))
        } else if let Some(name) = pat.strip_prefix("**/") {
            path.rsplit('/').next() == Some(name)
        } else {
            path == *pat
        }
    })
}

/// Sums added and deleted lines from `git diff --numstat`, skipping excluded
/// paths and binary (`-`) rows.
pub fn changed_lines(numstat: &str) -> u64 {
    numstat
        .lines()
        .filter_map(|l| {
            let mut f = l.splitn(3, '\t');
            let (added, deleted, path) = (f.next()?, f.next()?, f.next()?);
            if excluded(path) {
                return None;
            }
            Some(added.parse::<u64>().ok()? + deleted.parse::<u64>().ok()?)
        })
        .sum()
}

pub fn check_size(lines: u64) -> Verdict {
    if lines > MAX_LINES {
        Verdict::Fail(format!(
            "{lines} changed lines (limit {MAX_LINES}); split this PR into smaller ones"
        ))
    } else if lines > WARN_LINES {
        Verdict::Warn(format!(
            "{lines} changed lines (warning above {WARN_LINES}, failure above {MAX_LINES}); consider splitting this PR"
        ))
    } else {
        Verdict::Ok
    }
}

pub fn apply_exception(v: Verdict, labels: &[&str]) -> Verdict {
    match v {
        Verdict::Fail(m) if labels.contains(&EXCEPTION_LABEL) => {
            Verdict::Warn(format!("{m} (overridden by the {EXCEPTION_LABEL} label)"))
        }
        other => other,
    }
}

pub fn check_behind(commits_behind: u64) -> Verdict {
    if commits_behind > 0 {
        Verdict::Warn(format!(
            "branch is {commits_behind} commits behind origin/main; rebase on origin/main"
        ))
    } else {
        Verdict::Ok
    }
}

/// Oldest author time from `git log --format=%at` output; `None` when empty.
fn oldest_author_time(log: &str) -> Option<SystemTime> {
    log.lines()
        .filter_map(|l| l.trim().parse::<u64>().ok())
        .min()
        .map(|s| SystemTime::UNIX_EPOCH + Duration::from_secs(s))
}

pub fn run(ctx: &Ctx) -> Result<(), GateError> {
    let event = std::env::var("GITHUB_EVENT_NAME").unwrap_or_default();
    // Only pull requests matter in CI; pushes to main are the trunk itself.
    if ctx.stage == Stage::Ci && event == "push" {
        return Ok(());
    }
    let head_ref = std::env::var("GITHUB_HEAD_REF").unwrap_or_default();
    let branch = if head_ref.is_empty() {
        current_branch()?
    } else {
        head_ref
    };
    if is_exempt(&branch) {
        return Ok(());
    }
    let labels_env = if ctx.stage == Stage::Ci && event == "pull_request" {
        std::env::var("PR_LABELS").unwrap_or_default()
    } else {
        String::new()
    };
    let labels: Vec<&str> = labels_env
        .split(',')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();

    let mut verdicts = Vec::new();
    let log = run::output("git", &["log", "--format=%at", "origin/main..HEAD"])?;
    if let Some(oldest) = oldest_author_time(&log) {
        verdicts.push(apply_exception(
            check_age(oldest, SystemTime::now()),
            &labels,
        ));
    }
    let numstat = run::output(
        "git",
        &["diff", "--numstat", "--no-renames", "origin/main...HEAD"],
    )?;
    verdicts.push(apply_exception(
        check_size(changed_lines(&numstat)),
        &labels,
    ));
    if ctx.stage == Stage::PrePush {
        let behind = run::output("git", &["rev-list", "--count", "HEAD..origin/main"])?;
        verdicts.push(check_behind(behind.parse().unwrap_or(0)));
    }

    let mut failures = Vec::new();
    for v in verdicts {
        match v {
            Verdict::Ok => {}
            Verdict::Warn(m) => eprintln!("warning: {m}"),
            Verdict::Fail(m) => failures.push(m),
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(GateError::Violation(failures.join("\n")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_thresholds() {
        let t0 = SystemTime::UNIX_EPOCH;
        let d = |h: u64| t0 + Duration::from_secs(h * 3600);
        assert_eq!(check_age(t0, d(47)), Verdict::Ok);
        assert!(matches!(check_age(t0, d(49)), Verdict::Warn(_)));
        assert!(matches!(check_age(t0, d(121)), Verdict::Fail(_)));
    }

    #[test]
    fn size_excludes_lockfile_and_changelogs() {
        let ns = "300\t100\tcrates/datapack/src/lib.rs\n5000\t10\tCargo.lock\n40\t0\tcrates/datapack/CHANGELOG.md\n-\t-\tlogo.png\n";
        assert_eq!(changed_lines(ns), 400);
        assert_eq!(check_size(400), Verdict::Ok);
        assert!(matches!(check_size(401), Verdict::Warn(_)));
        assert!(matches!(check_size(801), Verdict::Fail(_)));
    }

    #[test]
    fn dir_globs_match_at_any_depth() {
        let ns = "10\t0\ta/tests/fixtures/x.sql\n10\t0\ttests/fixtures/y.sql\n10\t0\ta/snapshots/z.snap\n10\t0\ta/src/fixtures.rs\n";
        assert_eq!(changed_lines(ns), 10);
    }

    #[test]
    fn exception_label_downgrades_failure_only() {
        assert!(matches!(
            apply_exception(Verdict::Fail("x".into()), &["trunk-exception"]),
            Verdict::Warn(_)
        ));
        assert!(matches!(
            apply_exception(Verdict::Fail("x".into()), &["other"]),
            Verdict::Fail(_)
        ));
    }

    #[test]
    fn behind_warns_only_when_behind() {
        assert_eq!(check_behind(0), Verdict::Ok);
        assert!(matches!(check_behind(2), Verdict::Warn(_)));
    }

    #[test]
    fn oldest_time_is_the_minimum_and_empty_is_none() {
        assert_eq!(oldest_author_time(""), None);
        assert_eq!(
            oldest_author_time("300\n100\n200"),
            Some(SystemTime::UNIX_EPOCH + Duration::from_secs(100))
        );
    }
}
