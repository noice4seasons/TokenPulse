use serde::{Deserialize, Serialize};
use std::{
    collections::{hash_map::RandomState, BTreeMap},
    env, fs,
    hash::{BuildHasher, Hasher},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use tokenpulse_core_domain::config::AppConfig;

const CURRENT_CONFIG_SCHEMA: u32 = 3;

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

pub(crate) use tokenpulse_core_domain::sync::is_valid_device_id;

pub struct AppPaths {
    #[allow(dead_code)]
    pub data_dir: PathBuf,
    pub config_path: PathBuf,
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
        let data_dir = base.join("TokenPulse");
        let webview_udf_dir = data_dir.join("webview2");
        fs::create_dir_all(&webview_udf_dir).map_err(|e| e.to_string())?;
        Ok(Self {
            config_path: data_dir.join("config.json"),
            db_path: data_dir.join("usage.db"),
            data_dir,
            webview_udf_dir,
        })
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedState {
    #[serde(flatten, default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
    #[serde(skip)]
    pub recovery_notice: Option<String>,
    #[serde(skip)]
    pub publish_paused: bool,
    #[serde(skip)]
    pub config_write_blocked: bool,
    pub config: AppConfig,
    pub overlay_visible: bool,
    pub taskbar_offset_x: Option<i32>,
    pub config_schema_version: u32,
    pub device_id: String,
    pub sync_generation: u64,
    pub sync_seq: u64,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            extra: Default::default(),
            recovery_notice: None,
            config_write_blocked: false,
            publish_paused: false,
            config: AppConfig::default(),
            overlay_visible: true,
            taskbar_offset_x: None,
            config_schema_version: CURRENT_CONFIG_SCHEMA,
            device_id: String::new(),
            sync_generation: 1,
            sync_seq: 0,
        }
    }
}

type Object = serde_json::Map<String, serde_json::Value>;

fn read_field<T: serde::de::DeserializeOwned>(
    object: &mut Object,
    key: &str,
    field: &mut T,
    problems: &mut Vec<String>,
    prefix: &str,
) {
    if let Some(value) = object.remove(key) {
        match serde_json::from_value(value) {
            Ok(parsed) => *field = parsed,
            Err(error) => problems.push(format!("{prefix}{key}: {error}")),
        }
    }
}

macro_rules! read_fields {
    ($object:expr, $target:expr, $errors:expr, $prefix:expr, $($key:ident),+) => {
        $(read_field($object, stringify!($key), &mut $target.$key, $errors, $prefix);)+
    };
}

fn read_block(object: &mut Object, key: &str, problems: &mut Vec<String>, prefix: &str) -> Object {
    match object.remove(key) {
        Some(serde_json::Value::Object(block)) => block,
        Some(_) => {
            problems.push(format!("{prefix}{key}: expected an object"));
            Object::new()
        }
        None => Object::new(),
    }
}

fn decode_object(mut top: Object, problems: &mut Vec<String>) -> PersistedState {
    let mut state = PersistedState::default();
    let had_device_id = top.contains_key("device_id");
    read_fields!(
        &mut top,
        state,
        problems,
        "",
        device_id,
        sync_generation,
        sync_seq
    );
    if had_device_id && !is_valid_device_id(&state.device_id) {
        state.publish_paused = true;
        problems.push("invalid device_id".into());
        state.device_id.clear();
    }
    if state.sync_generation == 0 {
        problems.push("invalid sync_generation".into());
        state.sync_generation = 1;
    }
    read_fields!(
        &mut top,
        state,
        problems,
        "",
        overlay_visible,
        taskbar_offset_x,
        config_schema_version
    );
    // Drop retired floating/desktop-widget state keys cleanly on load.
    for retired in ["overlay_compact", "overlay_pos"] {
        top.remove(retired);
    }
    let mut config = read_block(&mut top, "config", problems, "");
    let cfg = &mut state.config;
    read_fields!(
        &mut config,
        cfg,
        problems,
        "config.",
        theme,
        language,
        taskbar_position,
        overlay_opacity_pct,
        start_on_login,
        auto_update,
        refresh_pricing_on_startup,
        low_quota_threshold_pct,
        cooldown_minutes
    );
    // Drop retired floating/desktop-widget config keys so they do not linger in `extra`
    // or trip strict IPC validation when the WebView saves preferences.
    for retired in ["display_placement", "always_on_top", "click_through"] {
        config.remove(retired);
    }
    macro_rules! section {
        ($key:ident, $($field:ident),+) => {{
            let mut block = read_block(&mut config, stringify!($key), problems, "config.");
            read_fields!(&mut block, cfg.$key, problems, concat!("config.", stringify!($key), "."), $($field),+);
            cfg.$key.extra = block.into_iter().collect();
        }};
    }
    section!(codex, enabled);
    section!(antigravity, enabled, poll_interval_secs);
    section!(
        folder_sync,
        enabled,
        sync_dir,
        webdav_connection,
        device_name,
        group_id,
        sync_credits
    );
    cfg.extra = config.into_iter().collect();
    state.extra = top.into_iter().collect();
    state
}

