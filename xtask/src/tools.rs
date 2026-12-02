//! Pinned external tools installed by `cargo xtask setup` and CI.

pub struct Tool {
    /// Executable name, also used for the `<bin> --version` check.
    pub bin: &'static str,
    pub krate: &'static str,
    pub version: &'static str,
}

pub static TOOLS: &[Tool] = &[
    Tool {
        bin: "cargo-nextest",
        krate: "cargo-nextest",
        version: "0.9.152",
    },
    Tool {
        bin: "cargo-deny",
        krate: "cargo-deny",
        version: "0.22.2",
    },
    Tool {
        bin: "cargo-hack",
        krate: "cargo-hack",
        version: "0.6.46",
    },
    Tool {
        bin: "cargo-semver-checks",
        krate: "cargo-semver-checks",
        version: "0.51.0",
    },
    Tool {
        bin: "typos",
        krate: "typos-cli",
        version: "1.52.2",
    },
    Tool {
        bin: "committed",
        krate: "committed",
        version: "1.1.12",
    },
    Tool {
        bin: "release-plz",
        krate: "release-plz",
        version: "0.4.3",
    },
];

/// Tools that are not crates: `(bin, install hint)`.
pub static SYSTEM_TOOLS: &[(&str, &str)] = &[
    ("gitleaks", "pacman -S gitleaks | brew install gitleaks"),
    (
        "actionlint",
        "pacman -S actionlint | brew install actionlint",
    ),
    (
        "shellcheck",
        "pacman -S shellcheck | brew install shellcheck",
    ),
];

/// Value for the `tool:` input of `taiki-e/install-action`.
pub fn install_action_spec() -> String {
    TOOLS
        .iter()
        .map(|t| format!("{}@{}", t.krate, t.version))
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_spec_lists_every_crate_tool_pinned() {
        let spec = install_action_spec();
        for t in TOOLS {
            assert!(spec.contains(&format!("{}@{}", t.krate, t.version)));
        }
    }
}
