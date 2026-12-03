//! Run planning: whether a script may run, and with which login.
//!
//! [`plan_run`] layers approvals (§5.4 *Running*) on top of [`authorize`]. A
//! script the session's mode permits runs normally. Otherwise a matching
//! approval may allow it, using the login and database-guard setting of the
//! mode the script needs, capped at the connection's `max_mode`. The plain
//! guard is unchanged.

use datagear::{AccessMode, Classified, StatementKind};
use thiserror::Error;

use super::{Denied, authorize};
use crate::config::{ConnectionProfile, CredentialRef};
use crate::script::{Approval, Fingerprint, PreparedScript};

/// The front end a run comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum App {
    /// DataBaseCamp Studio: approvals may unlock any statement within the
    /// connection's ceiling.
    Studio,
    /// DataScout: strictly read-only. It is always treated as View, and
    /// approvals unlock only `Unknown` statements.
    Scout,
}

/// How an allowed run is carried out.
#[derive(Clone, PartialEq, Debug)]
pub struct RunPlan<'a> {
    /// The mode whose login and guard setting the run uses.
    pub login_mode: AccessMode,
    /// The credential for `login_mode`.
    pub credential: &'a CredentialRef,
    /// Whether the database-side guard applies: the profile enables it and
    /// `login_mode` is View.
    pub db_guard: bool,
    /// The approval the run relies on, or `None` for a normal run.
    pub approval: Option<ApprovedBy<'a>>,
}

/// The approval an approved run relies on.
#[derive(Clone, PartialEq, Debug)]
pub struct ApprovedBy<'a> {
    /// The matching approval.
    pub approval: &'a Approval,
    /// `false` when the script contains `Unknown` statements, so the
    /// classifier could not confirm what it does ("approved, unverified").
    pub verified: bool,
}

/// Why a run is refused.
#[derive(Clone, PartialEq, Eq, Debug, Error)]
pub enum RunDenied {
    /// The mode does not permit the script and no approval covers it, or the
    /// script is ad-hoc text without a fingerprint.
    #[error("{0}; no approval covers this script")]
    NotPermitted(Denied),
    /// The session's mode exceeds the connection's `max_mode`, so nothing runs.
    #[error("{mode} mode exceeds this connection's ceiling of {ceiling}")]
    ModeAboveCeiling {
        /// The session's mode.
        mode: AccessMode,
        /// The connection's `max_mode`.
        ceiling: AccessMode,
    },
    /// A statement of known kind exceeds the connection's `max_mode`; no
    /// approval can lift that.
    #[error("statement {index} ({kind:?}) exceeds this connection's ceiling of {ceiling}")]
    AboveCeiling {
        /// Zero-based position of the first such statement.
        index: usize,
        /// Its kind.
        kind: StatementKind,
        /// The connection's `max_mode`.
        ceiling: AccessMode,
    },
    /// DataScout never runs a statement known to write, even when approved.
    #[error("DataScout is read-only: statement {index} ({kind:?}) writes")]
    ScoutWrite {
        /// Zero-based position of the first such statement.
        index: usize,
        /// Its kind.
        kind: StatementKind,
    },
}

