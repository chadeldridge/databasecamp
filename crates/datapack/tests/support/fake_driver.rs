#![allow(dead_code, clippy::unwrap_used)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use datagear::sql::SqlDialect;
use datagear::template::ParamValue;
use datagear::{
    Canceller, ConnectConfig, Connection, Credentials, Dialect, Driver, DriverError, ExecRequest,
    GuardSupport, SchemaTree, StatementResult,
};
use secrecy::ExposeSecret;
use tokio::sync::Notify;

type ResultQueue = Arc<Mutex<VecDeque<Result<Vec<StatementResult>, DriverError>>>>;

#[derive(Default, Debug)]
pub struct FakeLog {
    pub connects: Vec<(ConnectConfig, Option<String>)>,
    pub guards: Vec<bool>,
    pub executes: Vec<(String, Vec<String>)>,
    pub closes: Vec<usize>,
    pub cancels: Vec<usize>,
}

#[derive(Clone)]
pub struct FakeDriver {
    id: &'static str,
    log: Arc<Mutex<FakeLog>>,
    results: ResultQueue,
    block_on_execute: Arc<AtomicBool>,
    next_conn_id: Arc<AtomicUsize>,
}

impl FakeDriver {
    pub fn new() -> (Self, Arc<Mutex<FakeLog>>) {
        let log = Arc::new(Mutex::new(FakeLog::default()));
        let driver = Self {
            id: "fake",
            log: Arc::clone(&log),
            results: Arc::new(Mutex::new(VecDeque::new())),
            block_on_execute: Arc::new(AtomicBool::new(false)),
            next_conn_id: Arc::new(AtomicUsize::new(1)),
        };
        (driver, log)
    }

    pub fn with_id(mut self, id: &'static str) -> Self {
        self.id = id;
        self
    }

    pub fn push_result(&self, res: Result<Vec<StatementResult>, DriverError>) {
        self.results.lock().unwrap().push_back(res);
    }

    pub fn set_block_until_cancelled(&self, block: bool) {
        self.block_on_execute.store(block, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl Driver for FakeDriver {
    fn id(&self) -> &'static str {
        self.id
    }

    fn dialect(&self) -> Arc<dyn Dialect> {
        Arc::new(SqlDialect::postgres())
    }

    fn default_port(&self) -> u16 {
        1
    }

    async fn connect(
        &self,
        cfg: &ConnectConfig,
        creds: &Credentials,
    ) -> Result<Box<dyn Connection>, DriverError> {
        let pw = creds
            .password
            .as_ref()
            .map(|p| p.expose_secret().to_owned());
        self.log.lock().unwrap().connects.push((cfg.clone(), pw));
        let id = self.next_conn_id.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeConnection {
            id,
            log: Arc::clone(&self.log),
            results: Arc::clone(&self.results),
            block_on_execute: Arc::clone(&self.block_on_execute),
            cancelled: Arc::new(AtomicBool::new(false)),
            cancel_notify: Arc::new(Notify::new()),
        }))
    }
}

struct FakeConnection {
    id: usize,
    log: Arc<Mutex<FakeLog>>,
    results: ResultQueue,
    block_on_execute: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
}

struct FakeCanceller {
    id: usize,
    log: Arc<Mutex<FakeLog>>,
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
}

#[async_trait::async_trait]
impl Canceller for FakeCanceller {
    async fn cancel(&self) -> Result<(), DriverError> {
        self.log.lock().unwrap().cancels.push(self.id);
        self.cancelled.store(true, Ordering::SeqCst);
        self.cancel_notify.notify_waiters();
        Ok(())
    }
}

#[async_trait::async_trait]
impl Connection for FakeConnection {
    async fn execute(&mut self, req: ExecRequest<'_>) -> Result<Vec<StatementResult>, DriverError> {
        let params = req.params.iter().map(render_param).collect();
        self.log
            .lock()
            .unwrap()
            .executes
            .push((req.sql.to_owned(), params));
        if self.block_on_execute.load(Ordering::SeqCst) {
            loop {
                let notified = self.cancel_notify.notified();
                if self.cancelled.load(Ordering::SeqCst) {
                    return Err(DriverError::Cancelled);
                }
                notified.await;
            }
        }
        self.results
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Ok(Vec::new()))
    }

    fn canceller(&self) -> Arc<dyn Canceller> {
        Arc::new(FakeCanceller {
            id: self.id,
            log: Arc::clone(&self.log),
            cancelled: Arc::clone(&self.cancelled),
            cancel_notify: Arc::clone(&self.cancel_notify),
        })
    }

    async fn apply_guard(&mut self, read_only: bool) -> Result<GuardSupport, DriverError> {
        self.log.lock().unwrap().guards.push(read_only);
        Ok(GuardSupport::Enforced)
    }

    async fn introspect(&mut self) -> Result<SchemaTree, DriverError> {
        Ok(SchemaTree {
            schemas: Vec::new(),
        })
    }

    async fn close(self: Box<Self>) -> Result<(), DriverError> {
        self.log.lock().unwrap().closes.push(self.id);
        Ok(())
    }
}

fn render_param(p: &ParamValue) -> String {
    match p {
        ParamValue::Null => "NULL".to_owned(),
        ParamValue::Text(s)
        | ParamValue::Date(s)
        | ParamValue::Timestamp(s)
        | ParamValue::Uuid(s) => s.clone(),
        ParamValue::SecretText(_) => "<secret>".to_owned(),
        ParamValue::Integer(n) => n.to_string(),
        ParamValue::Number(x) => x.to_string(),
        ParamValue::Boolean(b) => b.to_string(),
    }
}
