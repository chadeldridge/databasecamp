use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;

#[test]
fn help_matches_fixture() {
    let output = cargo_bin_cmd!("datascout")
        .arg("--help")
        .output()
        .expect("run datascout --help");
    assert!(output.status.success(), "datascout --help should succeed");

    let stdout = String::from_utf8(output.stdout)
        .expect("utf-8 help output")
        .replace("\r\n", "\n")
        .replace("Usage: datascout.exe", "Usage: datascout");
    let expected = include_str!("fixtures/help.txt").replace("\r\n", "\n");

    assert_eq!(stdout, expected);
    assert!(stdout.contains("read-only"));
    assert!(!stdout.contains("--mode"));
}

#[test]
fn version_prints_package_version() {
    cargo_bin_cmd!("datascout")
        .arg("--version")
        .assert()
        .success()
        .stdout(format!("datascout {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn mode_flag_is_rejected() {
    cargo_bin_cmd!("datascout")
        .args(["--mode", "edit"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--mode"));
}
