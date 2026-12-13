#![allow(dead_code)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use datagear::sql::SqlDialect;
use datagear::{
    Canceller, ConnectConfig, Connection, Credentials, Dialect, Driver, DriverError, ExecRequest,
    GuardSupport, SchemaTree, StatementResult,
};
use tokio::sync::Notify;

type ResultQueue = Arc<Mutex<VecDeque<Result<Vec<StatementResult>, DriverError>>>>;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default, Debug)]
pub struct FakeLog {
    pub executes: Vec<String>,
    pub closes: Vec<usize>,
    pub cancels: Vec<usize>,
}

#[derive(Clone)]
pub struct FakeDriver {
    log: Arc<Mutex<FakeLog>>,
    connect_errors: Arc<Mutex<VecDeque<DriverError>>>,
    results: ResultQueue,
    schema: Arc<Mutex<SchemaTree>>,
    block_on_execute: Arc<AtomicBool>,
    execute_notify: Arc<Notify>,
    next_conn_id: Arc<AtomicUsize>,
}

impl FakeDriver {
    pub fn new() -> (Self, Arc<Mutex<FakeLog>>) {
        let log = Arc::new(Mutex::new(FakeLog::default()));
        let driver = Self {
            log: Arc::clone(&log),
            connect_errors: Arc::new(Mutex::new(VecDeque::new())),
            results: Arc::new(Mutex::new(VecDeque::new())),
            schema: Arc::new(Mutex::new(SchemaTree {
                schemas: Vec::new(),
            })),
            block_on_execute: Arc::new(AtomicBool::new(false)),
            execute_notify: Arc::new(Notify::new()),
            next_conn_id: Arc::new(AtomicUsize::new(1)),
        };
        (driver, log)
    }

    pub fn push_connect_error(&self, err: DriverError) {
        lock(&self.connect_errors).push_back(err);
    }

    pub fn push_result(&self, res: Result<Vec<StatementResult>, DriverError>) {
        lock(&self.results).push_back(res);
    }

    pub fn set_schema(&self, tree: SchemaTree) {
        *lock(&self.schema) = tree;
    }

    pub fn set_block_until_cancelled(&self, block: bool) {
        self.block_on_execute.store(block, Ordering::SeqCst);
    }

    pub async fn wait_for_execute(&self, expected_count: usize) {
        loop {
            let notified = self.execute_notify.notified();
            if lock(&self.log).executes.len() >= expected_count {
                return;
            }
            notified.await;
        }
    }
}

#[async_trait::async_trait]
impl Driver for FakeDriver {
    fn id(&self) -> &'static str {
        "fake"
    }

    fn dialect(&self) -> Arc<dyn Dialect> {
        Arc::new(SqlDialect::postgres())
    }

    fn default_port(&self) -> u16 {
        5432
    }

    async fn connect(
        &self,
        _cfg: &ConnectConfig,
        _creds: &Credentials,
    ) -> Result<Box<dyn Connection>, DriverError> {
        if let Some(err) = lock(&self.connect_errors).pop_front() {
            return Err(err);
        }
        let id = self.next_conn_id.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeConnection {
            id,
            log: Arc::clone(&self.log),
            results: Arc::clone(&self.results),
            schema: Arc::clone(&self.schema),
            block_on_execute: Arc::clone(&self.block_on_execute),
            execute_notify: Arc::clone(&self.execute_notify),
            cancelled: Arc::new(AtomicBool::new(false)),
            cancel_notify: Arc::new(Notify::new()),
        }))
    }
}

struct FakeConnection {
    id: usize,
    log: Arc<Mutex<FakeLog>>,
    results: ResultQueue,
    schema: Arc<Mutex<SchemaTree>>,
    block_on_execute: Arc<AtomicBool>,
    execute_notify: Arc<Notify>,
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
        lock(&self.log).cancels.push(self.id);
        self.cancelled.store(true, Ordering::SeqCst);
        self.cancel_notify.notify_waiters();
        Ok(())
    }
}

#[async_trait::async_trait]
impl Connection for FakeConnection {
    async fn execute(&mut self, req: ExecRequest<'_>) -> Result<Vec<StatementResult>, DriverError> {
        lock(&self.log).executes.push(req.sql.to_owned());
        self.execute_notify.notify_waiters();
        if self.block_on_execute.load(Ordering::SeqCst) {
            loop {
                let notified = self.cancel_notify.notified();
                if self.cancelled.load(Ordering::SeqCst) {
                    return Err(DriverError::Cancelled);
                }
                notified.await;
            }
        }
        lock(&self.results)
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

    async fn apply_guard(&mut self, _read_only: bool) -> Result<GuardSupport, DriverError> {
        Ok(GuardSupport::Enforced)
    }

    async fn introspect(&mut self) -> Result<SchemaTree, DriverError> {
        Ok(lock(&self.schema).clone())
    }

    async fn close(self: Box<Self>) -> Result<(), DriverError> {
        lock(&self.log).closes.push(self.id);
        Ok(())
    }
}
