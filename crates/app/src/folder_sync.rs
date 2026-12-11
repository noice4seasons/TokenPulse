use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

use serde::{de::IgnoredAny, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokenpulse_core_domain::{
    config::FolderSyncConfig,
    sync::{
        DeviceRetirement, DeviceSyncSnapshot, SyncCacheCandidate, SyncCreditObservation,
        SyncAccountProfile, SyncHourlyBucket, SyncQuotaObservation, SyncSnapshotPayload,
    },
};
use tokenpulse_provider_codex::validate_safe_local_path;
use tokenpulse_store_sqlite::{ExportSyncParams, RemoteImportOutcome, StoreHandle};

use crate::{
    config_store::{
        atomic_write, default_device_name, is_valid_device_id, repair_claim_mirror, PersistedState,
    },
    device_identity::{identity_guard, local_machine_hint, DeviceIdentity, PendingClaim},
};

pub const SNAPSHOT_FILENAME: &str = "snapshot-v1.json";
pub const MAX_SNAPSHOT_BYTES: u64 = 4 * 1024 * 1024;
pub const MIN_PUBLISH_INTERVAL_MS: i64 = 30_000;
pub const SYNC_WINDOW_DAYS: u32 = 31;

#[derive(Debug, Clone)]
pub struct SyncRuntimeState {
    pub device_id: String,
    pub generation: u64,
    pub seq: u64,
    identity_path: Option<PathBuf>,
    publish_paused: bool,
    pub last_content_fp: Option<String>,
    pub last_published_at_ms: Option<i64>,
}

impl SyncRuntimeState {
    pub fn from_disk(
        device_id: String,
        generation: u64,
        seq: u64,
        path: PathBuf,
        paused: bool,
    ) -> Self {
        Self {
            identity_path: Some(path),
            publish_paused: paused,
            ..Self::new(device_id, generation, seq)
        }
    }

    fn identity(&self) -> Result<Option<DeviceIdentity>, String> {
        let Some(path) = &self.identity_path else {
            return Ok(None);
        };
        let identity = DeviceIdentity::load(path)?.ok_or("Missing device-identity.json")?;
        if identity.device_id != self.device_id || identity.sync_generation != self.generation {
            return Err("Device identity changed. Reload before publishing.".into());
        }
        Ok(Some(identity))
    }

    fn new(device_id: String, generation: u64, seq: u64) -> Self {
        Self {
            device_id,
            generation,
            seq,
            identity_path: None,
            publish_paused: false,
            last_content_fp: None,
            last_published_at_ms: None,
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct FolderSyncOutcome {
    pub published: bool,
    pub published_at_ms: Option<i64>,
    pub seq_advanced: bool,
    pub imported_peers: usize,
    pub unchanged_peers: usize,
    pub peer_errors: usize,
    pub publication_error: Option<String>,
    pub active_watch_dir: Option<PathBuf>,
}

pub fn validate_sync_root(
    candidate: &Path,
    forbidden_roots: &[PathBuf],
) -> Result<PathBuf, String> {
    let root = validate_safe_local_path(candidate, candidate).map_err(|e| e.to_string())?;
    if !root.is_dir() {
        return Err(format!("sync root is not a directory ({})", root.display()));
    }

    let root_paths = comparison_paths(&root);
    for forbidden in forbidden_roots {
        let absolute = std::path::absolute(forbidden).map_err(|e| e.to_string())?;
        if comparison_paths(&absolute).iter().any(|protected| {
            root_paths
                .iter()
                .any(|path| path.starts_with(protected) || protected.starts_with(path))
        }) {
            return Err(format!(
                "sync root overlaps a protected directory ({})",
                forbidden.display()
            ));
        }
    }
    Ok(root)
}

fn comparison_paths(path: &Path) -> Vec<PathBuf> {
    let mut paths = vec![comparison_path(path)];
    // Resolve on-disk aliases such as Windows short names when the path can be checked locally.
    if let Ok(resolved) = validate_safe_local_path(path, path).and_then(fs::canonicalize) {
        paths.push(comparison_path(&resolved));
    }
    paths
}

fn comparison_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    let spelling = path.as_os_str().to_string_lossy().replace('/', "\\");
    #[cfg(windows)]
    let folded = spelling
        .strip_prefix(r"\\?\")
        .filter(|suffix| suffix.as_bytes().get(1) == Some(&b':'))
        .unwrap_or(&spelling)
        .to_lowercase();
    #[cfg(windows)]
    let path = Path::new(&folded);

    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            _ => normalized.push(component.as_os_str()),
        }
    }
    normalized
}

fn json_sha256(value: &impl Serialize) -> Result<String, String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

pub fn payload_sha256(payload: &SyncSnapshotPayload) -> Result<String, String> {
    json_sha256(payload)
}

pub fn content_fingerprint(payload: &SyncSnapshotPayload) -> Result<String, String> {
    #[derive(Serialize)]
    struct Content<'a> {
        schema_version: u32,
        group_id: &'a str,
        device_id: &'a str,
        device_name: &'a str,
        window_from_ms: i64,
        window_to_ms: i64,
        hourly_buckets: &'a [SyncHourlyBucket],
        quotas: &'a [SyncQuotaObservation],
        credits: &'a [SyncCreditObservation],
        latest_cache_candidates: &'a [SyncCacheCandidate],
        #[serde(skip_serializing_if = "Vec::is_empty")]
        accounts: &'a Vec<SyncAccountProfile>,
    }

    json_sha256(&Content {
        schema_version: payload.schema_version,
        group_id: &payload.group_id,
        device_id: &payload.device_id,
        device_name: &payload.device_name,
        window_from_ms: payload.window_from_ms,
        window_to_ms: payload.window_to_ms,
        hourly_buckets: &payload.hourly_buckets,
        quotas: &payload.quotas,
        credits: &payload.credits,
        latest_cache_candidates: &payload.latest_cache_candidates,
        accounts: &payload.accounts,
    })
}

pub fn ensure_local_dir(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let checked = match validate_safe_local_path(root, path) {
        Ok(checked) => checked,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            match fs::create_dir(path) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("create directory {}: {e}", path.display())),
            }
            validate_safe_local_path(root, path)
                .map_err(|e| format!("validate directory {}: {e}", path.display()))?
        }
        Err(e) => return Err(format!("validate directory {}: {e}", path.display())),
    };
    if !checked.is_dir() {
        return Err(format!("expected a directory ({})", checked.display()));
    }
    Ok(checked)
}

pub fn snapshot_file(root: &Path, path: &Path) -> Result<Option<PathBuf>, String> {
    let checked = match validate_safe_local_path(root, path) {
        Ok(checked) => checked,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("validate snapshot {}: {e}", path.display())),
    };
    let metadata = fs::symlink_metadata(&checked).map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("snapshot is not a regular file".into());
    }
    Ok(Some(checked))
}

#[cfg(windows)]
fn has_exact_snapshot_name(dir: &Path) -> io::Result<bool> {
    for entry in fs::read_dir(dir)? {
        if entry?.file_name() == SNAPSHOT_FILENAME {
            return Ok(true);
        }
    }
    Ok(false)
}

fn take_json_value<'a, T: Deserialize<'a>>(text: &'a str) -> Result<(T, &'a str), String> {
    let mut stream = serde_json::Deserializer::from_str(text).into_iter::<T>();
    let value = stream
        .next()
        .ok_or("missing JSON value")?
        .map_err(|e| e.to_string())?;
    Ok((value, &text[stream.byte_offset()..]))
}

