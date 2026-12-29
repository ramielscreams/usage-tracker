//! User settings and the last verified values. Written only when something changes, never on a timer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::Provider;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Size {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Appearance {
    #[default]
    Auto,
    Light,
    Dark,
}

/// Highest notification already shown for one allowance window.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Alerted {
    pub resets_at: i64,
    pub level: u8,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub size: Size,
    pub appearance: Appearance,
    pub topmost: bool,
    pub locked: bool,
    pub click_through: bool,
    pub notifications: bool,
    pub claude: bool,
    pub codex: bool,
    pub nvidia: bool,
    /// Ids of NVIDIA models marked in the model list.
    pub favourites: Vec<String>,
    /// Top-left corner in physical screen pixels.
    pub position: Option<(i32, i32)>,
    pub alerted: BTreeMap<String, Alerted>,
    pub last_anthropic: Option<Provider>,
    pub last_openai: Option<Provider>,
    pub last_nvidia: Option<Provider>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            size: Size::Medium,
            appearance: Appearance::Auto,
            topmost: false,
            locked: false,
            click_through: false,
            notifications: false,
            claude: true,
            codex: true,
            nvidia: true,
            favourites: vec![],
            position: None,
            alerted: BTreeMap::new(),
            last_anthropic: None,
            last_openai: None,
            last_nvidia: None,
        }
    }
}

pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("USAGE_WIDGET_DATA") {
        return d.into();
    }
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("UsageWidget")
}

fn file() -> PathBuf {
    data_dir().join("settings.json")
}

impl Settings {
    /// A missing or damaged file means defaults; the widget must always start.
    pub fn load() -> Self {
        std::fs::read(file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) {
        if std::fs::create_dir_all(data_dir()).is_ok()
            && let Ok(b) = serde_json::to_vec_pretty(self)
        {
            let _ = write_atomic(&file(), &b);
        }
    }
}

/// Replace a file so that a crash leaves either the old or the new version.
pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}
