use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fmt::Write as FmtWrite;
use std::fs::{self, File, OpenOptions};
use std::io::Write as IoWrite;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

const MAX_LOG_ENTRIES: usize = 5000;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Info,
    Warn,
    Error,
    Success,
}

impl LogLevel {
    fn as_upper_str(self) -> &'static str {
        match self {
            LogLevel::Info => "INFO",
            LogLevel::Warn => "WARN",
            LogLevel::Error => "ERROR",
            LogLevel::Success => "SUCCESS",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub timestamp: String,
    pub level: LogLevel,
    pub source: String,
    pub message: String,
}

/// Output of a head unit can hold control characters, which a terminal would obey when it shows the log file.
fn printable(message: &str) -> String {
    let mut text = String::with_capacity(message.len());
    for c in message.chars() {
        match c {
            '\n' | '\t' => text.push(c),
            c if c.is_control() => text.extend(c.escape_default()),
            c => text.push(c),
        }
    }
    text
}

struct LoggerInner {
    entries: VecDeque<LogEntry>,
    file: Option<File>,
}

#[derive(Clone)]
pub struct Logger {
    inner: Arc<Mutex<LoggerInner>>,
    file_path: Arc<PathBuf>,
    app: Arc<Mutex<Option<AppHandle>>>,
}

impl Logger {
    pub fn new(log_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&log_dir);
        let stamp = Utc::now().format("%Y%m%d-%H%M%S");
        let file_path = log_dir.join(format!("idrive-installer-{stamp}.log"));
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file_path)
            .ok();
        Self {
            inner: Arc::new(Mutex::new(LoggerInner {
                entries: VecDeque::with_capacity(512),
                file,
            })),
            file_path: Arc::new(file_path),
            app: Arc::new(Mutex::new(None)),
        }
    }

    pub fn attach_app(&self, handle: AppHandle) {
        if let Ok(mut guard) = self.app.lock() {
            *guard = Some(handle);
        }
    }

    pub fn log(&self, level: LogLevel, source: &str, message: impl Into<String>) {
        let entry = LogEntry {
            timestamp: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            level,
            source: source.to_string(),
            message: printable(&message.into()),
        };

        if let Ok(mut guard) = self.inner.lock() {
            if let Some(f) = guard.file.as_mut() {
                let _ = writeln!(
                    f,
                    "[{}] [{}] [{}] {}",
                    entry.timestamp,
                    entry.level.as_upper_str(),
                    entry.source,
                    entry.message
                );
            }
            if guard.entries.len() >= MAX_LOG_ENTRIES {
                guard.entries.pop_front();
            }
            guard.entries.push_back(entry.clone());
        }

        if let Ok(guard) = self.app.lock() {
            if let Some(handle) = guard.as_ref() {
                let _ = handle.emit("log-entry", &entry);
            }
        }
    }

    pub fn info(&self, source: &str, msg: impl Into<String>) {
        self.log(LogLevel::Info, source, msg);
    }

    pub fn warn(&self, source: &str, msg: impl Into<String>) {
        self.log(LogLevel::Warn, source, msg);
    }

    pub fn error(&self, source: &str, msg: impl Into<String>) {
        self.log(LogLevel::Error, source, msg);
    }

    pub fn success(&self, source: &str, msg: impl Into<String>) {
        self.log(LogLevel::Success, source, msg);
    }

    pub fn snapshot(&self) -> Vec<LogEntry> {
        self.inner
            .lock()
            .map(|g| g.entries.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.inner.lock() {
            g.entries.clear();
        }
    }

    pub fn log_file_path(&self) -> PathBuf {
        (*self.file_path).clone()
    }

    pub fn export_text(&self) -> String {
        let Ok(guard) = self.inner.lock() else {
            return String::new();
        };
        let mut out = String::with_capacity(guard.entries.len().saturating_mul(96));
        for e in &guard.entries {
            let _ = writeln!(
                out,
                "[{}] [{}] [{}] {}",
                e.timestamp,
                e.level.as_upper_str(),
                e.source,
                e.message
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_characters_do_not_reach_the_log() {
        let dir = std::env::temp_dir().join(format!("idi-logger-{}", std::process::id()));
        let logger = Logger::new(dir.clone());
        logger.info("test", "a\x1b[2Jb\rc\u{9b}31m\0\ttab\nline \u{e7}");
        let clean = "a\\u{1b}[2Jb\\rc\\u{9b}31m\\u{0}\ttab\nline \u{e7}";
        assert_eq!(logger.snapshot()[0].message, clean);
        let file = std::fs::read_to_string(logger.log_file_path()).unwrap();
        assert!(file.ends_with(&format!("[INFO] [test] {clean}\n")), "{file:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