/// Decides whether a script may run and with which login.
///
/// This is for ad-hoc text: pass `fp = None`, so approvals never apply. Saved
/// scripts must go through [`crate::script::prepare`] and [`plan_script`],
/// which classify and fingerprint the parameterised text that actually runs.
///
/// Checks, in order:
/// 1. DataScout: any `DataWrite`, `SchemaChange` or `Destructive` statement is
///    refused with [`RunDenied::ScoutWrite`], approval or not. DataScout is
///    View-locked, so `mode` is treated as View there whatever is passed.
/// 2. A `mode` above `profile.max_mode` is refused with
///    [`RunDenied::ModeAboveCeiling`]; this fails closed on an inconsistent
///    session rather than trusting it.
/// 3. If `mode` permits every statement, the run is normal: `mode`'s login,
///    no approval.
/// 4. Otherwise the first approval in `approvals` (slice order) that applies
///    to `fp`, `mode` and `profile` is used. With none, or with `fp` `None`
///    (ad-hoc text), the run is refused with [`RunDenied::NotPermitted`].
/// 5. Every statement of known kind must be permitted by `profile.max_mode`,
///    else [`RunDenied::AboveCeiling`]. `Unknown` statements are exempt.
/// 6. The login is that of [`required_mode`] if within `max_mode`, otherwise
///    of `max_mode`; always View for DataScout. The approval is unverified
///    when any statement is `Unknown`.
///
/// `TransactionControl` is permitted in every mode.
///
/// # Errors
///
/// A [`RunDenied`] describing the first check that failed.
pub fn plan_run<'a>(
    app: App,
    mode: AccessMode,
    profile: &'a ConnectionProfile,
    stmts: &[Classified],
    fp: Option<&Fingerprint>,
    approvals: &'a [Approval],
) -> Result<RunPlan<'a>, RunDenied> {
    let scout = app == App::Scout;
    let mode = if scout { AccessMode::View } else { mode };
    if scout
        && let Some(s) = stmts.iter().find(|s| {
            matches!(
                s.kind,
                StatementKind::DataWrite | StatementKind::SchemaChange | StatementKind::Destructive
            )
        })
    {
        return Err(RunDenied::ScoutWrite {
            index: s.index,
            kind: s.kind,
        });
    }
    let ceiling = profile.max_mode;
    if !mode.within(ceiling) {
        return Err(RunDenied::ModeAboveCeiling { mode, ceiling });
    }
    let denied = match authorize(mode, stmts) {
        Ok(()) => return Ok(plan(profile, mode, None)),
        Err(denied) => denied,
    };
    let Some(approval) = fp.and_then(|fp| approvals.iter().find(|a| a.applies(fp, mode, profile)))
    else {
        return Err(RunDenied::NotPermitted(denied));
    };
    if let Some(s) = stmts
        .iter()
        .find(|s| s.kind != StatementKind::Unknown && !ceiling.permits(s.kind))
    {
        return Err(RunDenied::AboveCeiling {
            index: s.index,
            kind: s.kind,
            ceiling,
        });
    }
    let login_mode = if scout {
        AccessMode::View
    } else {
        let needed = required_mode(stmts);
        if needed.within(ceiling) {
            needed
        } else {
            ceiling
        }
    };
    let verified = stmts.iter().all(|s| s.kind != StatementKind::Unknown);
    Ok(plan(
        profile,
        login_mode,
        Some(ApprovedBy { approval, verified }),
    ))
}

/// Plans a run of a saved script: [`plan_run`] with the prepared statements
/// and fingerprint.
///
/// Phase 2 executes [`PreparedScript::sql`] with [`PreparedScript::params`]
/// bound, and nothing else, so what runs is what was classified and approved.
///
/// # Errors
///
/// As for [`plan_run`].
pub fn plan_script<'a>(
    app: App,
    mode: AccessMode,
    profile: &'a ConnectionProfile,
    prepared: &PreparedScript,
    approvals: &'a [Approval],
) -> Result<RunPlan<'a>, RunDenied> {
    plan_run(
        app,
        mode,
        profile,
        prepared.statements(),
        Some(prepared.fingerprint()),
        approvals,
    )
}

fn plan<'a>(
    profile: &'a ConnectionProfile,
    login_mode: AccessMode,
    approval: Option<ApprovedBy<'a>>,
) -> RunPlan<'a> {
    RunPlan {
        login_mode,
        credential: profile.credential_for(login_mode),
        db_guard: profile.db_guard && login_mode == AccessMode::View,
        approval,
    }
}

