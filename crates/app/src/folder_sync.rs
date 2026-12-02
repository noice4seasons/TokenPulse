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
        DeviceSyncSnapshot, SyncCacheCandidate, SyncCreditObservation, SyncHourlyBucket,
        SyncQuotaObservation, SyncSnapshotPayload,
    },
};
use tokenpulse_provider_codex::validate_safe_local_path;
use tokenpulse_store_sqlite::{ExportSyncParams, RemoteImportOutcome, StoreHandle};

use crate::config_store::{atomic_write, default_device_name};

pub const SNAPSHOT_FILENAME: &str = "snapshot-v1.json";
pub const MAX_SNAPSHOT_BYTES: u64 = 4 * 1024 * 1024;
pub const MIN_PUBLISH_INTERVAL_MS: i64 = 30_000;
pub const SYNC_WINDOW_DAYS: u32 = 31;

#[derive(Debug, Clone)]
pub struct SyncRuntimeState {
    pub device_id: String,
    pub generation: u64,
    pub seq: u64,
    pub last_content_fp: Option<String>,
    pub last_published_at_ms: Option<i64>,
}

impl SyncRuntimeState {
    pub fn new(device_id: String, generation: u64, seq: u64) -> Self {
        Self {
            device_id,
            generation,
            seq,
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
    pub active_watch_dir: Option<PathBuf>,
}

pub fn validate_sync_root(candidate: &Path, forbidden_roots: &[PathBuf]) -> Result<PathBuf, String> {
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
    })
}

