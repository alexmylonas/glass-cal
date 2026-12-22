use std::fs;
use std::path::PathBuf;

use jiff::ZonedDateTime;
use serde::{Deserialize, Serialize};

use crate::calendar::WeekStart;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopBarTitle {
    None,
    Date,
    DateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub show_icon: bool,
    pub title: TopBarTitle,
    pub week_start: WeekStart,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            show_icon: true,
            title: TopBarTitle::None,
            week_start: WeekStart::Monday,
        }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        let home = std::env::var_os("HOME")?;
        #[cfg(target_os = "macos")]
        let base = PathBuf::from(home).join("Library/Application Support/glasscal");
        #[cfg(not(target_os = "macos"))]
        let base = PathBuf::from(home).join(".config/glasscal");
        Some(base.join("config.toml"))
    }

    pub fn exists() -> bool {
        Self::path().is_some_and(|p| p.exists())
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(contents) = fs::read_to_string(path) else {
            return Self::default();
        };
        let mut config: Self = toml::from_str(&contents).unwrap_or_default();
        config.ensure_visible();
        config
    }

    pub fn save(&self) {
        let Some(path) = Self::path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(serialized) = toml::to_string_pretty(self) {
            let _ = fs::write(path, serialized);
        }
    }

    /// Prevent hiding both the icon and the title at the same time.
    pub fn ensure_visible(&mut self) {
        if !self.show_icon && self.title == TopBarTitle::None {
            self.title = TopBarTitle::Date;
        }
    }

    pub fn format_title(&self, now: &ZonedDateTime) -> Option<String> {
        match self.title {
            TopBarTitle::None => None,
            TopBarTitle::Date => Some(now.strftime("%a %b %d").to_string()),
            TopBarTitle::DateTime => Some(now.strftime("%a %b %d  %H:%M").to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_toml() {
        let cfg = Config {
            show_icon: true,
            title: TopBarTitle::DateTime,
            week_start: WeekStart::Sunday,
        };
        let s = toml::to_string_pretty(&cfg).unwrap();
        let parsed: Config = toml::from_str(&s).unwrap();
        assert_eq!(cfg, parsed);
    }

    #[test]
    fn ensure_visible_fallback() {
        let mut cfg = Config {
            show_icon: false,
            title: TopBarTitle::None,
            week_start: WeekStart::Monday,
        };
        cfg.ensure_visible();
        assert_eq!(cfg.title, TopBarTitle::Date);
    }
}