fn json_field<'a>(object: &'a str, field: &str) -> Result<&'a str, String> {
    let mut fields = object
        .trim_ascii_start()
        .strip_prefix('{')
        .ok_or("expected JSON object")?;
    while !fields.trim_ascii_start().starts_with('}') {
        let (key, rest) = take_json_value::<String>(fields)?;
        let value = rest
            .trim_ascii_start()
            .strip_prefix(':')
            .ok_or("missing JSON field separator")?
            .trim_ascii_start();
        let (_, rest) = take_json_value::<IgnoredAny>(value)?;
        if key == field {
            return Ok(&value[..value.len() - rest.len()]);
        }
        let rest = rest.trim_ascii_start();
        fields = rest.strip_prefix(',').unwrap_or(rest);
    }
    Err(format!("missing JSON field {field}"))
}

fn decode_snapshot(bytes: &[u8]) -> Result<DeviceSyncSnapshot, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let mut snap: DeviceSyncSnapshot = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if snap.payload.quotas.iter().any(|q| q.used_pct.is_some()) {
        // serde_json without float_roundtrip can round some decimals differently from
        // the sender. Read the numeric lexemes with the standard f64 parser before hashing.
        let payload = json_field(text, "payload")?;
        let mut entries = json_field(payload, "quotas")?
            .strip_prefix('[')
            .ok_or("expected JSON quota array")?;
        for quota in &mut snap.payload.quotas {
            let entry = entries.trim_ascii_start();
            let (_, rest) = take_json_value::<IgnoredAny>(entry)?;
            if quota.used_pct.is_some() {
                let object = &entry[..entry.len() - rest.len()];
                let value = json_field(object, "used_pct")?;
                quota.used_pct = Some(value.parse::<f64>().map_err(|e| e.to_string())?);
            }
            let rest = rest.trim_ascii_start();
            entries = rest.strip_prefix(',').unwrap_or(rest);
        }
    }
    Ok(snap)
}

