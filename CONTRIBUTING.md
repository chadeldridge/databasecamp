# Contributing

## Trunk-based workflow

`main` is the only long-lived branch and is always releasable. There are no `develop`, `release/*` or long-running feature branches.

- **Short-lived branches.** Cut each branch from `origin/main` and merge it back within days. CI warns when a branch is more than 2 days old and fails it after 5. Age is measured from the oldest author date on the branch, so rebasing does not reset it. Old branches drift from `main`, hide integration problems and make reviews harder.
- **Small PRs.** CI warns above 400 changed lines and fails above 800. `Cargo.lock`, `CHANGELOG.md`, test fixtures and snapshots do not count. Small PRs get reviewed properly, are easy to revert and keep each squash commit meaningful in the changelog.
- **`trunk-exception` label.** A maintainer can add this label to downgrade a failure to a warning for the rare PR that cannot be split, such as a large mechanical rename.
- **Squash merge only.** One PR becomes one Conventional Commit on `main`. The PR title is the commit subject and the PR description is the commit body.
- **Unfinished work ships dark.** Incomplete features merge behind a Cargo feature or a runtime flag that is off by default. Do not keep a branch open to hide unfinished work.

## Conventional Commits

Commits, PR titles and PR descriptions follow [Conventional Commits 1.0](https://www.conventionalcommits.org/): `<type>[optional scope][!]: <description>`.

Allowed types: `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`.

Recommended scopes (an unknown scope warns but does not fail): `pack`, `gear`, `app`, `tui`, `gui`, `scout`, `postgres`, `mysql`, `mongodb`, `bigquery`, `gcp`, `xtask`, `deps`, `ci`.

Use `!` after the type or scope, or a `BREAKING CHANGE:` footer, for breaking changes. The two must agree. Security fixes use `fix(<scope>)!` or `fix(<scope>)` with a `Security:` footer so they are grouped in release notes.

## Branch names

The branch prefix is the Conventional Commit type: `<type>/[<issue>-]<short-kebab-description>`.

```
feat/142-bigquery-dry-run
fix/181-pg-tls-sni
docs/contributing-xtask
ci/pin-actions
chore/deps-tokio-1-55
```

The pattern is `^(feat|fix|docs|style|refactor|perf|test|build|ci|chore|revert)/([0-9]+-)?[a-z0-9]+(-[a-z0-9]+)*$`. `main`, `dependabot/*` and `release-plz-*` are exempt.

## Local checks: `cargo xtask`

Every quality gate is defined once in the private `xtask` crate. Git hooks and CI both call it, so they cannot drift apart.

```
cargo xtask setup              # install pinned tools and set core.hooksPath to .githooks
cargo xtask check              # run every local CI gate (skips integration)
cargo xtask gate <name>        # run a single gate, e.g. fmt, clippy, test, typos
cargo xtask gate integration   # run Docker-backed integration tests (requires Docker)
cargo xtask gate --list        # list gates (add --json for the CI matrix)
```

Run `cargo xtask setup` once after cloning. The hooks are thin shims over `cargo xtask hook`, so a commit that passes locally passes the same gates in CI. `integration` requires a running Docker daemon and is skipped by `cargo xtask check`; run it explicitly with `cargo xtask gate integration`.

## Adding a command

Every user-facing command is defined once in `crates/dbc-app/src/command.rs` and shared by the keymap, command palette, and `:` command line:

1. Add a variant to `CommandId` and a matching `CommandSpec` entry in `REGISTRY` (kebab-case unique name, unique aliases, context, args, bang flag, default bindings, and `scout` flag).
2. Add or reuse the corresponding `Message` variant and handle it in `crates/dbc-app/src/update.rs`, plus its arm in `command::to_message`.
3. Add the command to `docs/palette.md` (enforced by `docs_list_every_command` in `crates/dbc-app/tests/docs.rs`).
4. Add tests covering argument validation, `update` behavior, and any access-mode guard expectations.

## Vim conformance tests

Modal editing behavior is specified by data-driven TOML tables under `crates/dbc-app/tests/vim/*.toml`. Each `[[case]]` entry defines:

- `name` — short unique case identifier.
- `before` and `after` — buffer text with a single `‸` (`U+2038`) cursor marker preceding the character under the cursor (or standing alone on an empty line).
- `keys` — Vim key sequence (e.g. `dw`, `<Esc>`, `<C-r>`).
- `nvim` — Neovim reference version (e.g. `"0.11"`).
- Optional fields: `mode` (expected final mode label), `register` (`name`, `text`, `kind`), `clipboard` (`"always"`, `"never"`, `"on_yank"`), and `smartcase` (`bool`).

To re-verify all tables against a local Neovim 0.11 binary:

```sh
cargo test -p dbc-app --test vim_conformance -- --ignored
```

If `nvim` is not on `PATH`, the ignored verification test prints a skip notice and passes.

## Minimum Supported Rust Version (MSRV)

The MSRV is declared as `rust-version` in the workspace `Cargo.toml` and checked in CI.

**Policy:** the MSRV tracks the N-2 stable Rust release. Support for a version is dropped only after two newer stable releases have shipped. The repository toolchain itself is pinned in `rust-toolchain.toml`.

The MSRV may only be raised in a minor release, never in a patch release. A PR that needs a newer Rust than the current MSRV is accepted only if the bump is intentional and versioned accordingly.

## Changelogs and releases

Changelogs are generated by release-plz from squash commits. Do not edit `CHANGELOG.md` by hand. The PR title and description are what end up in the release notes, so write them as you would a changelog entry.

Release flow:

1. Merging a PR to `main` triggers release-plz, which opens or updates a release PR labelled `release`. It bumps versions per crate from the commit history and from public API changes found by `cargo-semver-checks`, and updates each crate's `CHANGELOG.md`. Each crate's current release is read from its latest `<package>-v<version>` git tag (`git_only`), not from crates.io.
2. A maintainer reviews and squash-merges the release PR.
3. On that merge release-plz tags the changed crates as `<package>-v<version>` and creates GitHub releases. Nothing is published to crates.io.

Release PR token: PRs opened with the default `GITHUB_TOKEN` do not trigger CI, so the required checks never run on the release PR. To fix this, create a fine-grained personal access token scoped to this repository only, with **Contents: Read and write** and **Pull requests: Read and write**, and add it as the repository secret `DATABASECAMP_RELEASE_PLZ_TOKEN`. Both release-plz jobs use it when present. Without it the workflow falls back to `GITHUB_TOKEN`, release PRs do not run CI, and opening PRs requires "Allow GitHub Actions to create and approve pull requests" to be enabled in the repository settings.

`xtask` and `dbc-gui` are never released. The studio package is named `databasecamp` and installs the `dbc` binary. Pushes to `main` that are not a merged release PR never publish. The `release-check` gate runs `cargo publish --dry-run` in CI to catch packaging problems before a release, even though nothing is published.
