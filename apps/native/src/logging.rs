//! A tiny file logger for the engine's and the screens' diagnostics, enabled by `CUCICODE_NATIVE_LOG=<path>`.

use std::fs::OpenOptions;
use std::io::Write;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use log::{LevelFilter, Log, Metadata, Record};

/// The environment variable that names the log file.
pub const LOG_FILE_VARIABLE: &str = "CUCICODE_NATIVE_LOG";

struct FileLogger {
    file: Mutex<Option<std::fs::File>>,
}

static LOGGER: FileLogger = FileLogger { file: Mutex::new(None) };

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= LevelFilter::Debug
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |elapsed| elapsed.as_secs_f64());
        if let Ok(mut guard) = self.file.lock() {
            if let Some(file) = guard.as_mut() {
                let _ = writeln!(file, "{seconds:.3} {} {}: {}", record.level(), record.target(), record.args());
            }
        }
    }

    fn flush(&self) {
        if let Ok(mut guard) = self.file.lock() {
            if let Some(file) = guard.as_mut() {
                let _ = file.flush();
            }
        }
    }
}

/// Starts logging to the file named by `CUCICODE_NATIVE_LOG`; does nothing when the variable is unset.
pub fn init_from_environment() {
    let Some(path) = std::env::var_os(LOG_FILE_VARIABLE) else {
        return;
    };
    let Ok(file) = OpenOptions::new().create(true).append(true).open(path) else {
        return;
    };
    if let Ok(mut guard) = LOGGER.file.lock() {
        *guard = Some(file);
    }
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(LevelFilter::Debug);
    }
}
