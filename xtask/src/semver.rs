//! The `semver` gate. Crates are not published to crates.io, so each one is
//! checked against its latest release tag (`<package>-v<version>`, the tags
//! release-plz creates) instead of the registry. A crate with no release tag
//! has no baseline and is skipped.

use crate::gate::{Ctx, GateError};

pub fn run(_: &Ctx) -> Result<(), GateError> {
    crate::run::require("cargo-semver-checks")?;
    let tags = crate::run::output("git", &["tag", "--list", "*-v*", "--sort=-v:refname"])?;
    let baselines = latest_release_tags(&tags);
    if baselines.is_empty() {
        eprintln!("no release tags yet; nothing to compare against");
        return Ok(());
    }
    for (package, tag) in baselines {
        crate::run::cargo(&["semver-checks", "--package", package, "--baseline-rev", tag])?;
    }
    Ok(())
}

/// Picks the first tag listed for each package. `tags` must be sorted newest
/// first, one per line. Returns `(package, tag)` pairs in first-seen order.
fn latest_release_tags(tags: &str) -> Vec<(&str, &str)> {
    let mut out: Vec<(&str, &str)> = Vec::new();
    for tag in tags.lines().map(str::trim) {
        let Some((package, version)) = tag.rsplit_once("-v") else {
            continue;
        };
        if package.is_empty() || !version.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        if !out.iter().any(|(p, _)| *p == package) {
            out.push((package, tag));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::latest_release_tags;

    #[test]
    fn no_tags_means_no_baselines() {
        assert!(latest_release_tags("").is_empty());
    }

    #[test]
    fn keeps_newest_tag_per_package() {
        let tags = "dbc-pack-v0.3.0\ndbc-gear-v0.2.1\ndbc-pack-v0.2.0\ndbc-gear-v0.1.0\n";
        assert_eq!(
            latest_release_tags(tags),
            [
                ("dbc-pack", "dbc-pack-v0.3.0"),
                ("dbc-gear", "dbc-gear-v0.2.1")
            ]
        );
    }

    #[test]
    fn package_names_may_contain_dash_v() {
        assert_eq!(
            latest_release_tags("dbc-vault-v1.0.0"),
            [("dbc-vault", "dbc-vault-v1.0.0")]
        );
    }

    #[test]
    fn ignores_tags_that_are_not_releases() {
        assert!(latest_release_tags("-v1.0.0\nfoo-vbar\nv1.0.0").is_empty());
    }
}