fn backup(path: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let mut stamp = crate::device_identity::now_ms();
    loop {
        let dest = path.with_file_name(format!("config.corrupt-{stamp}.json.bak"));
        match fs::File::create_new(&dest) {
            Ok(mut file) => {
                file.write_all(bytes)?;
                file.sync_all()?;
                return Ok(dest);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => stamp += 1,
            Err(e) => return Err(e),
        }
    }
}

pub fn load_state(path: &Path) -> PersistedState {
    use crate::device_identity::DeviceIdentity;
    let _guard = crate::device_identity::identity_guard();
    let mut notices = Vec::new();
    let mut dirty = false;
    let mut state = match fs::read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            dirty = true;
            PersistedState::default()
        }
        Err(e) => {
            notices.push(format!("Cannot read {}: {e}", path.display()));
            PersistedState {
                config_write_blocked: true,
                ..Default::default()
            }
        }
        Ok(bytes) => {
            let mut state = match serde_json::from_slice::<Object>(&bytes) {
                Ok(object) => decode_object(object, &mut notices),
                Err(e) => {
                    notices.push(format!("Invalid config.json: {e}"));
                    PersistedState {
                        config_write_blocked: true,
                        ..Default::default()
                    }
                }
            };
            if !notices.is_empty() {
                match backup(path, &bytes) {
                    Ok(p) => notices.push(format!("Original saved to {}", p.display())),
                    Err(e) => {
                        state.config_write_blocked = true;
                        notices.push(format!("Could not back up config.json: {e}"));
                    }
                }
                dirty = true;
            }
            state
        }
    };
    if state.config_schema_version < 2 {
        state.config.antigravity.enabled = true;
    }
    if state.config_schema_version < CURRENT_CONFIG_SCHEMA {
        state.config_schema_version = CURRENT_CONFIG_SCHEMA;
        dirty = true;
    }
    if state.config.folder_sync.device_name.trim().is_empty() {
        state.config.folder_sync.device_name = default_device_name();
        dirty = true;
    }
    state.config = state.config.sanitized();
    let identity_path = path.with_file_name("device-identity.json");
    let identity_result = (|| -> Result<(), String> {
        let disk = DeviceIdentity::load(&identity_path)?;
        if let Some(mut identity) = disk {
            let mirror = (state.sync_generation, state.sync_seq);
            if identity.device_id == state.device_id {
                if mirror > (identity.sync_generation, identity.sync_seq) {
                    (identity.sync_generation, identity.sync_seq) = mirror;
                    identity.save(&identity_path)?;
                }
            } else if !state.device_id.is_empty() {
                notices
                    .push("Device ID mismatch. Recovered the ID from device-identity.json.".into());
            }
            dirty |= state.device_id != identity.device_id
                || mirror != (identity.sync_generation, identity.sync_seq);
            identity.apply(&mut state);
            state.publish_paused = false;
        } else {
            if state.device_id.is_empty() {
                if state.config_write_blocked || state.publish_paused {
                    return Err("Cannot recover the previous device identity".into());
                }
                state.device_id = generate_device_id();
                dirty = true;
            }
            DeviceIdentity::from_state(&state).save(&identity_path)?;
        }
        Ok(())
    })();
    if let Err(error) = identity_result {
        state.publish_paused = true;
        notices.push(format!("Snapshot publication paused: {error}"));
    }
    if dirty && !state.config_write_blocked && !state.publish_paused {
        if let Err(error) = save_state_locked(path, &state) {
            notices.push(format!("Could not save config.json: {error}"));
        }
    }
    if !notices.is_empty() {
        state.recovery_notice = Some(notices.join(". "));
    }
    state
}

