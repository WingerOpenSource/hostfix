use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::paths::write_atomic;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub zapret_dir: Option<PathBuf>,
}

impl AppConfig {
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(path)
            .map_err(|e| format!("Cannot read settings '{}': {e}", path.display()))?;
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        serde_json::from_str(&text)
            .map_err(|e| format!("Settings file '{}' is corrupted: {e}", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Cannot serialize settings: {e}"))?;
        write_atomic(path, format!("{json}\n").as_bytes())
            .map_err(|e| format!("Cannot save settings '{}': {e}", path.display()))
    }
}

/// State of the currently active list installation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstallState {
    pub schema: u32,
    pub target_dir: PathBuf,
    pub lists_dir: PathBuf,
    pub installed_at: String,
    /// File names (relative to the lists folder) that HostFix wrote there.
    #[serde(default)]
    pub installed_files: Vec<String>,
    /// True when HostFix had to create the lists folder during installation.
    #[serde(default)]
    pub created_lists_dir: bool,
}

impl InstallState {
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        if !path.exists() {
            return Ok(None);
        }
        let text = fs::read_to_string(path)
            .map_err(|e| format!("Cannot read installation state '{}': {e}", path.display()))?;
        let state: Self = serde_json::from_str(&text).map_err(|e| {
            format!(
                "Installation state '{}' is corrupted: {e}. Restore the backup manually or delete state.json.",
                path.display()
            )
        })?;
        Ok(Some(state))
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Cannot serialize installation state: {e}"))?;
        write_atomic(path, format!("{json}\n").as_bytes())
            .map_err(|e| format!("Cannot save installation state '{}': {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        assert!(AppConfig::load(&path).unwrap().zapret_dir.is_none());

        let config = AppConfig {
            zapret_dir: Some(PathBuf::from(r"C:\zapret")),
        };
        config.save(&path).unwrap();
        let loaded = AppConfig::load(&path).unwrap();
        assert_eq!(loaded.zapret_dir, config.zapret_dir);
    }

    #[test]
    fn state_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        assert!(InstallState::load(&path).unwrap().is_none());

        let state = InstallState {
            schema: 1,
            target_dir: PathBuf::from(r"C:\zapret"),
            lists_dir: PathBuf::from(r"C:\zapret\lists"),
            installed_at: "2026-01-02 12:00:00".to_string(),
            installed_files: vec!["list-general.txt".to_string()],
            created_lists_dir: false,
        };
        state.save(&path).unwrap();
        assert_eq!(InstallState::load(&path).unwrap().unwrap(), state);
    }
}
