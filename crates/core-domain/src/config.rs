use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

// AppConfig is the existing IPC input type. Disk loading collects extension fields
// separately so that adding forward compatibility cannot loosen command validation.
fn strict_extensions<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, Value>, D::Error> {
    let fields = BTreeMap::<String, Value>::deserialize(d)?;
    if let Some(key) = fields.keys().next() {
        return Err(serde::de::Error::custom(format!(
            "unknown config field {key}"
        )));
    }
    Ok(fields)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Dark,
    Light,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    ZhCn,
    EnUs,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DisplayPlacement {
    #[default]
    Taskbar,
    DesktopWidget,
    Floating,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TaskbarPosition {
    Left,
    #[default]
    Right,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexConfig {
    #[serde(
        flatten,
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "strict_extensions"
    )]
    pub extra: BTreeMap<String, Value>,
    pub enabled: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntigravityConfig {
    #[serde(
        flatten,
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "strict_extensions"
    )]
    pub extra: BTreeMap<String, Value>,
    pub enabled: bool,
    pub poll_interval_secs: u32,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderSyncConfig {
    #[serde(
        flatten,
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "strict_extensions"
    )]
    pub extra: BTreeMap<String, Value>,
    pub enabled: bool,
    pub sync_dir: Option<String>,
    pub webdav_connection: Option<String>,
    pub device_name: String,
    pub group_id: String,
    pub sync_credits: bool,
}
impl Default for FolderSyncConfig {
    fn default() -> Self {
        Self {
            extra: BTreeMap::new(),
            enabled: false,
            sync_dir: None,
            webdav_connection: None,
            device_name: String::new(),
            group_id: "default".into(),
            sync_credits: true,
        }
    }
}
impl FolderSyncConfig {
    pub fn sanitized(mut self) -> Self {
        self.sync_dir = self
            .sync_dir
            .map(|s| s.trim().chars().take(512).collect::<String>())
            .filter(|s| !s.is_empty());
        self.device_name = self
            .device_name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(48)
            .collect();
        let cleaned_group: String = self
            .group_id
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .take(48)
            .collect();
        self.group_id = if cleaned_group.is_empty() {
            "default".into()
        } else {
            cleaned_group
        };
        if self.sync_dir.is_none() {
            self.enabled = false;
        }
        self
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    #[serde(
        flatten,
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "strict_extensions"
    )]
    pub extra: BTreeMap<String, Value>,
    pub theme: Theme,
    pub language: Language,
    pub display_placement: DisplayPlacement,
    pub taskbar_position: TaskbarPosition,
    pub overlay_opacity_pct: u32,
    pub always_on_top: bool,
    pub click_through: bool,
    pub start_on_login: bool,
    pub auto_update: bool,
    pub refresh_pricing_on_startup: bool,
    pub codex: CodexConfig,
    pub antigravity: AntigravityConfig,
    pub folder_sync: FolderSyncConfig,
    pub low_quota_threshold_pct: u32,
    pub cooldown_minutes: u32,
}
impl Default for AppConfig {
    fn default() -> Self {
        Self {
            extra: BTreeMap::new(),
            theme: Theme::Light,
            language: Language::ZhCn,
            display_placement: DisplayPlacement::Taskbar,
            taskbar_position: TaskbarPosition::Right,
            overlay_opacity_pct: 90,
            always_on_top: true,
            click_through: false,
            start_on_login: false,
            auto_update: false,
            refresh_pricing_on_startup: false,
            codex: CodexConfig {
                enabled: true,
                extra: BTreeMap::new(),
            },
            antigravity: AntigravityConfig {
                extra: BTreeMap::new(),
                enabled: true,
                poll_interval_secs: 90,
            },
            folder_sync: FolderSyncConfig::default(),
            low_quota_threshold_pct: 10,
            cooldown_minutes: 60,
        }
    }
}
impl AppConfig {
    pub fn copy_extensions_from(&mut self, source: &Self) {
        self.extra.clone_from(&source.extra);
        self.codex.extra.clone_from(&source.codex.extra);
        self.antigravity.extra.clone_from(&source.antigravity.extra);
        self.folder_sync.extra.clone_from(&source.folder_sync.extra);
    }

    pub fn sanitized(mut self) -> Self {
        self.overlay_opacity_pct = self.overlay_opacity_pct.clamp(30, 100);
        self.antigravity.poll_interval_secs = self.antigravity.poll_interval_secs.clamp(60, 300);
        self.folder_sync = self.folder_sync.sanitized();
        self.low_quota_threshold_pct = self.low_quota_threshold_pct.min(100);
        self.cooldown_minutes = self.cooldown_minutes.clamp(1, 1440);
        self
    }
}

#[cfg(test)]
#[test]
fn default_theme_is_light() {
    assert_eq!(AppConfig::default().theme, Theme::Light);
}