// std::fs::rename on Windows uses MoveFileExW with MOVEFILE_REPLACE_EXISTING.
// Keep both names on the same volume, close the flushed file before replacing,
// and never unlink the destination, even when another process has it open.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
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
    let _guard = crate::device_identity::identity_guard();
    save_state_locked(path, state)
}

// Recheck the destination because a sync client or editor can damage it after startup.
fn current_object(path: &Path) -> Result<Option<Object>, String> {
    match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(object) => Ok(Some(object)),
            Err(error) => {
                let copy = backup(path, &bytes)
                    .map_err(|e| format!("Cannot back up damaged config.json: {e}"))?;
                Err(format!(
                    "Original config.json protected ({error}). Backup: {}",
                    copy.display()
                ))
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Cannot read config.json: {e}")),
    }
}

// Replay only the identity portion of a partially committed claim. Preserve any
// settings or extension fields saved since the original switch.
pub(crate) fn repair_claim_mirror(
    path: &Path,
    id: &crate::device_identity::DeviceIdentity,
) -> Result<(), String> {
    let mut object = current_object(path)?.ok_or("Missing configuration during identity claim")?;
    let fields = [
        ("device_id", serde_json::Value::from(id.device_id.as_str())),
        ("sync_generation", id.sync_generation.into()),
        ("sync_seq", id.sync_seq.into()),
    ];
    if fields
        .iter()
        .all(|(key, value)| object.get(*key) == Some(value))
    {
        return Ok(());
    }
    for (key, value) in fields {
        object.insert(key.into(), value);
    }
    let bytes = serde_json::to_vec_pretty(&object).map_err(|e| e.to_string())?;
    atomic_write(path, &bytes).map_err(|e| e.to_string())
}