fn is_safe_device_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn ensure_local_dir(root: &Path, path: &Path) -> Result<PathBuf, String> {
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

fn snapshot_file(root: &Path, path: &Path) -> Result<Option<PathBuf>, String> {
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

fn import_peer(
    devices_dir: &Path,
    peer_dir: &Path,
    peer_id: &str,
    group_id: &str,
    store: &StoreHandle,
    now_ms: i64,
) -> Result<Option<RemoteImportOutcome>, String> {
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

    let snap = decode_snapshot(&bytes)?;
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
    store
        .upsert_remote_sync_snapshot(snap, now_ms)
        .map(Some)
        .map_err(|e| e.to_string())
}

pub fn sync_folder_once(
    config: &FolderSyncConfig,
    runtime: &mut SyncRuntimeState,
    store: &StoreHandle,
    forbidden_roots: &[PathBuf],
    now_ms: i64,
    force_publish: bool,
) -> Result<FolderSyncOutcome, String> {
    let cfg = config.clone().sanitized();
    let Some(dir) = cfg.sync_dir.as_deref().filter(|_| cfg.enabled) else {
        store.clear_remote_peers().map_err(|e| e.to_string())?;
        runtime.last_content_fp = None;
        runtime.last_published_at_ms = None;
        return Ok(FolderSyncOutcome::default());
    };

    let sync_root = validate_sync_root(Path::new(dir), forbidden_roots)?;
    if !is_safe_device_id(&runtime.device_id) {
        return Err("invalid local sync device_id".into());
    }
    let groups_dir = ensure_local_dir(&sync_root, &sync_root.join("groups"))?;
    let group_dir = ensure_local_dir(&sync_root, &groups_dir.join(&cfg.group_id))?;
    let devices_dir = ensure_local_dir(&sync_root, &group_dir.join("devices"))?;
    let my_dir = devices_dir.join(&runtime.device_id);
    let device_snapshot_path = my_dir.join(SNAPSHOT_FILENAME);

    let device_name = if cfg.device_name.is_empty() {
        default_device_name()
    } else {
        cfg.device_name
    };
    let next_seq = runtime.seq.saturating_add(1);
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

    let mut outcome = FolderSyncOutcome::default();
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
        atomic_write(&my_dir.join(SNAPSHOT_FILENAME), &bytes).map_err(|e| e.to_string())?;
        runtime.seq = next_seq;
        runtime.last_content_fp = Some(fp);
        runtime.last_published_at_ms = Some(now_ms);
        outcome.published = true;
        outcome.seq_advanced = true;
    }

    let mut present_device_ids = Vec::new();
    let mut recording_error = None;
    for entry in fs::read_dir(&devices_dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let Ok(peer_id) = entry.file_name().into_string() else {
            continue;
        };
        if peer_id == runtime.device_id || !is_safe_device_id(&peer_id) {
            continue;
        }
        let Ok(peer_dir) = validate_safe_local_path(&devices_dir, &entry.path()) else {
            continue;
        };
        if !peer_dir.is_dir() {
            continue;
        }
        let imported = import_peer(&devices_dir, &peer_dir, &peer_id, &cfg.group_id, store, now_ms);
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
        present_device_ids.push(peer_id);
    }
    store
        .prune_remote_peers(&cfg.group_id, &present_device_ids)
        .map_err(|e| e.to_string())?;
    if let Some(error) = recording_error {
        return Err(error);
    }

    outcome.published_at_ms = runtime.last_published_at_ms;
    outcome.active_watch_dir = Some(devices_dir);
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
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
                let path = env::temp_dir()
                    .join(format!("tokenpulse-sync-{}-{seq}", std::process::id()));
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
                    pricing_precision: PricingPrecision::Exact { rule_id: "rule".into() },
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
    fn project_notes_privacy_isolation() {
        use crate::{config_store::{AppPaths,load_state},project_notes_store::*};
        use tokenpulse_core_domain::project_notes::*;
        use tokenpulse_store_sqlite::{export,ExportFormat};
        let app=TestDir::new();
        let provider=TestDir::new();
        let shared=TestDir::new();
        let note="PROJECT_NOTE_SENTINEL_7493";
        let credential="PROVIDER_CREDENTIAL_SENTINEL_0834";
        fs::write(provider.0.join("auth.json"),format!(r#"{{"access_token":"{credential}"}}"#)).unwrap();
        let paths=AppPaths::in_directory(app.0.clone()).unwrap();
        let _state=load_state(&paths.config_path);
        let mut notes=load_project_notes(&paths.project_notes_path).unwrap();
        let drafts=parse_project_notes_input(&format!("name: {note}\nnext: test")).unwrap();
        apply_imported_drafts(&mut notes,drafts,1).unwrap();
        save_project_notes(&paths.project_notes_path,&notes).unwrap();
        let saved=fs::read_to_string(&paths.project_notes_path).unwrap();
        assert!(saved.contains(note));assert!(!saved.contains(credential));
        let store=StoreHandle::open(&paths.db_path).unwrap();
        fs::create_dir(provider.0.join("sessions")).unwrap();
        fs::write(provider.0.join("sessions/privacy.jsonl"),
            format!(r#"{{"type":"response_item","payload":{{"type":"message","content":[{{"text":"{credential}"}}]}}}}"#)).unwrap();
        let roots=tokenpulse_provider_codex::CodexRoots::new(provider.0.clone());
        let scan=crate::pipeline::sync_codex_once(&roots,&store,NOW,false,
            crate::pipeline::ScanScope{paths:None,cancelled:&||false}).unwrap();
        assert_eq!(scan.scanned_files,1);
        seed_local(&store,"privacy-turn",12,NOW-10,vec![]);
        let range=store.query_merged_exact_range(NOW-HOUR_MS,NOW+1,None,DeviceScope::All).unwrap();
        for format in [ExportFormat::Json,ExportFormat::Csv] {
            assert!(!export(&range,format).unwrap().contains(note));
        }
        let mut runtime=SyncRuntimeState::new("local".into(),1,0);
        assert!(sync_folder_once(&shared.config("test"),&mut runtime,&store,&[app.0.clone()],NOW,true).unwrap().published);
        let shard=shared.0.join("groups/shared/devices/local").join(SNAPSHOT_FILENAME);
        assert!(!fs::read_to_string(shard).unwrap().contains(note));
        assert!(!fs::read_to_string(&paths.project_notes_path).unwrap().contains(credential));
        for entry in fs::read_dir(&app.0).unwrap() {
            let path=entry.unwrap().path();
            if path!=paths.project_notes_path && path.is_file(){
                assert!(!fs::read(path).unwrap().windows(note.len()).any(|s|s==note.as_bytes()));
            }
        }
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
        assert_eq!(devices.len(), 3);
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
        assert_eq!(summaries(&local, "home", "Home").len(), 3);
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
        fs::remove_dir(laptop_dir).unwrap();
        let pruned =
            sync_folder_once(&local_cfg, &mut local_rt, &local, &[], NOW + 5, false).unwrap();
        assert_eq!(pruned.unchanged_peers, 1);
        assert_eq!(summaries(&local, "home", "Home").len(), 2);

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