fn read_peer(
    devices_dir: &Path,
    peer_dir: &Path,
    peer_id: &str,
    group_id: &str,
) -> Result<Option<DeviceSyncSnapshot>, String> {
    #[cfg(windows)]
    if !has_exact_snapshot_name(peer_dir).map_err(|e| e.to_string())? {
        return Ok(None);
    }
    let Some(path) = snapshot_file(devices_dir, &peer_dir.join(SNAPSHOT_FILENAME))? else {
        return Ok(None);
    };
    let file = File::open(&path).map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("snapshot is not a regular file".into());
    }
    if metadata.len() > MAX_SNAPSHOT_BYTES {
        return Err("snapshot exceeds the size limit".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_SNAPSHOT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_SNAPSHOT_BYTES {
        return Err("snapshot exceeds the size limit".into());
    }

    checked_snapshot(&bytes, peer_id, group_id).map(Some)
}

pub fn checked_snapshot(bytes:&[u8], peer_id:&str, group_id:&str)->Result<DeviceSyncSnapshot,String>{
    if bytes.len() as u64 > MAX_SNAPSHOT_BYTES {return Err("Snapshot exceeds size limit".into());}
    let snap = decode_snapshot(bytes)?;
    snap.validate()?;
    if payload_sha256(&snap.payload)? != snap.payload_sha256 {
        return Err("snapshot payload_sha256 mismatch".into());
    }
    if snap.payload.group_id != group_id {
        return Err("snapshot group_id does not match the active group".into());
    }
    if snap.payload.device_id != peer_id {
        return Err("snapshot device_id does not match its directory".into());
    }
    Ok(snap)
}

const RETIREMENTS: &str = "retired-devices-v1.json";
const MACHINE_HINT: &str = "machine-hint-v1.json";

#[derive(Serialize, Deserialize)]
struct MachineHint {
    machine_hint: String,
}

#[derive(Serialize, Deserialize)]
struct RetirementFile {
    group_id: String,
    devices: Vec<DeviceRetirement>,
}

fn read_json<T: serde::de::DeserializeOwned>(
    root: &Path,
    path: &Path,
    limit: u64,
) -> Result<Option<T>, String> {
    let Some(path) = snapshot_file(root, path)? else {
        return Ok(None);
    };
    let file = File::open(&path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(format!("{} exceeds size limit", path.display()));
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| format!("{}: {e}", path.display()))
}

struct Group {
    dir: PathBuf,
    devices: PathBuf,
    id: String,
}

impl Group {
    fn open(cfg: &FolderSyncConfig, forbidden: &[PathBuf]) -> Result<Self, String> {
        let cfg = cfg.clone().sanitized();
        let dir = cfg
            .sync_dir
            .filter(|_| cfg.enabled)
            .ok_or("Folder sync is disabled")?;
        let root = validate_sync_root(Path::new(&dir), forbidden)?;
        let groups = ensure_local_dir(&root, &root.join("groups"))?;
        let dir = ensure_local_dir(&root, &groups.join(&cfg.group_id))?;
        let devices = ensure_local_dir(&root, &dir.join("devices"))?;
        Ok(Self {
            dir,
            devices,
            id: cfg.group_id,
        })
    }

    fn merge(
        &self,
        store: &StoreHandle,
        changes: &[DeviceRetirement],
    ) -> Result<Vec<DeviceRetirement>, String> {
        static MANIFEST_WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = MANIFEST_WRITE
            .lock()
            .map_err(|_| "Retirement manifest lock failed")?;
        let path = self.dir.join(RETIREMENTS);
        let disk = read_json::<RetirementFile>(&self.dir, &path, MAX_SNAPSHOT_BYTES)?;
        let original = match disk {
            Some(file) if file.group_id == self.id => file.devices,
            Some(_) => return Err("Retirement manifest belongs to another group".into()),
            None => Vec::new(),
        };
        let mut records = original.clone();
        records.extend_from_slice(changes);
        let merged = store
            .merge_retirements(&self.id, records)
            .map_err(|e| e.to_string())?;
        if merged != original {
            let file = RetirementFile {
                group_id: self.id.clone(),
                devices: merged.clone(),
            };
            let bytes = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;
            if bytes.len() as u64 > MAX_SNAPSHOT_BYTES {
                return Err("Retirement manifest is full".into());
            }
            atomic_write(&path, &bytes).map_err(|e| e.to_string())?;
        }
        Ok(merged)
    }

    fn next_timestamp(&self, store: &StoreHandle, ids: &[&str], now: i64) -> Result<i64, String> {
        let previous = self
            .merge(store, &[])?
            .into_iter()
            .filter(|r| ids.contains(&r.device_id.as_str()))
            .map(|r| r.updated_at_ms)
            .max()
            .unwrap_or(-1);
        Ok(now.max(
            previous
                .checked_add(1)
                .ok_or("Retirement timestamp exhausted")?,
        ))
    }
}

fn change_retirement(
    cfg: &FolderSyncConfig,
    runtime: &SyncRuntimeState,
    store: &StoreHandle,
    forbidden: &[PathBuf],
    target: &str,
    retired: bool,
    reason: &str,
    now: i64,
) -> Result<(), String> {
    if !is_valid_device_id(target)
        || !is_valid_device_id(&runtime.device_id)
        || target.eq_ignore_ascii_case(&runtime.device_id)
    {
        return Err("Select a remote device".into());
    }
    let _guard = identity_guard();
    runtime.identity()?;
    if runtime.publish_paused {
        return Err("Local device identity is unavailable".into());
    }
    let group = Group::open(cfg, forbidden)?;
    let updated_at_ms = group.next_timestamp(store, &[target], now)?;
    let records = group.merge(
        store,
        &[DeviceRetirement {
            device_id: target.into(),
            retired,
            updated_at_ms,
            updated_by_device_id: runtime.device_id.clone(),
            reason: reason.into(),
        }],
    )?;
    if !records
        .iter()
        .any(|r| r.device_id == target && r.retired == retired)
    {
        return Err("A newer retirement record superseded this change".into());
    }
    Ok(())
}

pub fn retire_device(
    cfg: &FolderSyncConfig,
    runtime: &SyncRuntimeState,
    store: &StoreHandle,
    forbidden: &[PathBuf],
    target: &str,
    reason: &str,
    now: i64,
) -> Result<(), String> {
    change_retirement(cfg, runtime, store, forbidden, target, true, reason, now)
}

/// Recheck the candidate in the selected folder when the user confirms. The
/// dashboard may predate a group change, a retirement, or a replaced hint.
pub fn verify_claim_candidate(
    cfg: &FolderSyncConfig,
    store: &StoreHandle,
    forbidden: &[PathBuf],
    target: &str,
) -> Result<(), String> {
    if !is_valid_device_id(target) {
        return Err("Invalid device ID".into());
    }
    let group = Group::open(cfg, forbidden)?;
    let expected = local_machine_hint(&group.id).ok_or("Local machine hint unavailable")?;
    let hint = read_json::<MachineHint>(
        &group.devices,
        &group.devices.join(target).join(MACHINE_HINT),
        1024,
    )?;
    if !hint.is_some_and(|hint| hint.machine_hint == expected)
        || group.merge(store, &[])?.iter().any(|r| r.device_id == target && r.retired)
    {
        return Err("This device is no longer an active same-machine candidate".into());
    }
    Ok(())
}

pub fn restore_device(
    cfg: &FolderSyncConfig,
    runtime: &SyncRuntimeState,
    store: &StoreHandle,
    forbidden: &[PathBuf],
    target: &str,
    now: i64,
) -> Result<(), String> {
    change_retirement(
        cfg, runtime, store, forbidden, target, false, "restored", now,
    )
}

pub fn claim_device(
    target: &str,
    state: &mut PersistedState,
    config_path: &Path,
    runtime: &mut SyncRuntimeState,
    store: &StoreHandle,
    forbidden: &[PathBuf],
    now: i64,
) -> Result<(), String> {
    if state.config_write_blocked || state.publish_paused || runtime.publish_paused {
        return Err("Repair local identity and configuration before claiming a device".into());
    }
    if !is_valid_device_id(target) || target.eq_ignore_ascii_case(&runtime.device_id) {
        return Err("Select a remote device".into());
    }
    let group = Group::open(&state.config.folder_sync, forbidden)?;
    let guard = identity_guard();
    let identity_path = config_path.with_file_name("device-identity.json");
    let mut identity = DeviceIdentity::load(&identity_path)?.ok_or("Missing local identity")?;
    if state.device_id != identity.device_id
        || runtime.device_id != identity.device_id
        || identity.pending_claim.is_some()
    {
        return Err("Local device identity is changing".into());
    }
    let peer_generation = store
        .peer_generation(&group.id, target)
        .map_err(|e| e.to_string())?;
    let snapshot = match validate_safe_local_path(&group.devices, &group.devices.join(target)) {
        Ok(dir) => read_peer(&group.devices, &dir, target, &group.id)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let generation = peer_generation
        .into_iter()
        .chain(snapshot.map(|s| s.payload.generation))
        .max()
        .ok_or("No verified snapshot for target in the current group")?
        .max(identity.sync_generation)
        .max(runtime.generation)
        .checked_add(1)
        .ok_or("Device generation exhausted")?;
    let updated_at_ms = group.next_timestamp(store, &[target, &identity.device_id], now)?;
    identity.pending_claim = Some(PendingClaim {
        group_id: group.id,
        previous_device_id: identity.device_id.clone(),
        first_sequence_reserved: false,
        updated_at_ms,
    });
    identity.device_id = target.into();
    identity.sync_generation = generation;
    identity.sync_seq = 0;
    identity.save(&identity_path)?;
    identity.apply(state);
    *runtime = SyncRuntimeState::from_disk(target.into(), generation, 0, identity_path, false);
    repair_claim_mirror(config_path, &identity)?;
    drop(guard);
    let outcome = sync_folder_once(
        &state.config.folder_sync,
        runtime,
        store,
        forbidden,
        now,
        true,
    )?;
    if !outcome.published {
        return Err(outcome
            .publication_error
            .unwrap_or_else(|| "Claimed identity is awaiting publication".into()));
    }
    state.sync_seq = runtime.seq;
    Ok(())
}

fn publish_local(
    cfg: &FolderSyncConfig,
    runtime: &mut SyncRuntimeState,
    store: &StoreHandle,
    devices_dir: &Path,
    identity: &mut Option<DeviceIdentity>,
    local_hint: Option<&str>,
    now_ms: i64,
    force_publish: bool,
) -> Result<bool, String> {
    let my_dir = devices_dir.join(&runtime.device_id);
    let device_snapshot_path = my_dir.join(SNAPSHOT_FILENAME);

    let device_name = if cfg.device_name.is_empty() {
        default_device_name()
    } else {
        cfg.device_name.clone()
    };
    if let Some(id) = identity.as_ref() {
        runtime.seq = runtime.seq.max(id.sync_seq);
    }
    let first_claim_snapshot = identity
        .as_ref()
        .and_then(|id| id.pending_claim.as_ref())
        .is_some_and(|claim| !claim.first_sequence_reserved);
    let next_seq = if first_claim_snapshot {
        0
    } else {
        runtime
            .seq
            .checked_add(1)
            .ok_or("Sync sequence exhausted")?
    };
    let payload = store
        .export_local_sync_payload(ExportSyncParams {
            group_id: cfg.group_id.clone(),
            device_id: runtime.device_id.clone(),
            device_name,
            generation: runtime.generation,
            seq: next_seq,
            now_ms,
            window_days: SYNC_WINDOW_DAYS,
            include_credits: cfg.sync_credits,
        })
        .map_err(|e| e.to_string())?;
    let fp = content_fingerprint(&payload)?;
    let content_changed = runtime.last_content_fp.as_deref() != Some(fp.as_str());
    let should_publish = if snapshot_file(&devices_dir, &device_snapshot_path)?.is_none() {
        true
    } else if force_publish {
        content_changed || runtime.last_published_at_ms.is_none()
    } else {
        content_changed
            && runtime.last_published_at_ms.map_or(true, |last| {
                now_ms.saturating_sub(last) >= MIN_PUBLISH_INTERVAL_MS
            })
    };

    if should_publish {
        let snap = DeviceSyncSnapshot {
            payload_sha256: payload_sha256(&payload)?,
            payload,
        };
        let bytes = serde_json::to_vec(&snap).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_SNAPSHOT_BYTES {
            return Err("local snapshot exceeds the size limit".into());
        }
        let my_dir = ensure_local_dir(&devices_dir, &my_dir)?;
        if let (Some(id), Some(path)) = (identity.as_mut(), &runtime.identity_path) {
            if let Some(claim) = &mut id.pending_claim {
                claim.first_sequence_reserved = true;
            }
            id.sync_seq = next_seq;
            id.save(path)?;
            runtime.seq = next_seq;
        }
        if let Some(hint) = local_hint {
            let path = my_dir.join(MACHINE_HINT);
            snapshot_file(&my_dir, &path)?;
            let bytes = serde_json::to_vec(&MachineHint {
                machine_hint: hint.to_owned(),
            })
            .map_err(|e| e.to_string())?;
            atomic_write(&path, &bytes).map_err(|e| e.to_string())?;
        }
        atomic_write(&my_dir.join(SNAPSHOT_FILENAME), &bytes).map_err(|e| e.to_string())?;
        runtime.seq = next_seq;
        runtime.last_content_fp = Some(fp);
        runtime.last_published_at_ms = Some(now_ms);
        return Ok(true);
    }

    Ok(false)
}

pub fn sync_folder_once(
    config: &FolderSyncConfig,
    runtime: &mut SyncRuntimeState,
    store: &StoreHandle,
    forbidden_roots: &[PathBuf],
    now_ms: i64,
    force_publish: bool,
) -> Result<FolderSyncOutcome, String> {
    sync_with_hint(
        config,
        runtime,
        store,
        forbidden_roots,
        now_ms,
        force_publish,
        local_machine_hint,
    )
}

fn sync_with_hint(
    config: &FolderSyncConfig,
    runtime: &mut SyncRuntimeState,
    store: &StoreHandle,
    forbidden_roots: &[PathBuf],
    now_ms: i64,
    force_publish: bool,
    machine_hint: fn(&str) -> Option<String>,
) -> Result<FolderSyncOutcome, String> {
    let cfg = config.clone().sanitized();
    if !cfg.enabled {
        store.clear_remote_peers().map_err(|e| e.to_string())?;
        runtime.last_content_fp = None;
        runtime.last_published_at_ms = None;
        return Ok(FolderSyncOutcome::default());
    }

    let group = Group::open(&cfg, forbidden_roots)?;
    let devices_dir = group.devices.clone();
    let mut outcome = FolderSyncOutcome::default();
    let guard = identity_guard();
    let mut identity = if runtime.publish_paused || !is_valid_device_id(&runtime.device_id) {
        outcome.publication_error =
            Some("Snapshot publication paused until device identity is recovered".into());
        None
    } else {
        match runtime.identity() {
            Ok(id) => id,
            Err(e) => {
                outcome.publication_error = Some(e);
                None
            }
        }
    };
    let pending = identity.as_ref().and_then(|id| id.pending_claim.as_ref());
    let mut changes = Vec::new();
    if let Some(claim) = pending {
        if let (Some(id), Some(path)) = (&identity, &runtime.identity_path) {
            crate::config_store::repair_claim_mirror(&path.with_file_name("config.json"), id)?;
        }
        if claim.group_id != group.id {
            return Err("Finish pending claim in its original group".into());
        }
        for (id, retired) in [
            (&claim.previous_device_id, true),
            (&runtime.device_id, false),
        ] {
            changes.push(DeviceRetirement {
                device_id: id.clone(),
                retired,
                updated_at_ms: claim.updated_at_ms,
                updated_by_device_id: runtime.device_id.clone(),
                reason: "identity claim".into(),
            });
        }
    }
    let retirements = group.merge(store, &changes)?;
    let retired_here = retirements
        .iter()
        .any(|r| r.retired && r.device_id == runtime.device_id);
    let local_hint = machine_hint(&cfg.group_id);
    if cfg.webdav_connection.is_some() && retired_here {
        outcome.publication_error=Some("Local device is retired in this group".into());
    }
    // On restart the durable staging file is also our outbox. Reuse it when its
    // contents and local identity match; listing Drive will detect a missing upload.
    if cfg.webdav_connection.is_some() && outcome.publication_error.is_none() && runtime.last_content_fp.is_none() {
        if let Ok(Some(snap))=read_peer(&devices_dir,&devices_dir.join(&runtime.device_id),&runtime.device_id,&cfg.group_id) {
            if (snap.payload.generation,snap.payload.seq)==(runtime.generation,runtime.seq) {
                runtime.last_content_fp=Some(content_fingerprint(&snap.payload)?);
                runtime.last_published_at_ms=Some(snap.payload.exported_at_ms);
            }
        }
    }
    if outcome.publication_error.is_none() && !retired_here {
        match publish_local(
            &cfg,
            runtime,
            store,
            &devices_dir,
            &mut identity,
            local_hint.as_deref(),
            now_ms,
            force_publish,
        ) {
            Ok(published) => {
                outcome.published = published;
                outcome.seq_advanced = published;
            }
            Err(error) => outcome.publication_error = Some(error),
        }
    }

    let pending_completion = identity
        .as_ref()
        .is_some_and(|id| id.pending_claim.is_some());
    drop(guard);
    let mut present_device_ids = Vec::new();
    let mut recording_error = None;
    for entry in fs::read_dir(&devices_dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let Ok(peer_id) = entry.file_name().into_string() else {
            continue;
        };
        if peer_id == runtime.device_id || !is_valid_device_id(&peer_id) {
            continue;
        }
        let Ok(peer_dir) = validate_safe_local_path(&devices_dir, &entry.path()) else {
            continue;
        };
        if !peer_dir.is_dir() {
            continue;
        }
        let imported =
            read_peer(&devices_dir, &peer_dir, &peer_id, &cfg.group_id).and_then(|snapshot| {
                snapshot
                    .map(|snap| {
                        store
                            .upsert_remote_sync_snapshot(snap, now_ms)
                            .map_err(|e| e.to_string())
                    })
                    .transpose()
            });
        let orphan = matches!(imported, Ok(None));
        let hint = read_json::<MachineHint>(&devices_dir, &peer_dir.join(MACHINE_HINT), 1024);
        let same_machine = match hint {
            Ok(Some(h)) => local_hint.as_ref() == Some(&h.machine_hint),
            Ok(None) => false,
            Err(_) => {
                outcome.peer_errors += 1;
                false
            }
        };
        match imported {
            Ok(Some(RemoteImportOutcome::Imported)) => outcome.imported_peers += 1,
            Ok(Some(RemoteImportOutcome::Unchanged | RemoteImportOutcome::IgnoredStale)) => {
                outcome.unchanged_peers += 1;
            }
            Ok(Some(RemoteImportOutcome::ConflictQuarantined)) => outcome.peer_errors += 1,
            Ok(None) => {}
            Err(reason) => {
                outcome.peer_errors += 1;
                if let Err(e) = store.record_remote_peer_error(
                    &peer_id,
                    &cfg.group_id,
                    &peer_id,
                    now_ms,
                    &reason,
                ) {
                    recording_error.get_or_insert_with(|| e.to_string());
                }
            }
        }
        store
            .record_peer_scan(&cfg.group_id, &peer_id, same_machine, orphan)
            .map_err(|e| e.to_string())?;
        present_device_ids.push(peer_id);
    }
    for entry in &retirements {
        if entry.retired
            && entry.device_id != runtime.device_id
            && !present_device_ids.contains(&entry.device_id)
        {
            store
                .record_peer_scan(&cfg.group_id, &entry.device_id, false, true)
                .map_err(|e| e.to_string())?;
            present_device_ids.push(entry.device_id.clone());
        }
    }
    store
        .prune_remote_peers(&cfg.group_id, &present_device_ids)
        .map_err(|e| e.to_string())?;
    if let Some(error) = recording_error {
        return Err(error);
    }

    if pending_completion && runtime.last_published_at_ms.is_some() {
        let _guard = identity_guard();
        if let (Some(mut id), Some(path)) = (runtime.identity()?, &runtime.identity_path) {
            crate::config_store::repair_claim_mirror(&path.with_file_name("config.json"), &id)?;
            id.pending_claim = None;
            id.save(path)?;
        }
    }
    outcome.published_at_ms = runtime.last_published_at_ms;
    outcome.active_watch_dir = Some(devices_dir);
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config_store::save_state;
    use std::{
        env,
        sync::atomic::{AtomicU64, Ordering},
    };
    use tokenpulse_core_domain::{
        dto::{DeviceSyncStatus, DeviceSyncSummaryDto},
        models::{PricingPrecision, ProviderId, TokenVector, UsageEntry},
        quota::{QuotaObservation, QuotaPeriodKind, QuotaSourceKind},
    };
    use tokenpulse_store_sqlite::{
        CommitBatch, CommitMode, CommitOutcome, DeviceScope, LocalDeviceMeta, SourceState,
    };

    const HOUR_MS: i64 = 3_600_000;
    const NOW: i64 = 40 * 24 * HOUR_MS + 12 * HOUR_MS;
    const CODEX: ProviderId = ProviderId::Codex;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            loop {
                let seq = SEQ.fetch_add(1, Ordering::Relaxed);
                let path =
                    env::temp_dir().join(format!("tokenpulse-sync-{}-{seq}", std::process::id()));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => panic!("create test directory {}: {e}", path.display()),
                }
            }
        }

        fn config(&self, name: &str) -> FolderSyncConfig {
            FolderSyncConfig {
                enabled: true,
                sync_dir: Some(self.0.to_str().unwrap().to_owned()),
                device_name: name.into(),
                group_id: "shared".into(),
                sync_credits: true,
                ..Default::default()
            }
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn seed_local(
        store: &StoreHandle,
        id: &str,
        tokens: u64,
        timestamp_ms: i64,
        quotas: Vec<QuotaObservation>,
    ) {
        let result = store
            .commit(CommitBatch {
                expected: Default::default(),
                source: SourceState {
                    account_id: None,
                    account_bound_from_ms: None,
                    source_id: id.into(),
                    provider: CODEX,
                    current_path_hash: id.into(),
                    volume_serial: "volume".into(),
                    file_index: id.into(),
                    creation_time_100ns: None,
                    generation: 1,
                    committed_offset: 1,
                    version_token: "v1".into(),
                    checkpoint_json: "{}".into(),
                    resume_state_json: "{}".into(),
                    sealed_before_ms: None,
                    updated_at_ms: NOW,
                },
                mode: CommitMode::Tail,
                entries: vec![UsageEntry {
                    raw_model: "gpt".into(),
                    display_model: "GPT".into(),
                    request_id: Some(id.into()),
                    identity_key: id.into(),
                    identity_origin: "session".into(),
                    identity_aliases: Vec::new(),
                    timestamp_ms,
                    provider: CODEX,
                    tokens: TokenVector {
                        input_tokens: tokens,
                        non_cached_input_tokens: tokens,
                        ..TokenVector::default()
                    },
                    cost_micro_usd: Some(3),
                    cache_savings_micro_usd: Some(0),
                    price_rule_id: Some("rule".into()),
                    pricing_precision: PricingPrecision::Exact {
                        rule_id: "rule".into(),
                    },
                    single_request_evidence: true,
                }],
                identity_links: Vec::new(),
                identity_seeds: Vec::new(),
                quotas,
                credits: Vec::new(),
            })
            .unwrap();
        assert!(matches!(result, CommitOutcome::Committed(_)));
    }

    fn quota(
        period_kind: QuotaPeriodKind,
        event_time_ms: i64,
        resets_at_ms: i64,
        used_pct: f64,
    ) -> QuotaObservation {
        QuotaObservation {
            provider: CODEX,
            scope_id: "test-session".into(),
            target_id: "main".into(),
            target_label: "Main".into(),
            period_kind,
            used_pct: Some(used_pct),
            resets_at_ms: Some(resets_at_ms),
            event_time_ms: Some(event_time_ms),
            event_time_trusted: true,
            ingested_at_ms: NOW,
            source_kind: QuotaSourceKind::LocalLogSession,
            account_confirmed: true,
        }
    }

    fn summaries(
        store: &StoreHandle,
        local_id: &str,
        local_name: &str,
    ) -> Vec<DeviceSyncSummaryDto> {
        store
            .query_device_summaries(
                NOW,
                NOW - HOUR_MS,
                NOW + HOUR_MS,
                NOW - 12 * HOUR_MS,
                NOW + 12 * HOUR_MS,
                Some(CODEX),
                LocalDeviceMeta {
                    device_id: local_id.into(),
                    device_name: local_name.into(),
                    last_synced_at_ms: NOW,
                },
            )
            .unwrap()
    }

    #[test]
    fn manifest_survives_old_files_and_restores_across_stores() {
        let root = TestDir::new();
        let cfg = root.config("Shared");
        let peer = StoreHandle::open_in_memory().unwrap();
        let local = StoreHandle::open_in_memory().unwrap();
        let mut peer_rt = SyncRuntimeState::new("peer".into(), 2, 0);
        let mut runtime = SyncRuntimeState::new("local".into(), 1, 0);
        seed_local(&peer, "usage", 40, NOW - 1, vec![]);
        let devices = sync_folder_once(&cfg, &mut peer_rt, &peer, &[], NOW, false)
            .unwrap()
            .active_watch_dir
            .unwrap();
        sync_folder_once(&cfg, &mut runtime, &local, &[], NOW, false).unwrap();
        let manifest = devices.parent().unwrap().join(RETIREMENTS);
        assert!(retire_device(&cfg, &runtime, &local, &[], "local", "", NOW).is_err());
        retire_device(&cfg, &runtime, &local, &[], "peer", "replaced", NOW).unwrap();
        let retired = fs::read(&manifest).unwrap();
        let mut third = SyncRuntimeState::new("third".into(), 1, 0);
        let fresh = StoreHandle::open_in_memory().unwrap();
        sync_folder_once(&cfg, &mut third, &fresh, &[], NOW + 1, false).unwrap();
        let rows = summaries(&fresh, "third", "Third");
        let row = rows.iter().find(|d| d.device_id == "peer").unwrap();
        assert!(row.retired && !row.same_machine_candidate);
        assert_eq!((row.total_tokens, row.selected_range_tokens), (40, 0));
        fs::remove_file(&manifest).unwrap();
        sync_folder_once(&cfg, &mut third, &fresh, &[], NOW + 2, false).unwrap();
        assert_eq!(fs::read(&manifest).unwrap(), retired);
        restore_device(&cfg, &runtime, &local, &[], "peer", NOW - 1).unwrap();
        let restored = fs::read(&manifest).unwrap();
        sync_folder_once(&cfg, &mut third, &fresh, &[], NOW + 3, false).unwrap();
        fs::write(&manifest, retired).unwrap();
        sync_folder_once(&cfg, &mut third, &fresh, &[], NOW + 4, false).unwrap();
        assert_eq!(fs::read(&manifest).unwrap(), restored);
        let row = summaries(&fresh, "third", "Third")
            .into_iter()
            .find(|d| d.device_id == "peer")
            .unwrap();
        assert!(!row.retired);
        assert_eq!(row.selected_range_tokens, 40);
        assert_eq!(
            row.same_machine_candidate,
            local_machine_hint(&cfg.group_id).is_some()
        );
    }

    #[test]
    fn claim_commits_higher_generation_and_retires_previous_identity() {
        let root = TestDir::new();
        let data = TestDir::new();
        let path = data.0.join("config.json");
        fs::write(
            &path,
            br#"{"device_id":"temporary","sync_generation":3,"sync_seq":15}"#,
        )
        .unwrap();
        let mut state = crate::config_store::load_state(&path);
        let cfg = root.config("Local");
        state.config.folder_sync = cfg.clone();
        save_state(&path, &state).unwrap();
        let identity_path = path.with_file_name("device-identity.json");
        let mut runtime =
            SyncRuntimeState::from_disk("temporary".into(), 3, 15, identity_path.clone(), false);
        let store = StoreHandle::open_in_memory().unwrap();
        let peer = StoreHandle::open_in_memory().unwrap();
        let mut old = SyncRuntimeState::new("old".into(), 5, 90);
        let devices = sync_folder_once(&cfg, &mut old, &peer, &[], NOW, false)
            .unwrap()
            .active_watch_dir
            .unwrap();
        let snapshot = devices.join("old").join(SNAPSHOT_FILENAME);
        let stale = fs::read(&snapshot).unwrap();
        old.generation = 9;
        old.last_content_fp = None;
        sync_folder_once(&cfg, &mut old, &peer, &[], NOW + 1, true).unwrap();
        sync_folder_once(&cfg, &mut runtime, &store, &[], NOW + 2, true).unwrap();
        fs::write(&snapshot, stale).unwrap();
        for invalid in ["temporary", "../old", "absent"] {
            assert!(claim_device(
                invalid,
                &mut state,
                &path,
                &mut runtime,
                &store,
                &[],
                NOW + 3
            )
            .is_err());
        }
        // Settings saved while the request was queued must survive the identity switch.
        let mut latest = state.clone();
        latest.config.overlay_opacity_pct = 63;
        save_state(&path, &latest).unwrap();
        claim_device("old", &mut state, &path, &mut runtime, &store, &[], NOW + 4).unwrap();
        assert_eq!(
            (
                state.device_id.as_str(),
                state.sync_generation,
                state.sync_seq
            ),
            ("old", 10, 0)
        );
        let on_disk = DeviceIdentity::load(&identity_path).unwrap().unwrap();
        assert_eq!(
            (
                on_disk.device_id.as_str(),
                on_disk.sync_generation,
                on_disk.sync_seq
            ),
            ("old", 10, 0)
        );
        assert!(on_disk.pending_claim.is_none());
        let mirror: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(mirror["device_id"], "old");
        assert_eq!(mirror["config"]["overlay_opacity_pct"], 63);
        assert_eq!(mirror["sync_generation"], 10);
        assert_eq!(mirror["sync_seq"], 0);
        let published = decode_snapshot(&fs::read(&snapshot).unwrap()).unwrap();
        assert_eq!(
            (published.payload.generation, published.payload.seq),
            (10, 0)
        );
        let entries = summaries(&store, "old", "Old");
        assert_eq!(entries.iter().filter(|d| d.device_id == "old").count(), 1);
        assert!(entries
            .iter()
            .any(|d| d.device_id == "temporary" && d.retired));
    }

    #[test]
    fn hints_are_separate_from_v1_and_match_only_within_the_group() {
        fn hint(group: &str) -> Option<String> {
            crate::device_identity::machine_hint(group, "12345678-1234-5678-9abc-123456789abc")
        }
        let root = TestDir::new();
        let cfg = root.config("Shared");
        let peer = StoreHandle::open_in_memory().unwrap();
        let store = StoreHandle::open_in_memory().unwrap();
        let mut other = SyncRuntimeState::new("peer".into(), 1, 0);
        let mut rt = SyncRuntimeState::new("local".into(), 1, 0);
        let devices = sync_with_hint(&cfg, &mut other, &peer, &[], NOW, true, hint)
            .unwrap()
            .active_watch_dir
            .unwrap();
        let dir = devices.join("peer");
        let published = fs::read(dir.join(SNAPSHOT_FILENAME)).unwrap();
        let strict = decode_snapshot(&published).unwrap();
        assert!(strict.validate().is_ok());
        assert!(!String::from_utf8(published).unwrap().contains("machine"));
        let sidecar = dir.join(MACHINE_HINT);
        let side: serde_json::Value = serde_json::from_slice(&fs::read(&sidecar).unwrap()).unwrap();
        assert_eq!(
            side,
            serde_json::json!({"machine_hint":hint("shared").unwrap()})
        );
        let mut scan = || {
            sync_with_hint(&cfg, &mut rt, &store, &[], NOW + 1, true, hint).unwrap();
            summaries(&store, "local", "Local")
                .into_iter()
                .find(|d| d.device_id == "peer")
                .unwrap()
                .same_machine_candidate
        };
        assert!(scan());
        fs::write(
            &sidecar,
            serde_json::json!({"machine_hint":hint("other").unwrap()}).to_string(),
        )
        .unwrap();
        assert!(!scan());
        fs::remove_file(&sidecar).unwrap();
        assert!(!scan());
    }

    #[test]
    fn restart_finishes_claim_after_identity_commit_and_reserved_sequence() {
        let root = TestDir::new();
        let data = TestDir::new();
        let cfg = root.config("Home");
        let path = data.0.join("config.json");
        let mut state = crate::config_store::load_state(&path);
        let previous = state.device_id.clone();
        state.config.folder_sync = cfg.clone();
        save_state(&path, &state).unwrap();
        let id_path = path.with_file_name("device-identity.json");
        let mut id = DeviceIdentity::load(&id_path).unwrap().unwrap();
        id.device_id = "claimed".into();
        id.sync_generation = 10;
        id.sync_seq = 0;
        id.pending_claim = Some(PendingClaim {
            updated_at_ms: NOW,
            previous_device_id: previous.clone(),
            group_id: "shared".into(),
            first_sequence_reserved: true,
        });
        id.save(&id_path).unwrap();
        let recovered = crate::config_store::load_state(&path);
        assert_eq!(recovered.device_id, "claimed");
        let mut rt =
            SyncRuntimeState::from_disk(recovered.device_id, 10, 0, id_path.clone(), false);
        let store = StoreHandle::open_in_memory().unwrap();
        let result = sync_folder_once(&cfg, &mut rt, &store, &[], NOW + 1, false).unwrap();
        assert!(result.published);
        let id = DeviceIdentity::load(&id_path).unwrap().unwrap();
        assert!(id.pending_claim.is_none());
        assert_eq!(id.sync_seq, 1);
        let mirror: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(mirror["sync_seq"], 1);
        assert!(summaries(&store, "claimed", "Home")
            .iter()
            .any(|d| d.device_id == previous && d.retired));
    }

    #[cfg(windows)]
    #[test]
    fn failed_identity_replacement_preserves_published_snapshot() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = TestDir::new();
        let data = TestDir::new();
        let cfg = root.config("Home");
        let config_path = data.0.join("config.json");
        let state = crate::config_store::load_state(&config_path);
        let path = config_path.with_file_name("device-identity.json");
        let mut runtime =
            SyncRuntimeState::from_disk(state.device_id.clone(), 1, 0, path.clone(), false);
        let store = StoreHandle::open_in_memory().unwrap();
        let first = sync_folder_once(&cfg, &mut runtime, &store, &[], NOW, true).unwrap();
        assert!(first.published);
        let snapshot = first
            .active_watch_dir
            .unwrap()
            .join(state.device_id)
            .join(SNAPSHOT_FILENAME);
        let bytes = fs::read(&snapshot).unwrap();
        let held = File::options()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        seed_local(&store, "new", 24, NOW - 1, vec![]);
        let blocked = sync_folder_once(&cfg, &mut runtime, &store, &[], NOW + 1, true).unwrap();
        assert!(!blocked.published && blocked.publication_error.is_some());
        assert_eq!(fs::read(&snapshot).unwrap(), bytes);
        drop(held);
        assert!(
            sync_folder_once(&cfg, &mut runtime, &store, &[], NOW + 2, true)
                .unwrap()
                .published
        );
    }

    #[test]
    fn publication_requires_durable_identity_but_import_continues() {
        let root = TestDir::new();
        let data = TestDir::new();
        let cfg = root.config("Local");
        let peer = StoreHandle::open_in_memory().unwrap();
        let store = StoreHandle::open_in_memory().unwrap();
        let mut other = SyncRuntimeState::new("other".into(), 1, 0);
        let devices = sync_folder_once(&cfg, &mut other, &peer, &[], NOW, true)
            .unwrap()
            .active_watch_dir
            .unwrap();
        let mut runtime =
            SyncRuntimeState::from_disk("local".into(), 1, 0, data.0.join("missing"), false);
        let result = sync_folder_once(&cfg, &mut runtime, &store, &[], NOW, true).unwrap();
        assert!(!result.published && result.publication_error.is_some());
        assert_eq!(result.imported_peers, 1);
        assert!(!devices.join("local").join(SNAPSHOT_FILENAME).exists());
    }

    #[test]
    fn two_devices_merge_usage_quotas_and_summaries() {
        let dir = TestDir::new();
        let home = StoreHandle::open_in_memory().unwrap();
        let office = StoreHandle::open_in_memory().unwrap();
        let home_cfg = dir.config("家里");
        let office_cfg = dir.config("工位");
        let mut home_rt = SyncRuntimeState::new("home".into(), 1, 0);
        let mut office_rt = SyncRuntimeState::new("office".into(), 1, 0);
        let five_hour = QuotaPeriodKind::FiveHour;
        let weekly = QuotaPeriodKind::Weekly;
        let five_hour_reset = NOW + 2 * HOUR_MS;
        let weekly_reset = NOW + 4 * 24 * HOUR_MS;
        seed_local(
            &home,
            "home-turn",
            12,
            NOW - 2_000,
            vec![
                quota(five_hour, NOW - 2_000, five_hour_reset, 42.5),
                quota(weekly, NOW - 3_000, weekly_reset, 21.5),
            ],
        );
        seed_local(
            &office,
            "office-turn",
            30,
            NOW - 1_000,
            vec![
                quota(five_hour, NOW - 3_000, five_hour_reset, 35.5),
                quota(weekly, NOW - 2_000, weekly_reset, 28.5),
            ],
        );

        let first = sync_folder_once(&home_cfg, &mut home_rt, &home, &[], NOW, false).unwrap();
        assert!(first.published);
        assert_eq!(first.imported_peers, 0);
        let second =
            sync_folder_once(&office_cfg, &mut office_rt, &office, &[], NOW, false).unwrap();
        assert!(second.published);
        assert_eq!(second.imported_peers, 1);
        let third = sync_folder_once(&home_cfg, &mut home_rt, &home, &[], NOW + 1, false).unwrap();
        assert!(!third.published);
        assert_eq!(third.imported_peers, 1);
        assert_eq!(third.active_watch_dir, first.active_watch_dir);

        for (store, id, name) in [(&home, "home", "家里"), (&office, "office", "工位")] {
            let usage = store
                .query_merged_exact_range(
                    NOW - HOUR_MS,
                    NOW + HOUR_MS,
                    Some(CODEX),
                    DeviceScope::All,
                )
                .unwrap();
            assert_eq!(usage.aggregate.metrics.total_tokens, 42);
            assert_eq!(usage.aggregate.metrics.request_count, 2);
            let quotas = store.query_merged_quotas(Some(CODEX), name, NOW).unwrap();
            assert_eq!(quotas.len(), 2);
            for (period, pct, reset, source) in [
                (five_hour, 42.5, five_hour_reset, "家里"),
                (weekly, 28.5, weekly_reset, "工位"),
            ] {
                let result = quotas
                    .iter()
                    .find(|q| q.observation.period_kind == period)
                    .unwrap();
                assert_eq!(result.observation.used_pct, Some(pct));
                assert_eq!(result.observation.resets_at_ms, Some(reset));
                assert_eq!(result.source_device_name.as_deref(), Some(source));
            }
            let devices = summaries(store, id, name);
            assert_eq!(devices.len(), 2);
            for (expected_id, expected_name, tokens) in [("home", "家里", 12), ("office", "工位", 30)] {
                let device = devices.iter().find(|d| d.device_id == expected_id).unwrap();
                assert_eq!(device.device_name, expected_name);
                assert_eq!(device.today_tokens, tokens);
                assert_eq!(device.selected_range_tokens, tokens);
                assert_eq!(device.last_synced_at_ms, NOW);
                assert_eq!(device.is_local, expected_id == id);
                let status = if expected_id == id {
                    DeviceSyncStatus::Local
                } else {
                    DeviceSyncStatus::Synced
                };
                assert_eq!(device.status, status);
            }
        }
    }

    #[test]
    fn unchanged_content_is_idle_and_force_bypasses_the_throttle() {
        let dir = TestDir::new();
        let store = StoreHandle::open_in_memory().unwrap();
        let cfg = dir.config("Home");
        let mut runtime = SyncRuntimeState::new("home".into(), 2, 10);
        let first = sync_folder_once(&cfg, &mut runtime, &store, &[], NOW, false).unwrap();
        assert!(first.published && first.seq_advanced);
        assert_eq!(first.published_at_ms, Some(NOW));
        assert_eq!(runtime.seq, 11);
        let path = first
            .active_watch_dir
            .unwrap()
            .join("home")
            .join(SNAPSHOT_FILENAME);
        let original = fs::read(&path).unwrap();
        let mtime = fs::metadata(&path).unwrap().modified().unwrap();

        let idle = sync_folder_once(&cfg, &mut runtime, &store, &[], NOW + 1, false).unwrap();
        assert!(!idle.published && !idle.seq_advanced);
        assert_eq!(idle.published_at_ms, Some(NOW));
        assert_eq!(runtime.seq, 11);
        seed_local(&store, "changed", 12, NOW - 1, Vec::new());
        let throttled =
            sync_folder_once(&cfg, &mut runtime, &store, &[], NOW + 29_999, false).unwrap();
        assert!(!throttled.published && !throttled.seq_advanced);
        assert_eq!(runtime.seq, 11);
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), mtime);

        let forced = sync_folder_once(&cfg, &mut runtime, &store, &[], NOW + 29_999, true).unwrap();
        assert!(forced.published && forced.seq_advanced);
        assert_eq!(runtime.seq, 12);
        assert_eq!(forced.published_at_ms, Some(NOW + 29_999));
        let bytes = fs::read(&path).unwrap();
        let snap: DeviceSyncSnapshot = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(snap.payload.seq, runtime.seq);
        assert_eq!(snap.payload_sha256, payload_sha256(&snap.payload).unwrap());
        assert_eq!(snap.payload.hourly_buckets[0].metrics.total_tokens, 12);

        let forced_idle =
            sync_folder_once(&cfg, &mut runtime, &store, &[], NOW + 30_000, true).unwrap();
        assert!(!forced_idle.published);
        assert_eq!(runtime.seq, 12);
        assert_eq!(fs::read(&path).unwrap(), bytes);

        fs::remove_file(&path).unwrap();
        let missing =
            sync_folder_once(&cfg, &mut runtime, &store, &[], NOW + 30_001, false).unwrap();
        assert!(missing.published && missing.seq_advanced);
        assert_eq!(runtime.seq, 13);

        seed_local(&store, "another-turn", 8, NOW - 2, Vec::new());
        let ready_at = NOW + 30_001 + MIN_PUBLISH_INTERVAL_MS;
        let ready = sync_folder_once(&cfg, &mut runtime, &store, &[], ready_at, false).unwrap();
        assert!(ready.published && ready.seq_advanced);
        assert_eq!(ready.published_at_ms, Some(ready_at));
        assert_eq!(runtime.seq, 14);
    }

    #[test]
    fn ignores_conflict_artifacts_and_quarantines_a_bad_digest() {
        let dir = TestDir::new();
        let local = StoreHandle::open_in_memory().unwrap();
        let peer = StoreHandle::open_in_memory().unwrap();
        let local_cfg = dir.config("Home");
        let peer_cfg = dir.config("Office");
        let mut local_rt = SyncRuntimeState::new("home".into(), 1, 0);
        let mut peer_rt = SyncRuntimeState::new("office".into(), 1, 0);
        seed_local(&peer, "peer-turn", 40, NOW - 1, Vec::new());
        let published = sync_folder_once(&peer_cfg, &mut peer_rt, &peer, &[], NOW, false).unwrap();
        let devices_dir = published.active_watch_dir.unwrap();
        let peer_dir = devices_dir.join("office");
        for name in ["snapshot-v1_冲突文件_xxx.json", "snapshot-v1.json.tmp"] {
            fs::write(peer_dir.join(name), b"invalid").unwrap();
        }
        let wrong_case_dir = devices_dir.join("wrong-case");
        fs::create_dir(&wrong_case_dir).unwrap();
        fs::write(wrong_case_dir.join("SNAPSHOT-V1.JSON"), b"invalid").unwrap();
        let first = sync_folder_once(&local_cfg, &mut local_rt, &local, &[], NOW, false).unwrap();
        assert_eq!(first.imported_peers, 1);
        assert_eq!(first.peer_errors, 0);

        let path = peer_dir.join(SNAPSHOT_FILENAME);
        let good = fs::read(&path).unwrap();
        let mut tampered: DeviceSyncSnapshot = serde_json::from_slice(&good).unwrap();
        let first_digit = if tampered.payload_sha256.starts_with('0') {
            "1"
        } else {
            "0"
        };
        tampered.payload_sha256.replace_range(..1, first_digit);
        fs::write(&path, serde_json::to_vec(&tampered).unwrap()).unwrap();
        let mut extra_rt = SyncRuntimeState::new("laptop".into(), 1, 0);
        sync_folder_once(&peer_cfg, &mut extra_rt, &peer, &[], NOW + 1, false).unwrap();

        let checked =
            sync_folder_once(&local_cfg, &mut local_rt, &local, &[], NOW + 2, false).unwrap();
        assert_eq!(checked.peer_errors, 1);
        assert_eq!(checked.imported_peers, 1);
        let devices = summaries(&local, "home", "Home");
        assert_eq!(devices.len(), 4);
        assert!(devices.iter().any(|d| d.device_id == "wrong-case" && d.empty_or_orphan_hint));
        let office = devices.iter().find(|d| d.device_id == "office").unwrap();
        assert_eq!(office.status, DeviceSyncStatus::Error);
        assert_eq!(office.selected_range_tokens, 40);
        let laptop = devices.iter().find(|d| d.device_id == "laptop").unwrap();
        assert_eq!(laptop.status, DeviceSyncStatus::Synced);

        fs::remove_file(&path).unwrap();
        let absent =
            sync_folder_once(&local_cfg, &mut local_rt, &local, &[], NOW + 3, false).unwrap();
        assert_eq!(absent.unchanged_peers, 1);
        assert_eq!(absent.peer_errors, 0);
        assert_eq!(summaries(&local, "home", "Home").len(), 4);
        fs::write(&path, good).unwrap();
        let restored =
            sync_folder_once(&local_cfg, &mut local_rt, &local, &[], NOW + 4, false).unwrap();
        assert_eq!(restored.unchanged_peers, 2);
        assert_eq!(restored.peer_errors, 0);
        let devices = summaries(&local, "home", "Home");
        let office = devices.iter().find(|d| d.device_id == "office").unwrap();
        assert_eq!(office.status, DeviceSyncStatus::Synced);

        let laptop_dir = devices_dir.join("laptop");
        fs::remove_file(laptop_dir.join(SNAPSHOT_FILENAME)).unwrap();
        if laptop_dir.join(MACHINE_HINT).exists() { fs::remove_file(laptop_dir.join(MACHINE_HINT)).unwrap(); }
        fs::remove_dir(laptop_dir).unwrap();
        let pruned =
            sync_folder_once(&local_cfg, &mut local_rt, &local, &[], NOW + 5, false).unwrap();
        assert_eq!(pruned.unchanged_peers, 1);
        assert_eq!(summaries(&local, "home", "Home").len(), 3);

        let disabled = sync_folder_once(
            &FolderSyncConfig::default(),
            &mut local_rt,
            &local,
            &[],
            NOW + 6,
            false,
        )
        .unwrap();
        assert_eq!(disabled.active_watch_dir, None);
        assert_eq!(local_rt.last_content_fp, None);
        assert_eq!(local_rt.last_published_at_ms, None);
        assert_eq!(local_rt.seq, 1);
        assert_eq!(summaries(&local, "home", "Home").len(), 1);
    }

    #[test]
    fn protected_directory_and_its_ancestors_and_descendants_are_rejected() {
        let dir = TestDir::new();
        let protected = dir.0.join("Private");
        let child = protected.join("Child");
        fs::create_dir_all(&child).unwrap();
        let forbidden = [protected.clone()];
        for path in [&protected, &child, &dir.0] {
            assert!(
                validate_sync_root(path, &forbidden).is_err(),
                "{}",
                path.display()
            );
        }
        let forbidden_missing = [protected.join("not-created")];
        assert!(validate_sync_root(&protected, &forbidden_missing).is_err());
        let normalized = [child.join("..").join(".")];
        assert!(validate_sync_root(&protected, &normalized).is_err());
        #[cfg(windows)]
        {
            let alternative = protected
                .to_str()
                .unwrap()
                .to_uppercase()
                .replace('\\', "/");
            assert!(validate_sync_root(&child, &[PathBuf::from(alternative)]).is_err());
            let verbatim = fs::canonicalize(&protected).unwrap();
            assert!(validate_sync_root(&child, &[verbatim]).is_err());
        }
        let sibling = dir.0.join("Private-copy");
        fs::create_dir(&sibling).unwrap();
        assert_eq!(validate_sync_root(&sibling, &forbidden).unwrap(), sibling);
        let file = dir.0.join("file");
        fs::write(&file, b"data").unwrap();
        assert!(validate_sync_root(&file, &[]).is_err());
    }

    #[test]
    fn account_metadata_and_bucket_scopes_participate_in_snapshot_hashes() {
        use tokenpulse_core_domain::{
            accounts::AccountProfile,
            sync::SYNC_SNAPSHOT_VERSION_V2,
        };
        let store = StoreHandle::open_in_memory().unwrap();
        seed_local(&store, "turn", 8, NOW - 1, vec![]);
        let mut payload = store.export_local_sync_payload(ExportSyncParams {
            group_id: "shared".into(), device_id: "peer".into(), device_name: "Office".into(),
            generation: 1, seq: 2, now_ms: NOW, window_days: SYNC_WINDOW_DAYS, include_credits: true,
        }).unwrap();
        let id = "codex:0123456789abcdef";
        payload.schema_version = SYNC_SNAPSHOT_VERSION_V2;
        payload.accounts.push(AccountProfile::observed(id.into(), Some("a***@example.com".into()),
            Some("Plus".into()), NOW).unwrap());
        let before_assignment = content_fingerprint(&payload).unwrap();
        payload.hourly_buckets[0].account_id = Some(id.into());
        let assigned = content_fingerprint(&payload).unwrap();
        assert_ne!(assigned, before_assignment);
        payload.accounts[0].alias = Some("Work".into());
        payload.accounts[0].alias_updated_at_ms = NOW + 1;
        assert_ne!(content_fingerprint(&payload).unwrap(), assigned);
        let snap = DeviceSyncSnapshot { payload_sha256: payload_sha256(&payload).unwrap(), payload };
        let bytes = serde_json::to_vec_pretty(&snap).unwrap();
        assert_eq!(checked_snapshot(&bytes, "peer", "shared").unwrap(), snap);
    }

    #[test]
    fn snapshot_digest_preserves_fractional_quota_values() {
        let store = StoreHandle::open_in_memory().unwrap();
        let observation = quota(QuotaPeriodKind::FiveHour, NOW - 1, NOW + HOUR_MS, 42.5);
        seed_local(&store, "turn", 8, NOW - 1, vec![observation]);
        let mut payload = store
            .export_local_sync_payload(ExportSyncParams {
                group_id: "shared".into(),
                device_id: "peer".into(),
                device_name: "Office".into(),
                generation: 1,
                seq: 2,
                now_ms: NOW,
                window_days: SYNC_WINDOW_DAYS,
                include_credits: false,
            })
            .unwrap();
        payload.quotas[0].used_pct = Some(92.16869626538423);
        let content = content_fingerprint(&payload).unwrap();
        let digest = payload_sha256(&payload).unwrap();
        let snap = DeviceSyncSnapshot {
            payload,
            payload_sha256: digest.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&snap).unwrap();
        let decoded = decode_snapshot(&bytes).unwrap();
        assert_eq!(decoded, snap);
        assert_eq!(payload_sha256(&decoded.payload).unwrap(), digest);
        let mut changed = decoded.payload;
        changed.exported_at_ms += 1;
        changed.seq += 1;
        changed.generation += 1;
        assert_eq!(content_fingerprint(&changed).unwrap(), content);
        assert_ne!(payload_sha256(&changed).unwrap(), digest);
        changed.quotas[0].used_pct = Some(92.16869626538424);
        assert_ne!(content_fingerprint(&changed).unwrap(), content);
    }
}