pub(crate) fn save_state_locked(path: &Path, state: &PersistedState) -> Result<(), String> {
    if state.config_write_blocked {
        return Err("Original config.json is protected. Repair it before saving.".into());
    }
    if state.publish_paused {
        return Err("Repair the local device identity before saving config.json".into());
    }
    current_object(path)?;
    let mut mirror = state.clone();
    if let Some(identity) =
        crate::device_identity::DeviceIdentity::load(&path.with_file_name("device-identity.json"))?
    {
        if identity.device_id != state.device_id {
            return Err("Device identity changed. Reload the settings before saving.".into());
        }
        if (identity.sync_generation, identity.sync_seq) > (state.sync_generation, state.sync_seq) {
            identity.apply(&mut mirror);
        }
    }
    let bytes = serde_json::to_vec_pretty(&mirror).map_err(|e| e.to_string())?;
    atomic_write(path, &bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device_identity::DeviceIdentity;
    use serde_json::{json, Value};

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let root = env::temp_dir().join(generate_device_id());
            fs::create_dir(&root).unwrap();
            Self(root)
        }
        fn config(&self) -> PathBuf {
            self.0.join("config.json")
        }
        fn backups(&self) -> Vec<Vec<u8>> {
            fs::read_dir(&self.0)
                .unwrap()
                .map(Result::unwrap)
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with("config.corrupt-")
                })
                .map(|e| fs::read(e.path()).unwrap())
                .collect()
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn migration_recovers_each_field_and_keeps_extensions() {
        let dir = Dir::new();
        let input = json!({
            "device_id":"legacy", "sync_generation":8, "sync_seq":47, "future_state":[1,2],
            "config": { "future_config": {"enabled":true}, "theme":"future-theme", "language":"EnUs",
                "codex":{"enabled":false, "new_setting":42},
                "antigravity":{"enabled":false, "poll_interval_secs":"soon", "v3":[3]},
                "folder_sync":{"sync_dir":"somewhere", "group_id":"old-group", "v3":null} }
        });
        let bytes = serde_json::to_vec(&input).unwrap();
        fs::write(dir.config(), &bytes).unwrap();
        let state = load_state(&dir.config());
        assert!(!state.publish_paused);
        assert_eq!(state.device_id, "legacy");
        assert_eq!((state.sync_generation, state.sync_seq), (8, 47));
        let notice = state.recovery_notice.as_deref().unwrap();
        assert!(notice.contains("config.theme") && notice.contains("poll_interval_secs"));
        assert_eq!(dir.backups(), [bytes]);
        save_state(&dir.config(), &state).unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(dir.config()).unwrap()).unwrap();
        for pointer in [
            "/future_state",
            "/config/future_config",
            "/config/codex/new_setting",
            "/config/antigravity/v3",
            "/config/folder_sync/v3",
            "/config/codex/enabled",
            "/config/antigravity/enabled",
            "/config/language",
            "/config/folder_sync/group_id",
        ] {
            assert_eq!(saved.pointer(pointer), input.pointer(pointer), "{pointer}");
        }
        assert_eq!(saved["config"]["theme"], "Light");
        assert_eq!(saved["config"]["antigravity"]["poll_interval_secs"], 90);
        assert!(load_state(&dir.config()).recovery_notice.is_none());
    }

    #[test]
    fn retired_floating_and_desktop_widget_keys_are_dropped_cleanly() {
        let dir = Dir::new();
        let input = json!({
            "config_schema_version": 2,
            "overlay_visible": true,
            "overlay_compact": false,
            "overlay_pos": [120, 240],
            "config": {
                "display_placement": "Floating",
                "always_on_top": true,
                "click_through": true,
                "taskbar_position": "Left",
                "antigravity": { "enabled": false, "poll_interval_secs": 90 }
            }
        });
        fs::write(dir.config(), serde_json::to_vec(&input).unwrap()).unwrap();
        let state = load_state(&dir.config());
        assert!(state.recovery_notice.is_none());
        assert!(dir.backups().is_empty());
        assert!(!state.config.antigravity.enabled, "v2 user choice should be preserved");
        assert!(state.extra.is_empty());
        assert!(state.config.extra.is_empty());
        let saved: Value = serde_json::from_slice(&fs::read(dir.config()).unwrap()).unwrap();
        assert_eq!(saved["config_schema_version"], 3);
        assert!(saved.get("overlay_compact").is_none());
        assert!(saved.get("overlay_pos").is_none());
        assert!(saved["config"].get("display_placement").is_none());
        assert!(saved["config"].get("always_on_top").is_none());
        assert!(saved["config"].get("click_through").is_none());
    }

    #[test]
    fn unreadable_or_malformed_configuration_survives_subsequent_saves() {
        let dir = Dir::new();
        let path = dir.config();
        fs::create_dir(&path).unwrap();
        let unreadable = load_state(&path);
        assert!(unreadable.publish_paused && unreadable.config_write_blocked);
        assert!(save_state(&path, &unreadable).is_err());
        fs::remove_dir(&path).unwrap();
        for bytes in [b"{broken".as_slice(), b"[]", b"null", b""] {
            fs::write(&path, bytes).unwrap();
            let damaged = load_state(&path);
            assert!(damaged.publish_paused && damaged.recovery_notice.is_some());
            assert!(save_state(&path, &damaged).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert!(dir.backups().iter().any(|backup| backup == bytes));
        }
        assert_eq!(dir.backups().len(), 4);
    }

    #[test]
    fn independent_identity_wins_and_never_rolls_back() {
        let dir = Dir::new();
        let path = dir.config();
        let mut state = load_state(&path);
        let id = state.device_id.clone();
        state.sync_generation = 2;
        state.sync_seq = 10;
        save_state(&path, &state).unwrap();
        load_state(&path);
        let authoritative = DeviceIdentity::load(&path.with_file_name("device-identity.json"))
            .unwrap()
            .unwrap();
        assert_eq!(
            (authoritative.sync_generation, authoritative.sync_seq),
            (2, 10)
        );
        for bytes in [
            json!({"device_id":id, "sync_generation":1,"sync_seq":99}),
            json!({"device_id":"different","sync_generation":99}),
            json!({}),
            json!(null),
        ] {
            fs::write(&path, serde_json::to_vec(&bytes).unwrap()).unwrap();
            let recovered = load_state(&path);
            assert_eq!(
                (
                    &recovered.device_id,
                    recovered.sync_generation,
                    recovered.sync_seq
                ),
                (&id, 2, 10)
            );
            assert!(!recovered.publish_paused);
            if bytes["device_id"] == "different" {
                assert!(recovered.recovery_notice.unwrap().contains("mismatch"));
            }
        }
        let identity = path.with_file_name("device-identity.json");
        fs::write(&identity, b"bad identity").unwrap();
        assert!(load_state(&path).publish_paused);
        assert_eq!(fs::read(identity).unwrap(), b"bad identity");
    }
}
