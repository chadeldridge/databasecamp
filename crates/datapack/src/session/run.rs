//! Execution of ad-hoc SQL and approved saved scripts through [`Session`].

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use datagear::template::bind;
use datagear::{Canceller, ExecOpts, ExecRequest};

use super::cancel::ProxyCanceller;
use super::connect::open_connection;
use super::{ApprovalUsed, RunOutcome, Session, SessionError};
use crate::credential::SecretString;
use crate::guard::{classify_checked, plan_adhoc, plan_script};
use crate::script::{Approval, PreparedScript, ScriptError};

struct CancellerGuard<'a> {
    proxy: &'a ProxyCanceller,
    restore: Arc<dyn Canceller>,
}

impl Drop for CancellerGuard<'_> {
    fn drop(&mut self) {
        self.proxy.swap(Arc::clone(&self.restore));
    }
}

impl Session {
    /// Classifies, authorizes, and executes ad-hoc SQL text on the session connection.
    ///
    /// Whitespace- and comment-only input succeeds immediately without sending
    /// anything to the database.
    ///
    /// # Errors
    ///
    /// Returns [`SessionError::Denied`] if the current mode does not permit
    /// every statement, or credential/driver errors if an idle revert or
    /// execution fails.
    pub async fn run_adhoc(
        &mut self,
        text: &str,
        opts: ExecOpts,
        now: Instant,
    ) -> Result<RunOutcome, SessionError> {
        self.touch_activity(now).await?;
        let statements = classify_checked(self.dialect.as_ref(), text);
        if statements.is_empty() {
            return Ok(RunOutcome {
                results: Vec::new(),
                statements,
                login_mode: self.mode(),
                approval: None,
                elapsed: Duration::ZERO,
            });
        }
        let plan = plan_adhoc(self.app, self.mode(), &self.profile, &statements)?;
        let start = Instant::now();
        let results = self
            .conn
            .execute(ExecRequest {
                sql: text,
                params: &[],
                opts,
            })
            .await?;
        Ok(RunOutcome {
            results,
            statements,
            login_mode: plan.login_mode,
            approval: None,
            elapsed: start.elapsed(),
        })
    }

    /// Executes a prepared saved script, binding `inputs` and using a matching
    /// approval on a short-lived connection when required.
    ///
    /// # Errors
    ///
    /// Returns [`SessionError::Script`] on dialect mismatch,
    /// [`SessionError::Denied`] if neither the current mode nor an approval
    /// permits the script, [`SessionError::Template`] if `inputs` fail
    /// validation, or credential/driver errors if connecting or executing fails.
    pub async fn run_script(
        &mut self,
        prepared: &PreparedScript,
        inputs: &BTreeMap<String, SecretString>,
        approvals: &[Approval],
        opts: ExecOpts,
        now: Instant,
    ) -> Result<RunOutcome, SessionError> {
        if prepared.dialect_id() != self.dialect.id() {
            return Err(SessionError::Script(ScriptError::DialectMismatch {
                expected: self.dialect.id().to_owned(),
                found: prepared.dialect_id().to_owned(),
            }));
        }
        self.touch_activity(now).await?;
        let plan = plan_script(self.app, self.mode(), &self.profile, prepared, approvals)?;
        let params = bind(
            &prepared.script().parameterized,
            &prepared.script().file.vars,
            inputs,
        )?;
        let login_mode = plan.login_mode;
        let start = Instant::now();

        let (results, approval) = if let Some(approved) = plan.approval {
            let mut short_conn = open_connection(
                self.driver.as_ref(),
                &self.connect_cfg,
                plan.credential,
                self.secrets.as_ref(),
                self.vault.as_deref(),
                plan.db_guard,
            )
            .await?;
            let session_canceller = self.conn.canceller();
            self.canceller.swap(short_conn.canceller());
            let guard = CancellerGuard {
                proxy: &self.canceller,
                restore: session_canceller,
            };
            let exec_res = short_conn
                .execute(ExecRequest {
                    sql: prepared.sql(),
                    params: &params,
                    opts,
                })
                .await;
            drop(guard);
            let close_res = short_conn.close().await;
            let results = exec_res?;
            close_res?;
            let used = ApprovalUsed {
                fingerprint: approved.approval.fingerprint.clone(),
                approved_by: approved.approval.approved_by.clone(),
                verified: approved.verified,
            };
            (results, Some(used))
        } else {
            let results = self
                .conn
                .execute(ExecRequest {
                    sql: prepared.sql(),
                    params: &params,
                    opts,
                })
                .await?;
            (results, None)
        };

        Ok(RunOutcome {
            results,
            statements: prepared.statements().to_vec(),
            login_mode,
            approval,
            elapsed: start.elapsed(),
        })
    }
}
