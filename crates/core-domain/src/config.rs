use serde::{Deserialize, Serialize};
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
#[serde(deny_unknown_fields)]
pub struct CodexConfig {
    pub enabled: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AntigravityConfig {
    pub enabled: bool,
    pub poll_interval_secs: u32,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FolderSyncConfig {
    pub enabled: bool,
    pub sync_dir: Option<String>,
    pub device_name: String,
    pub group_id: String,
    pub sync_credits: bool,
}
impl Default for FolderSyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            sync_dir: None,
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
#[serde(default, deny_unknown_fields)]
pub struct AppConfig {
    #[serde(default)]
    pub sticky_note: StickyNoteConfig,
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
            sticky_note: StickyNoteConfig::default(),
            theme: Theme::Dark,
            language: Language::ZhCn,
            display_placement: DisplayPlacement::Taskbar,
            taskbar_position: TaskbarPosition::Right,
            overlay_opacity_pct: 90,
            always_on_top: true,
            click_through: false,
            start_on_login: false,
            auto_update: false,
            refresh_pricing_on_startup: false,
            codex: CodexConfig { enabled: true },
            antigravity: AntigravityConfig {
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
    pub fn sanitized(mut self) -> Self {
        self.sticky_note.opacity = if self.sticky_note.opacity.is_finite() {
            self.sticky_note.opacity.clamp(0.45, 1.)
        } else {
            0.90
        };
        self.sticky_note.offset_dip_x = self.sticky_note.offset_dip_x.filter(|x| x.is_finite());
        self.sticky_note.offset_dip_y = self.sticky_note.offset_dip_y.filter(|y| y.is_finite());
        self.overlay_opacity_pct = self.overlay_opacity_pct.clamp(30, 100);
        self.antigravity.poll_interval_secs = self.antigravity.poll_interval_secs.clamp(60, 300);
        self.folder_sync = self.folder_sync.sanitized();
        self.low_quota_threshold_pct = self.low_quota_threshold_pct.min(100);
        self.cooldown_minutes = self.cooldown_minutes.clamp(1, 1440);
        self
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StickyZOrder {
    #[default]
    DesktopBottom,
    AlwaysOnTop,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StickyNoteConfig {
    pub enabled: bool,
    pub z_order: StickyZOrder,
    pub collapsed: bool,
    pub opacity: f32,
    pub monitor_id: Option<String>,
    pub offset_dip_x: Option<f32>,
    pub offset_dip_y: Option<f32>,
    pub fallback_px_x: Option<i32>,
    pub fallback_px_y: Option<i32>,
}
impl Default for StickyNoteConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            z_order: StickyZOrder::DesktopBottom,
            collapsed: false,
            opacity: 0.90,
            monitor_id: None,
            offset_dip_x: None,
            offset_dip_y: None,
            fallback_px_x: None,
            fallback_px_y: None,
        }
    }
}
impl PartialEq for StickyNoteConfig {
    fn eq(&self, other: &Self) -> bool {
        fn bits(x: f32) -> u32 {
            if x == 0.0 {
                0
            } else if x.is_nan() {
                f32::NAN.to_bits()
            } else {
                x.to_bits()
            }
        }
        self.enabled == other.enabled
            && self.z_order == other.z_order
            && self.collapsed == other.collapsed
            && bits(self.opacity) == bits(other.opacity)
            && self.monitor_id == other.monitor_id
            && self.offset_dip_x.map(bits) == other.offset_dip_x.map(bits)
            && self.offset_dip_y.map(bits) == other.offset_dip_y.map(bits)
            && self.fallback_px_x == other.fallback_px_x
            && self.fallback_px_y == other.fallback_px_y
    }
}
impl Eq for StickyNoteConfig {}
