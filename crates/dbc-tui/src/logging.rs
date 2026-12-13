//! File-backed `tracing` setup shared by `dbc` and `datascout`.

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use tracing::level_filters::LevelFilter;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::writer::MakeWriter;

const LOG_FILE_NAME: &str = "dbc.log";
const LOG_ENV_VAR: &str = "DBC_LOG";

/// Guard holding the open log file and flushing buffered writes on [`Drop`].
pub struct LogGuard {
    file: Arc<Mutex<File>>,
}

impl fmt::Debug for LogGuard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LogGuard").finish_non_exhaustive()
    }
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        let _ = self
            .file
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .flush();
    }
}

#[derive(Clone)]
struct SharedLogWriter(Arc<Mutex<File>>);

impl Write for SharedLogWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .flush()
    }
}

impl<'a> MakeWriter<'a> for SharedLogWriter {
    type Writer = Self;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Returns the default log directory (`state_dir`, falling back to `data_local_dir`).
#[must_use]
pub fn default_log_dir() -> Option<PathBuf> {
    let dirs = datapack::paths::project_dirs()?;
    Some(
        dirs.state_dir()
            .map_or_else(|| dirs.data_local_dir().to_path_buf(), Path::to_path_buf),
    )
}

/// Initializes file-only `tracing` output at `<dir>/dbc.log` (never writing to
/// the terminal), filtered by `DBC_LOG` (defaulting to `info`).
///
/// # Errors
///
/// Returns an error if `dir` cannot be created or `<dir>/dbc.log` cannot be
/// opened for appending.
pub fn init_logging(dir: &Path) -> color_eyre::Result<LogGuard> {
    std::fs::create_dir_all(dir)?;
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(LOG_FILE_NAME))?;
    let shared = Arc::new(Mutex::new(file));

    let filter = EnvFilter::builder()
        .with_default_directive(LevelFilter::INFO.into())
        .with_env_var(LOG_ENV_VAR)
        .from_env_lossy();

    let _ = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_env_filter(filter)
        .with_writer(SharedLogWriter(Arc::clone(&shared)))
        .try_init();

    Ok(LogGuard { file: shared })
}
