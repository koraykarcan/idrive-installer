use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

const MAX_LOG_ENTRIES: usize = 5000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Info,
    Warn,
    Error,
    Success,
    Debug,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub timestamp: String,
    pub level: LogLevel,
    pub source: String,
    pub message: String,
}

#[derive(Clone)]
pub struct Logger {
    entries: Arc<Mutex<VecDeque<LogEntry>>>,
    file_path: Arc<PathBuf>,
    app: Arc<Mutex<Option<AppHandle>>>,
}

impl Logger {
    pub fn new(log_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&log_dir);
        let stamp = Utc::now().format("%Y%m%d-%H%M%S");
        let file_path = log_dir.join(format!("idrive-installer-{stamp}.log"));
        Self {
            entries: Arc::new(Mutex::new(VecDeque::with_capacity(512))),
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
            message: message.into(),
        };

        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&*self.file_path)
        {
            let lvl = format!("{:?}", entry.level).to_uppercase();
            let _ = writeln!(f, "[{}] [{}] [{}] {}", entry.timestamp, lvl, entry.source, entry.message);
        }

        if let Ok(mut guard) = self.entries.lock() {
            if guard.len() >= MAX_LOG_ENTRIES {
                guard.pop_front();
            }
            guard.push_back(entry.clone());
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
        self.entries
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.entries.lock() {
            g.clear();
        }
    }

    pub fn log_file_path(&self) -> PathBuf {
        (*self.file_path).clone()
    }

    pub fn export_text(&self) -> String {
        let mut out = String::new();
        for e in self.snapshot() {
            let lvl = format!("{:?}", e.level).to_uppercase();
            out.push_str(&format!("[{}] [{}] [{}] {}\n", e.timestamp, lvl, e.source, e.message));
        }
        out
    }
}
