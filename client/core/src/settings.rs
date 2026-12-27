//! Local settings and paths. No server credentials are stored here.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub game_path: Option<String>,
    pub auto_connect: bool,
    pub broadcast_relay: bool,
    /// "host", "join" or empty. Purely a UI hint; Blur decides the real role.
    pub last_mode: String,
    pub window_size: Option<[f32; 2]>,
    pub onboarded: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            game_path: None,
            auto_connect: true,
            broadcast_relay: true,
            last_mode: String::new(),
            window_size: None,
            onboarded: false,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        fs::write(&tmp, body)?;
        fs::rename(&tmp, path)
    }
}

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub log_dir: PathBuf,
    pub settings_file: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Self {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("USERPROFILE")
                    .map(PathBuf::from)
                    .map(|p| p.join("AppData").join("Local"))
            })
            .unwrap_or_else(|| PathBuf::from("."));
        Self::from_base(base.join("BlurOnline"))
    }

    pub fn from_base(data_dir: PathBuf) -> Self {
        Self {
            runtime_dir: data_dir.join("runtime"),
            log_dir: data_dir.join("logs"),
            settings_file: data_dir.join("settings.json"),
            data_dir,
        }
    }

    pub fn ensure(&self) -> io::Result<()> {
        fs::create_dir_all(&self.data_dir)?;
        fs::create_dir_all(&self.log_dir)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("bluronline-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let paths = AppPaths::from_base(dir.clone());
        paths.ensure().unwrap();
        let mut s = Settings::load(&paths.settings_file);
        assert!(s.auto_connect);
        assert!(s.game_path.is_none());
        s.game_path = Some(r"C:\Games\Blur\Blur.exe".into());
        s.broadcast_relay = false;
        s.save(&paths.settings_file).unwrap();
        let loaded = Settings::load(&paths.settings_file);
        assert_eq!(loaded.game_path.as_deref(), Some(r"C:\Games\Blur\Blur.exe"));
        assert!(!loaded.broadcast_relay);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_settings_fall_back_to_defaults() {
        let dir = std::env::temp_dir().join(format!("bluronline-corrupt-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("settings.json");
        fs::write(&file, "{not json").unwrap();
        let s = Settings::load(&file);
        assert!(s.auto_connect);
        let _ = fs::remove_dir_all(&dir);
    }
}