/// The least mode, in [`AccessMode::ALL`] order, that permits every statement.
///
/// An empty script needs View. A script mixing `DataWrite` and
/// `SchemaChange`, or containing `Destructive` or `Unknown`, needs Admin.
#[must_use]
pub fn required_mode(stmts: &[Classified]) -> AccessMode {
    AccessMode::ALL
        .into_iter()
        .find(|m| stmts.iter().all(|s| m.permits(s.kind)))
        .unwrap_or(AccessMode::Admin)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse_profiles;
    use crate::script::parse_approvals;
    use datagear::sql::{classify_sql, sqlparser::dialect::PostgreSqlDialect};

    const FP: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";
    const OTHER_FP: &str =
        "sha256:1111111111111111111111111111111111111111111111111111111111111111";

    fn profile(max_mode: &str, extra: &str) -> ConnectionProfile {
        let src = format!(
            r#"
            [[connection]]
            name = "reporting"
            driver = "postgres"
            max_mode = "{max_mode}"
            credential = {{ kind = "keyring", key = "view-login" }}
            {extra}
            "#
        );
        parse_profiles(&src).unwrap().connections.remove(0)
    }

    fn approvals(fingerprint: &str, modes: &str) -> Vec<Approval> {
        let src = format!(
            r#"
            [[approval]]
            script = "s.sql"
            fingerprint = "{fingerprint}"
            modes = {modes}
            connections = ["reporting"]
            approved_by = "Pat"
            approved_at = 2026-12-03T10:00:00Z
            "#
        );
        parse_approvals(&src).unwrap().approvals
    }

    fn fp() -> Fingerprint {
        Fingerprint::try_from(FP.to_owned()).unwrap()
    }

    fn classify(sql: &str) -> Vec<Classified> {
        classify_sql(&PostgreSqlDialect {}, sql)
    }

    fn unknown() -> Vec<Classified> {
        vec![Classified {
            index: 0,
            kind: StatementKind::Unknown,
            sql: "???".into(),
        }]
    }

    fn kinds(ks: &[StatementKind]) -> Vec<Classified> {
        ks.iter()
            .enumerate()
            .map(|(index, &kind)| Classified {
                index,
                kind,
                sql: String::new(),
            })
            .collect()
    }

    #[test]
    fn permitted_runs_normally() {
        let p = profile("view", "");
        let plan = plan_run(
            App::Studio,
            AccessMode::View,
            &p,
            &classify("SELECT 1"),
            Some(&fp()),
            &[],
        )
        .unwrap();
        assert_eq!(plan.login_mode, AccessMode::View);
        assert!(plan.approval.is_none());
        assert!(plan.db_guard);
        assert_eq!(plan.credential, &p.credential);
    }

    #[test]
    fn no_approval_denied() {
        let p = profile("admin", "");
        let err = plan_run(
            App::Studio,
            AccessMode::View,
            &p,
            &classify("DELETE FROM t"),
            Some(&fp()),
            &[],
        )
        .unwrap_err();
        let RunDenied::NotPermitted(denied) = err else {
            panic!("expected NotPermitted, got {err:?}");
        };
        assert_eq!(denied.mode, AccessMode::View);
        assert_eq!(denied.denials.len(), 1);
        assert_eq!(denied.denials[0].kind, StatementKind::DataWrite);
    }

    #[test]
    fn non_matching_approval_denied() {
        let p = profile("admin", "");
        let a = approvals(OTHER_FP, r#"["view"]"#);
        let err = plan_run(
            App::Studio,
            AccessMode::View,
            &p,
            &classify("DELETE FROM t"),
            Some(&fp()),
            &a,
        )
        .unwrap_err();
        assert!(matches!(err, RunDenied::NotPermitted(_)), "{err:?}");
    }

    #[test]
    fn approved_write_uses_edit_login() {
        let p = profile(
            "admin",
            r#"[connection.mode_credentials.edit]
            kind = "keyring"
            key = "edit-login""#,
        );
        let a = approvals(FP, r#"["view"]"#);
        let plan = plan_run(
            App::Studio,
            AccessMode::View,
            &p,
            &classify("DELETE FROM t"),
            Some(&fp()),
            &a,
        )
        .unwrap();
        assert_eq!(plan.login_mode, AccessMode::Edit);
        assert_eq!(
            plan.credential,
            &CredentialRef::Keyring {
                key: "edit-login".into()
            }
        );
        assert!(!plan.db_guard);
        let by = plan.approval.unwrap();
        assert!(by.verified);
        assert!(std::ptr::eq(by.approval, &raw const a[0]));
    }

    #[test]
    fn first_matching_approval_is_used() {
        let p = profile("admin", "");
        let mut a = approvals(OTHER_FP, r#"["view"]"#);
        a.extend(approvals(FP, r#"["edit"]"#));
        a.extend(approvals(FP, r#"["view"]"#));
        a.extend(approvals(FP, r#"["view"]"#));
        let plan = plan_run(
            App::Studio,
            AccessMode::View,
            &p,
            &classify("DELETE FROM t"),
            Some(&fp()),
            &a,
        )
        .unwrap();
        assert!(std::ptr::eq(
            plan.approval.unwrap().approval,
            &raw const a[2]
        ));
    }

    #[test]
    fn approval_cannot_exceed_ceiling() {
        let p = profile("view", "");
        let a = approvals(FP, r#"["view"]"#);
        let err = plan_run(
            App::Studio,
            AccessMode::View,
            &p,
            &classify("DELETE FROM t"),
            Some(&fp()),
            &a,
        )
        .unwrap_err();
        assert_eq!(
            err,
            RunDenied::AboveCeiling {
                index: 0,
                kind: StatementKind::DataWrite,
                ceiling: AccessMode::View,
            }
        );
    }

    #[test]
    fn unknown_capped_at_ceiling() {
        let p = profile("view", "");
        let a = approvals(FP, r#"["view"]"#);
        let plan = plan_run(
            App::Studio,
            AccessMode::View,
            &p,
            &unknown(),
            Some(&fp()),
            &a,
        )
        .unwrap();
        assert_eq!(plan.login_mode, AccessMode::View);
        assert!(plan.db_guard);
        assert!(!plan.approval.unwrap().verified);
    }

    #[test]
    fn unknown_uses_admin_where_allowed() {
        let p = profile("admin", "");
        let a = approvals(FP, r#"["view"]"#);
        let plan = plan_run(
            App::Studio,
            AccessMode::View,
            &p,
            &unknown(),
            Some(&fp()),
            &a,
        )
        .unwrap();
        assert_eq!(plan.login_mode, AccessMode::Admin);
        assert!(!plan.db_guard);
    }

    #[test]
    fn unknown_with_schema_change_capped_at_manage() {
        // Unknown needs Admin, so the login falls back to the Manage ceiling,
        // which still permits the known SchemaChange statement.
        let p = profile("manage", "");
        let a = approvals(FP, r#"["view"]"#);
        let mut stmts = unknown();
        stmts.extend(classify("CREATE TABLE t (a int)").into_iter().map(|mut s| {
            s.index = 1;
            s
        }));
        let plan = plan_run(App::Studio, AccessMode::View, &p, &stmts, Some(&fp()), &a).unwrap();
        assert_eq!(plan.login_mode, AccessMode::Manage);
        assert!(!plan.approval.unwrap().verified);
    }

    #[test]
    fn scout_blocks_known_writes_even_if_approved() {
        let p = profile("admin", "");
        let a = approvals(FP, r#"["view"]"#);
        let err = plan_run(
            App::Scout,
            AccessMode::View,
            &p,
            &classify("SELECT 1; DELETE FROM t; DROP TABLE t"),
            Some(&fp()),
            &a,
        )
        .unwrap_err();
        assert_eq!(
            err,
            RunDenied::ScoutWrite {
                index: 1,
                kind: StatementKind::DataWrite,
            }
        );
    }

    #[test]
    fn scout_allows_approved_unknown_as_view() {
        let p = profile("admin", "");
        let a = approvals(FP, r#"["view"]"#);
        let plan = plan_run(
            App::Scout,
            AccessMode::View,
            &p,
            &unknown(),
            Some(&fp()),
            &a,
        )
        .unwrap();
        assert_eq!(plan.login_mode, AccessMode::View);
        assert!(plan.db_guard);
        assert!(!plan.approval.unwrap().verified);
    }

    #[test]
    fn scout_is_view_locked() {
        // A non-View mode passed for DataScout is treated as View: an approval
        // for Admin does not apply, and the login stays View.
        let p = profile("admin", "");
        let admin_only = approvals(FP, r#"["admin"]"#);
        let err = plan_run(
            App::Scout,
            AccessMode::Admin,
            &p,
            &unknown(),
            Some(&fp()),
            &admin_only,
        )
        .unwrap_err();
        let RunDenied::NotPermitted(denied) = err else {
            panic!("expected NotPermitted, got {err:?}");
        };
        assert_eq!(denied.mode, AccessMode::View);

        let plan = plan_run(
            App::Scout,
            AccessMode::Admin,
            &p,
            &classify("SELECT 1"),
            None,
            &[],
        )
        .unwrap();
        assert_eq!(plan.login_mode, AccessMode::View);
        assert!(plan.db_guard);
    }

    #[test]
    fn mode_above_ceiling_never_runs() {
        let p = profile("view", "");
        let err = plan_run(
            App::Studio,
            AccessMode::Admin,
            &p,
            &classify("SELECT 1"),
            None,
            &[],
        )
        .unwrap_err();
        assert_eq!(
            err,
            RunDenied::ModeAboveCeiling {
                mode: AccessMode::Admin,
                ceiling: AccessMode::View,
            }
        );
    }

    #[test]
    fn ad_hoc_text_never_approved() {
        let p = profile("admin", "");
        let a = approvals(FP, r#"["view"]"#);
        let err = plan_run(
            App::Studio,
            AccessMode::View,
            &p,
            &classify("DELETE FROM t"),
            None,
            &a,
        )
        .unwrap_err();
        assert!(matches!(err, RunDenied::NotPermitted(_)), "{err:?}");
    }

    #[test]
    fn transaction_control_runs_in_view() {
        let p = profile("view", "");
        let plan = plan_run(
            App::Scout,
            AccessMode::View,
            &p,
            &classify("BEGIN; SELECT 1; COMMIT"),
            None,
            &[],
        )
        .unwrap();
        assert_eq!(plan.login_mode, AccessMode::View);
    }

    #[test]
    fn plan_script_uses_classified_parameterised_sql() {
        use crate::script::{load_script, prepare};
        use datagear::sql::SqlDialect;

        let d = SqlDialect::postgres();
        let src = "-- dbc:script\n-- name = \"x\"\n-- [vars.ID]\n-- type = \"integer\"\nDELETE FROM t WHERE id = {{ID}}\n";
        let prepared = prepare(load_script(src, &d).unwrap(), &d).unwrap();
        let p = profile("admin", "");
        let a = approvals(prepared.fingerprint().as_str(), r#"["view"]"#);
        let err = plan_script(App::Scout, AccessMode::View, &p, &prepared, &a).unwrap_err();
        assert_eq!(
            err,
            RunDenied::ScoutWrite {
                index: 0,
                kind: StatementKind::DataWrite,
            }
        );
    }

    #[test]
    fn approval_for_other_connection_denied() {
        let p = profile("admin", "");
        let a = parse_approvals(&format!(
            r#"
            [[approval]]
            script = "s.sql"
            fingerprint = "{FP}"
            modes = ["view"]
            connections = ["other"]
            approved_by = "Pat"
            approved_at = 2026-12-03T10:00:00Z
            "#
        ))
        .unwrap()
        .approvals;
        let err = plan_run(
            App::Studio,
            AccessMode::View,
            &p,
            &classify("DELETE FROM t"),
            Some(&fp()),
            &a,
        )
        .unwrap_err();
        assert!(matches!(err, RunDenied::NotPermitted(_)), "{err:?}");
    }

    #[test]
    fn scout_read_and_unknown_approved_unverified() {
        use StatementKind::{Read, Unknown};
        let p = profile("admin", "");
        let a = approvals(FP, r#"["view"]"#);
        let stmts = kinds(&[Read, Unknown]);
        let plan = plan_run(App::Scout, AccessMode::View, &p, &stmts, Some(&fp()), &a).unwrap();
        assert_eq!(plan.login_mode, AccessMode::View);
        assert!(!plan.approval.unwrap().verified);
    }

    #[test]
    fn unknown_with_write_capped_at_edit() {
        use StatementKind::{DataWrite, Unknown};
        let p = profile("edit", "");
        let a = approvals(FP, r#"["view"]"#);
        let stmts = kinds(&[Unknown, DataWrite]);
        let plan = plan_run(App::Studio, AccessMode::View, &p, &stmts, Some(&fp()), &a).unwrap();
        assert_eq!(plan.login_mode, AccessMode::Edit);
        assert!(!plan.approval.unwrap().verified);
    }

    #[test]
    fn db_guard_off_in_profile_stays_off() {
        let p = profile("view", "db_guard = false");
        let plan = plan_run(
            App::Studio,
            AccessMode::View,
            &p,
            &classify("SELECT 1"),
            None,
            &[],
        )
        .unwrap();
        assert_eq!(plan.login_mode, AccessMode::View);
        assert!(!plan.db_guard);
    }

    #[test]
    fn empty_script_runs_in_session_mode() {
        let p = profile("admin", "");
        let plan = plan_run(App::Studio, AccessMode::Edit, &p, &[], None, &[]).unwrap();
        assert_eq!(plan.login_mode, AccessMode::Edit);
        assert!(plan.approval.is_none());
    }

    #[test]
    fn required_mode_table() {
        use StatementKind::{
            DataWrite, Destructive, Read, SchemaChange, TransactionControl, Unknown,
        };
        let cases: [(&[StatementKind], AccessMode); 8] = [
            (&[Read], AccessMode::View),
            (&[DataWrite], AccessMode::Edit),
            (&[SchemaChange], AccessMode::Manage),
            (&[DataWrite, SchemaChange], AccessMode::Admin),
            (&[Destructive], AccessMode::Admin),
            (&[Unknown], AccessMode::Admin),
            (&[TransactionControl, Read], AccessMode::View),
            (&[], AccessMode::View),
        ];
        for (ks, want) in cases {
            assert_eq!(required_mode(&kinds(ks)), want, "{ks:?}");
        }
    }
}
