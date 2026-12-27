use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

/// Small rotating log. The launcher must never log the network secret.
pub struct Logger {
    file: Mutex<Option<File>>,
}

impl Logger {
    pub fn new(dir: &Path) -> Self {
        let _ = fs::create_dir_all(dir);
        let path = dir.join("launcher.log");
        if let Ok(meta) = fs::metadata(&path) {
            if meta.len() > 1024 * 1024 {
                let _ = fs::rename(&path, dir.join("launcher.log.1"));
            }
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        Self {
            file: Mutex::new(file),
        }
    }

    pub fn line(&self, level: &str, msg: &str) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if let Ok(mut guard) = self.file.lock() {
            if let Some(f) = guard.as_mut() {
                let _ = writeln!(f, "{stamp} {level} {msg}");
            }
        }
        #[cfg(debug_assertions)]
        eprintln!("{level} {msg}");
    }

    pub fn info(&self, msg: &str) {
        self.line("INFO", msg);
    }
    pub fn warn(&self, msg: &str) {
        self.line("WARN", msg);
    }
    pub fn error(&self, msg: &str) {
        self.line("ERROR", msg);
    }
}
