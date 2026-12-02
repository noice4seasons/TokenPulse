use serde::{Deserialize, Serialize};
use std::{
    collections::hash_map::RandomState,
    env, fs,
    hash::{BuildHasher, Hasher},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use tokenpulse_core_domain::config::{AppConfig, DisplayPlacement};

const CURRENT_CONFIG_SCHEMA: u32 = 2;

fn generate_device_id() -> String {
    let mut parts = [0u64; 2];
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    for (idx, slot) in parts.iter_mut().enumerate() {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(now);
        hasher.write_u32(std::process::id());
        hasher.write_usize(idx);
        *slot = hasher.finish();
    }
    format!("dev-{:016x}{:016x}", parts[0], parts[1])
}

pub fn default_device_name() -> String {
    env::var("COMPUTERNAME")
        .ok()
        .map(|s| {
            s.trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(32)
                .collect::<String>()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "My PC".into())
}

fn is_valid_device_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub struct AppPaths {
    #[allow(dead_code)]
    pub data_dir: PathBuf,
    pub config_path: PathBuf,
    pub project_notes_path: PathBuf,
    pub db_path: PathBuf,
    pub webview_udf_dir: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Result<Self, String> {
        let base = env::var_os("LOCALAPPDATA")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or("LOCALAPPDATA must be a nonempty absolute path")?;
        Self::in_directory(base.join("TokenPulse"))
    }
    pub fn in_directory(data_dir: PathBuf) -> Result<Self, String> {
        let webview_udf_dir = data_dir.join("webview2");
        fs::create_dir_all(&webview_udf_dir).map_err(|e| e.to_string())?;
        Ok(Self {
            config_path: data_dir.join("config.json"),
            project_notes_path: data_dir.join("project-notes.json"),
            db_path: data_dir.join("usage.db"),
            data_dir,
            webview_udf_dir,
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedState {
    pub config: AppConfig,
    pub overlay_visible: bool,
    pub overlay_compact: bool,
    pub overlay_pos: Option<(i32, i32)>,
    pub taskbar_offset_x: Option<i32>,
    pub config_schema_version: u32,
    pub device_id: String,
    pub sync_generation: u64,
    pub sync_seq: u64,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            config: AppConfig::default(),
            overlay_visible: true,
            overlay_compact: true,
            overlay_pos: None,
            taskbar_offset_x: None,
            config_schema_version: CURRENT_CONFIG_SCHEMA,
            device_id: String::new(),
            sync_generation: 1,
            sync_seq: 0,
        }
    }
}

pub fn load_state(path: &Path) -> PersistedState {
    let raw = fs::read(path).ok();
    let existed = raw.is_some();
    let mut state: PersistedState = raw
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();
    let mut dirty = false;
    if existed && state.config_schema_version < CURRENT_CONFIG_SCHEMA {
        // V1.0 defaulted offline Antigravity to false with no UI switch and had only Floating mode.
        state.config.antigravity.enabled = true;
        state.config.display_placement = DisplayPlacement::Taskbar;
        state.config_schema_version = CURRENT_CONFIG_SCHEMA;
        dirty = true;
    } else {
        state.config_schema_version = CURRENT_CONFIG_SCHEMA;
    }
    if !is_valid_device_id(&state.device_id) {
        state.device_id = generate_device_id();
        dirty = true;
    }
    if state.sync_generation == 0 {
        state.sync_generation = 1;
        dirty = true;
    }
    if state.config.folder_sync.device_name.trim().is_empty() {
        state.config.folder_sync.device_name = default_device_name();
        dirty = true;
    }
    state.config = state.config.sanitized();
    if dirty {
        let _ = save_state(path, &state);
    }
    state
}

// std::fs::rename on Windows uses MoveFileExW with MOVEFILE_REPLACE_EXISTING.
// Keep both names on the same volume, close the flushed file before replacing,
// and never unlink the destination, even when another process has it open.
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let suffix = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
    {
        "part"
    } else {
        "tmp"
    };
    let (temp, mut file) = loop {
        let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".tokenpulse-{}-{seq}.{suffix}", std::process::id()));
        match fs::File::create_new(&candidate) {
            Ok(file) => break (candidate, file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let flushed = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = flushed.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub fn save_state(path: &Path, state: &PersistedState) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(state).map_err(|e| e.to_string())?;
    atomic_write(path, &bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schema_two_without_sticky_settings_keeps_user_preferences() {
        let saved: PersistedState = serde_json::from_str(r#"{"config_schema_version":2,"config":{"theme":"Light","overlay_opacity_pct":65},"overlay_visible":false}"#).unwrap();
        assert_eq!(saved.config_schema_version, CURRENT_CONFIG_SCHEMA);
        assert_eq!(saved.config.theme, tokenpulse_core_domain::config::Theme::Light);
        assert_eq!(saved.config.overlay_opacity_pct,65);
        assert!(!saved.overlay_visible);
        assert_eq!(saved.config.sticky_note, Default::default());
    }
}
