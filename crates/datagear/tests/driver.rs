use std::sync::Arc;

use datagear::{
    Canceller, Classified, ConnectConfig, Connection, Credentials, Dialect, Driver, DriverError,
    ExecOpts, ExecRequest, GuardSupport, Parameterized, SchemaTree, StatementResult, TemplateError,
    Value,
};
use secrecy::SecretString;

struct NullDialect;
impl Dialect for NullDialect {
    fn id(&self) -> &'static str {
        "null"
    }
    fn classify(&self, _: &str) -> Vec<Classified> {
        Vec::new()
    }
    fn parameterize(&self, s: &str) -> Result<Parameterized, TemplateError> {
        Ok(Parameterized {
            sql: s.to_owned(),
            params: Vec::new(),
        })
    }
}

struct NullCanceller;
#[async_trait::async_trait]
impl Canceller for NullCanceller {
    async fn cancel(&self) -> Result<(), DriverError> {
        Ok(())
    }
}

struct NullConnection;
#[async_trait::async_trait]
impl Connection for NullConnection {
    async fn execute(&mut self, _: ExecRequest<'_>) -> Result<Vec<StatementResult>, DriverError> {
        Ok(Vec::new())
    }
    fn canceller(&self) -> Arc<dyn Canceller> {
        Arc::new(NullCanceller)
    }
    async fn apply_guard(&mut self, _: bool) -> Result<GuardSupport, DriverError> {
        Ok(GuardSupport::Unsupported)
    }
    async fn introspect(&mut self) -> Result<SchemaTree, DriverError> {
        Ok(SchemaTree {
            schemas: Vec::new(),
        })
    }
    async fn close(self: Box<Self>) -> Result<(), DriverError> {
        Ok(())
    }
}

struct NullDriver;
#[async_trait::async_trait]
impl Driver for NullDriver {
    fn id(&self) -> &'static str {
        "null"
    }
    fn dialect(&self) -> Arc<dyn Dialect> {
        Arc::new(NullDialect)
    }
    fn default_port(&self) -> u16 {
        0
    }
    async fn connect(
        &self,
        _: &ConnectConfig,
        _: &Credentials,
    ) -> Result<Box<dyn Connection>, DriverError> {
        Ok(Box::new(NullConnection))
    }
}

fn assert_object_safe(_: &dyn Driver, _: &dyn Connection, _: &dyn Canceller) {}

#[test]
fn traits_are_object_safe() {
    let driver: Arc<dyn Driver> = Arc::new(NullDriver);
    assert_object_safe(driver.as_ref(), &NullConnection, &NullCanceller);
    assert_eq!((driver.id(), driver.dialect().id()), ("null", "null"));
}

#[test]
fn credentials_debug_redacts() {
    let creds = Credentials {
        password: Some(SecretString::from("hunter2")),
    };
    let dbg = format!("{creds:?}");
    assert!(!dbg.contains("hunter2"), "{dbg}");
}

#[test]
fn value_display() {
    let chk = |v: Value, want: &str| assert_eq!(v.to_string(), want);
    let other = |t: Option<&str>| Value::Other {
        type_name: "point".into(),
        text: t.map(str::to_owned),
    };
    chk(Value::Null, "NULL");
    chk(Value::Bool(true), "true");
    chk(Value::Bool(false), "false");
    chk(Value::Int(-42), "-42");
    chk(Value::Float(1.5), "1.5");
    chk(Value::Text("hello".into()), "hello");
    chk(Value::Bytes(vec![0xde, 0xad]), "\\xdead");
    chk(other(None), "<point>");
    chk(other(Some("(1,2)")), "(1,2)");
}

#[test]
fn exec_opts_default_cap() {
    assert_eq!(ExecOpts::default().max_rows, 10_000);
}

#[test]
fn driver_error_display() {
    let chk = |e: DriverError, want: &str| assert_eq!(e.to_string(), want);
    let db = |c: Option<&str>, m: &str| DriverError::Database {
        code: c.map(str::to_owned),
        message: m.into(),
    };
    chk(DriverError::Connect("x".into()), "connection failed: x");
    chk(DriverError::Tls("x".into()), "TLS error: x");
    chk(DriverError::Auth("x".into()), "authentication failed: x");
    chk(db(Some("42P01"), "no table"), "no table (SQLSTATE 42P01)");
    chk(db(None, "syntax error"), "syntax error");
    chk(DriverError::Cancelled, "query cancelled");
    chk(DriverError::Unsupported("x".into()), "not supported: x");
    chk(DriverError::Io("x".into()), "I/O error: x");
}

#[cfg(feature = "serde")]
#[test]
fn tls_mode_toml_names() {
    #[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
    struct Wrap {
        tls: datagear::TlsMode,
    }

    for (name, want) in [
        ("verify-full", datagear::TlsMode::VerifyFull),
        ("verify-ca", datagear::TlsMode::VerifyCa),
        (
            "insecure-skip-verify",
            datagear::TlsMode::InsecureSkipVerify,
        ),
        ("disabled", datagear::TlsMode::Disabled),
    ] {
        let parsed: Wrap = toml::from_str(&format!("tls = \"{name}\"")).unwrap();
        assert_eq!(parsed.tls, want);
        let s = toml::to_string(&Wrap { tls: want }).unwrap();
        assert_eq!(s.trim(), format!("tls = \"{name}\""));
    }
}
