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

/// The sections the user wants to see.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Show {
    pub claude: bool,
    pub chatgpt: bool,
    pub codex: bool,
}

impl Show {
    /// ChatGPT and Codex share one source, which is read while either is shown.
    pub fn openai(self) -> bool {
        self.chatgpt || self.codex
    }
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
    /// Missing in settings from before 1.3, where `codex` stood for both.
    pub chatgpt: Option<bool>,
    pub codex: bool,
    /// Top-left corner in physical screen pixels.
    pub position: Option<(i32, i32)>,
    pub alerted: BTreeMap<String, Alerted>,
    /// Codex has one effort for all models, so the one last used with each is kept here.
    pub codex_efforts: BTreeMap<String, String>,
    pub last_anthropic: Option<Provider>,
    pub last_openai: Option<Provider>,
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
            chatgpt: None,
            codex: true,
            position: None,
            alerted: BTreeMap::new(),
            codex_efforts: BTreeMap::new(),
            last_anthropic: None,
            last_openai: None,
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
    pub fn show(&self) -> Show {
        Show {
            claude: self.claude,
            chatgpt: self.chatgpt.unwrap_or(self.codex),
            codex: self.codex,
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_of_older_versions_are_kept() {
        let read = |s: &str| serde_json::from_str::<Settings>(s).unwrap();
        // Version 1.2 wrote fields that no longer exist.
        let old = read(
            r#"{"size":"Large","appearance":"Dark","position":[2657,750],"codex":false,"nvidia":true,
                "favourites":["a/b"],"last_nvidia":{"status":"NoKey","caps":[{"label":"Daily","max":1,"at":1}]}}"#,
        );
        assert_eq!((old.size, old.appearance), (Size::Large, Appearance::Dark));
        assert_eq!(old.position, Some((2657, 750)));
        assert!(!serde_json::to_string(&old).unwrap().contains("nvidia"));
        assert!(
            old.show().claude && !old.show().openai(),
            "codex stood for both"
        );
        let new = read(r#"{"chatgpt":true,"codex":false}"#).show();
        assert!(new.chatgpt && !new.codex && new.openai());
    }
}
