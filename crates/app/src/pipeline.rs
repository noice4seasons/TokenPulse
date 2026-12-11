use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    fmt::Display,
    io,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tokenpulse_core_domain::{
    accounts::{account_from_scope, account_scope, derive_ag_account_id, AccountProfile},
    dto::DashboardSnapshotDto,
    models::{ProviderId, UsageEntry, UsageMetrics},
    quota::{CreditObservation, QuotaObservation},
};
use tokenpulse_provider_antigravity::{
    statusline::{self, SnapshotStamp},
    AntigravityRoots, AntigravityScanner, DualTrackCheckpoint as AgDualTrackCheckpoint,
    VerificationMode,
};
use tokenpulse_provider_codex::{
    read_default_service_tier, scan_file, validate_safe_local_path, CodexRoots,
    DualTrackCheckpoint, ScanOptions,
};
use tokenpulse_store_sqlite::{
    export, CommitBatch, CommitMode, CommitOutcome, ExportFormat, SourceState, StoreHandle,
    TimeZoneSpec,
};

fn err(e: impl Display) -> String {
    e.to_string()
}

#[derive(Default, Debug, Serialize)]
pub struct SyncSummary {
    pub discovered_files: usize,
    pub scanned_files: usize,
    pub checkpoint_writes: usize,
    pub committed_entries: usize,
    pub file_errors: usize,
    #[serde(skip)]
    pub observations_written: bool,
    pub skipped_stale: usize,
    pub max_validation_bytes_read: u64,
    pub total_validation_bytes_read: u64,
    pub total_payload_bytes_read: u64,
    pub rebased_files: usize,
    pub files_with_gaps: usize,
    pub elapsed_ms: u128,
    pub service_tier: Option<String>,
    #[serde(skip)]
    pub finished_replies: Vec<(String, i64)>,
}

impl SyncSummary {
    fn record_file_error(&mut self, path: &Path, error: impl Display) {
        self.file_errors += 1;
        eprintln!("TokenPulse: skipping {}: {error}", path.display());
    }

    fn file_result<T, E: Display>(&mut self, path: &Path, result: Result<T, E>) -> Option<T> {
        result.map_err(|e| self.record_file_error(path, e)).ok()
    }
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub struct ScanScope<'a> {
    pub paths: Option<&'a BTreeSet<PathBuf>>,
    pub cancelled: &'a dyn Fn() -> bool,
}

impl ScanScope<'_> {
    fn all() -> Self {
        Self {
            paths: None,
            cancelled: &|| false,
        }
    }
    fn files<T>(
        &self,
        summary: &mut SyncSummary,
        discover: impl FnOnce() -> io::Result<Vec<T>>,
        describe: impl Fn(&Path) -> io::Result<T>,
    ) -> io::Result<Vec<T>> {
        let Some(paths) = self.paths else {
            return discover();
        };
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            if (self.cancelled)() {
                break;
            }
            match describe(path) {
                Ok(file) => files.push(file),
                // A notification can outlive a file or refer to an inadmissible path.
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::NotFound
                            | io::ErrorKind::NotADirectory
                            | io::ErrorKind::InvalidInput
                    ) => {}
                Err(e) => summary.record_file_error(path, e),
            }
        }
        Ok(files)
    }
}

fn unchanged_tail(batch: &CommitBatch, old: Option<&SourceState>) -> bool {
    matches!(batch.mode, CommitMode::Tail)
        && batch.entries.is_empty()
        && batch.quotas.is_empty()
        && batch.credits.is_empty()
        && batch.identity_links.is_empty()
        && batch.identity_seeds.is_empty()
        && old.is_some_and(|s| {
            s.current_path_hash == batch.source.current_path_hash
                && s.checkpoint_json == batch.source.checkpoint_json
                && s.resume_state_json == batch.source.resume_state_json
        })
}

fn usage_account(
    store: &StoreHandle,
    provider: ProviderId,
    old: Option<&SourceState>,
    entries: &[UsageEntry],
    mode: &CommitMode,
    now_ms: i64,
) -> Result<(Option<String>, Option<i64>), String> {
    if let Some(source) = old.filter(|source| source.account_id.is_some()) {
        return Ok((source.account_id.clone(), source.account_bound_from_ms));
    }
    // A rebuild of an existing source can discover historical requests.
    if entries.is_empty() || (old.is_some() && !matches!(mode, CommitMode::Tail)) {
        return Ok((None, None));
    }
    let active = store.active_account(provider).map_err(err)?;
    let Some((id, since)) = active else { return Ok((None, None)) };
    let since = since.max(now_ms.saturating_sub(120_000));
    if entries.iter().any(|e| (since..=now_ms).contains(&e.timestamp_ms)) {
        Ok((Some(id), Some(since)))
    } else {
        Ok((None, None))
    }
}

pub fn sync_codex_once(
    roots: &CodexRoots,
    store: &StoreHandle,
    now_ms: i64,
    force_rebuild: bool,
    scope: ScanScope<'_>,
) -> Result<SyncSummary, String> {
    let start = Instant::now();
    let mut summary = SyncSummary {
        service_tier: read_default_service_tier(roots),
        ..Default::default()
    };
    let files = scope
        .files(
            &mut summary,
            || tokenpulse_provider_codex::paths::discover_jsonl_files_while(roots, scope.cancelled),
            |path| tokenpulse_provider_codex::paths::describe_log(roots, path),
        )
        .map_err(err)?;
    summary.discovered_files = files.len();
    for file in files {
        if (scope.cancelled)() {
            break;
        }
        let path_hash = digest(file.path.as_os_str().as_encoded_bytes());
        let identity = &file.identity;
        let physical_id = identity
            .volume_serial
            .zip(identity.file_index)
            .map(|(v, i)| digest(format!("codex:file:{v}:{i}").as_bytes()));
        let mut old = match &physical_id {
            Some(id) => store.source_state(id).map_err(err)?,
            None => None,
        };
        if old.is_none() {
            old = store.source_state(&path_hash).map_err(err)?;
        }
        let id = old
            .as_ref()
            .map(|s| s.source_id.as_str())
            .or(physical_id.as_deref())
            .unwrap_or(&path_hash);
        let previous = old.as_ref().filter(|_| !force_rebuild);
        let decoded = previous
            .map(|s| serde_json::from_str::<DualTrackCheckpoint>(&s.checkpoint_json))
            .transpose();
        let Some(checkpoint) = summary.file_result(&file.path, decoded) else { continue };
        let lookup_error = RefCell::new(None);
        let lookup = |key: &str| match store.identity_source(ProviderId::Codex, key) {
            Ok(owner) => owner,
            Err(e) => {
                *lookup_error.borrow_mut() = Some(err(e));
                None
            }
        };
        let mut options = ScanOptions::new(id, now_ms);
        options.checkpoint = checkpoint.as_ref();
        options.resume_state_json = previous.map(|s| s.resume_state_json.as_str());
        options.identity_source = Some(&lookup);
        options.is_cancelled = Some(scope.cancelled);
        options.rebuild = force_rebuild;
        let scanned = scan_file(roots, &file.path, &options);
        if (scope.cancelled)() {
            break;
        }
        if let Some(e) = lookup_error.into_inner() {
            return Err(e);
        }
        let Some(mut scan) = summary.file_result(&file.path, scanned) else { continue };
        if scan.cancelled {
            break;
        }
        let cp = &scan.next_checkpoint;
        if cp.file_identity.as_ref() != Some(identity) {
            summary.record_file_error(&file.path, "source replaced between discovery and scan");
            continue;
        }
        summary.scanned_files += 1;
        summary.rebased_files += usize::from(scan.rebased);
        summary.files_with_gaps += usize::from(scan.has_coverage_gap);
        summary.max_validation_bytes_read = summary
            .max_validation_bytes_read
            .max(scan.validation_bytes_read);
        summary.total_validation_bytes_read += scan.validation_bytes_read;
        summary.total_payload_bytes_read += scan.payload_bytes_read;
        let mode = if force_rebuild || scan.rebased || old.is_none() || scan.has_coverage_gap {
            CommitMode::Rebuild {
                complete_without_gaps: scan.full_rebuild_coverage(),
                seen_request_ids: scan
                    .entries
                    .iter()
                    .map(|e| e.request_id.as_ref().unwrap_or(&e.identity_key).clone())
                    .collect(),
            }
        } else {
            CommitMode::Tail
        };

        // Fold in-batch aliases into their owning entry; cross-batch links and
        // protected-prefix seeds persist atomically via usage_identity.
        let owners: std::collections::HashMap<_, _> = scan
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.identity_key.clone(), i))
            .collect();
        let mut cross_batch_links = Vec::new();
        for link in &scan.identity_links {
            if let Some(&index) = owners.get(&link.target) {
                scan.entries[index]
                    .identity_aliases
                    .push(link.alias.clone());
            } else {
                cross_batch_links.push((link.alias.clone(), link.target.clone()));
            }
        }
        let identity_seeds: Vec<(String, String, i64)> = scan
            .identity_seeds
            .iter()
            .map(|seed| (seed.key.clone(), seed.request_id.clone(), seed.timestamp_ms))
            .collect();
        for c in &mut scan.credit_observations {
            if c.service_tier.is_none() {
                c.service_tier.clone_from(&summary.service_tier);
            }
        }
        let volume = identity
            .volume_serial
            .map(|x| x.to_string())
            .unwrap_or_default();
        let index = identity
            .file_index
            .map(|x| x.to_string())
            .unwrap_or_default();
        let expected = old
            .as_ref()
            .map(SourceState::expected_version)
            .unwrap_or_default();
        let Some(checkpoint_json) = summary.file_result(&file.path, serde_json::to_string(cp)) else {
            continue;
        };
        let created = file.identity.creation_time_100ns.map(i64::try_from).transpose();
        let Some(creation_time_100ns) = summary.file_result(&file.path, created) else { continue };
        let revision = digest(
            format!(
                "{}|{}|{}",
                id,
                expected.expected_version_token.as_deref().unwrap_or(""),
                checkpoint_json
            )
            .as_bytes(),
        );
        // Keep the writer's optimistic-lock generation monotonic even when a
        // forced scan starts a fresh scanner generation at byte zero.
        let generation = match &old {
            Some(s) if force_rebuild || scan.rebased => {
                let Some(next) = s.generation.checked_add(1) else {
                    summary.record_file_error(&file.path, "generation overflow");
                    continue;
                };
                next
            }
            Some(s) => s.generation,
            None => cp.generation,
        };
        if old.as_ref().is_some_and(|s| {
            s.current_path_hash != path_hash && s.volume_serial == volume && s.file_index == index
        }) && !store
            .update_source_path_alias(id, &volume, &index, &path_hash)
            .map_err(err)?
        {
            summary.skipped_stale += 1;
            continue;
        }
        let (account_id, account_bound_from_ms) = usage_account(
            store, ProviderId::Codex, old.as_ref(), &scan.entries, &mode, now_ms,
        )?;
        let batch = CommitBatch {
            expected,
            source: SourceState {
                account_id,
                account_bound_from_ms,
                source_id: id.to_owned(),
                provider: ProviderId::Codex,
                current_path_hash: path_hash.clone(),
                volume_serial: volume,
                file_index: index,
                creation_time_100ns,
                generation,
                committed_offset: cp.byte_offset,
                version_token: revision,
                checkpoint_json,
                resume_state_json: scan.resume_state_json,
                sealed_before_ms: old.as_ref().and_then(|s| s.sealed_before_ms),
                updated_at_ms: now_ms,
            },
            mode,
            entries: scan.entries,
            identity_links: cross_batch_links,
            identity_seeds,
            quotas: scan.quota_observations,
            credits: scan.credit_observations,
        };
        if (scope.cancelled)() {
            break;
        }
        if unchanged_tail(&batch, old.as_ref()) {
            continue;
        }
        let observations = !batch.quotas.is_empty() || !batch.credits.is_empty();
        match store.commit(batch).map_err(err)? {
            CommitOutcome::Committed(counts) => {
                summary.checkpoint_writes += 1;
                summary.observations_written |= observations;
                summary.committed_entries += counts.inserted;
                if let Some(at)=scan.last_completion_ms {summary.finished_replies.push((id.to_string(),at));}
            }
            CommitOutcome::StaleConflict => summary.skipped_stale += 1,
        }
    }
    summary.elapsed_ms = start.elapsed().as_millis();
    Ok(summary)
}

/// Owned by the serial dashboard reader. A bridge write replaces the file, so
/// switching accounts is visible even when the previous snapshot is still fresh.
#[derive(Default)]
pub(crate) struct StatusLineCache {
    path: Option<PathBuf>,
    stamp: Option<SnapshotStamp>,
    invalid_stamp: bool,
    pub(crate) key: Option<String>,
    pub(crate) quota_scope: Option<String>,
    pub(crate) readable: bool,
    pub(crate) observed_at_ms: Option<i64>,
    pub(crate) context: Option<tokenpulse_provider_antigravity::AntigravityContextSnapshot>,
}

impl StatusLineCache {
    fn cache_key(path: &Path, tag: Option<&str>) -> String {
        let mut hash = Sha256::new();
        hash.update(path.as_os_str().as_encoded_bytes());
        hash.update([0]);
        hash.update(tag.unwrap_or_default().as_bytes());
        hex::encode(hash.finalize())
    }

    pub(crate) fn refresh(&mut self, store: &StoreHandle, path: &Path, now: i64) -> Result<bool, String> {
        if self.path.as_deref() != Some(path) {
            *self = Self { path: Some(path.into()), ..Self::default() };
            store.clear_active_account(ProviderId::Antigravity).map_err(err)?;
        }
        self.readable = false;
        let (stamp, snapshot) = statusline::read_changed(path, now, self.stamp.as_ref()).map_err(|error| {
            if let Some(invalid) = error.get_ref().and_then(|e| e.downcast_ref::<statusline::InvalidSnapshot>()) {
                if let Some(tag) = invalid.scope_tag.as_deref() {
                    let key = Self::cache_key(path, Some(tag));
                    if self.key.as_ref() != Some(&key) {
                        self.key = Some(key);
                        self.quota_scope = None;
                        let _ = store.clear_active_account(ProviderId::Antigravity);
                        self.observed_at_ms = None;
                        self.context = None;
                    }
                }
                self.stamp = Some(invalid.stamp.clone());
                self.invalid_stamp = true;
            }
            err(error)
        })?;
        if let Some(mut snapshot) = snapshot {
            // Never display a previous account if committing its successor fails.
            self.stamp = None;
            let key = Self::cache_key(path, snapshot.scope_tag.as_deref());
            self.key = Some(key.clone());
            let scope = snapshot.scope_tag.as_deref().and_then(derive_ag_account_id)
                .as_deref().and_then(account_scope).unwrap_or_else(|| statusline::SCOPE.into());
            if self.quota_scope.as_deref().is_some_and(|prev| prev != scope.as_str()) {
                store.clear_active_account(ProviderId::Antigravity).map_err(err)?;
            }
            self.quota_scope = None;
            self.context = snapshot.context.take();
            self.observed_at_ms = snapshot.quotas.first().and_then(|q| q.event_time_ms);
            let written = commit_quota_snapshot(store, snapshot, key, now, statusline::SCOPE)?;
            self.quota_scope = Some(scope);
            self.stamp = Some(stamp);
            self.invalid_stamp = false;
            self.readable = true;
            Ok(written)
        } else {
            self.readable = !self.invalid_stamp;
            Ok(false)
        }
    }
}

pub(crate) fn commit_quota_snapshot(
    store: &StoreHandle,
    mut snapshot: tokenpulse_provider_antigravity::statusline::StatusLineSnapshot,
    cache_key: String,
    now: i64,
    scope: &str,
) -> Result<bool, String> {
    let desktop = scope == crate::desktop_quota::SCOPE || scope.ends_with("/desktop");
    if desktop && !snapshot.quotas.iter().any(|q| q.used_pct.is_some()) {
        return Ok(false);
    }
    let profile = if scope == statusline::SCOPE {
        snapshot.scope_tag.as_deref().and_then(derive_ag_account_id).and_then(|id| {
            AccountProfile::observed(id, None, snapshot.credit.as_ref().and_then(|c| c.plan_type.clone()), now)
        })
    } else {
        None
    };
    if scope == statusline::SCOPE && profile.is_none() {
        store.clear_active_account(ProviderId::Antigravity).map_err(err)?;
    }
    let account_scope = profile.as_ref().and_then(|p| account_scope(&p.account_id));
    let scope = account_scope.as_deref().unwrap_or(scope);
    let account_id = account_from_scope(scope).map(str::to_owned);
    for q in &mut snapshot.quotas {
        q.scope_id = scope.to_owned();
    }
    if let Some(c) = &mut snapshot.credit {
        c.scope_id = scope.to_owned();
    }
    // Hash only projected metadata. Arrival time must not turn an idle poll
    // into a new observation or refresh its age.
    for q in &mut snapshot.quotas {
        q.ingested_at_ms = 0;
    }
    if let Some(c) = &mut snapshot.credit {
        c.ingested_at_ms = 0;
    }
    let revision = digest(&serde_json::to_vec(&(&cache_key, &snapshot.quotas, &snapshot.credit)).map_err(err)?);
    let old = store.source_state(scope).map_err(err)?;
    if old.as_ref().is_some_and(|s| s.version_token == revision) {
        if let Some(profile) = profile {
            let switched = store.active_account(profile.provider).map_err(err)?
                .is_none_or(|(id, _)| id != profile.account_id);
            store.upsert_active_account(profile).map_err(err)?;
            return Ok(switched);
        }
        return Ok(false);
    }
    for q in &mut snapshot.quotas {
        q.ingested_at_ms = if q.event_time_trusted {
            now
        } else {
            q.event_time_ms.unwrap_or(now)
        };
    }
    if let Some(c) = &mut snapshot.credit {
        c.ingested_at_ms = now;
    }
    if desktop && old.as_ref().is_some_and(|s| s.current_path_hash == cache_key)
    {
        // A reply can finish while only one of the two UIA balances has loaded.
        // Keep the other period's actual observation, including both timestamps
        // and its original deadline. A new window/project key never inherits it.
        let (previous, _) = store.local_quota_snapshot(
            ProviderId::Antigravity, scope, cache_key.clone(),
        ).map_err(err)?;
        for prior in previous.into_iter().filter(|q| q.used_pct.is_some()) {
            match snapshot.quotas.iter_mut().find(|q|
                q.target_id == prior.target_id && q.period_kind == prior.period_kind
            ) {
                Some(row) if row.used_pct.is_none() => *row = prior,
                None => snapshot.quotas.push(prior),
                _ => {}
            }
        }
    }
    let expected = old.as_ref().map(SourceState::expected_version).unwrap_or_default();
    let batch = CommitBatch {
        expected,
        source: SourceState {
            account_id,
            account_bound_from_ms: None,
            source_id: scope.into(), provider: ProviderId::Antigravity,
            current_path_hash: cache_key,
            volume_serial: String::new(), file_index: String::new(), creation_time_100ns: None,
            generation: 0, committed_offset: 0, version_token: revision,
            checkpoint_json: "{}".into(), resume_state_json: "{}".into(),
            sealed_before_ms: None, updated_at_ms: now,
        },
        mode: CommitMode::ReplaceQuotaSnapshot, entries: vec![], identity_links: vec![], identity_seeds: vec![],
        quotas: snapshot.quotas,
        credits: snapshot.credit.into_iter().collect(),
    };
    let outcome = match profile {
        Some(profile) => store.commit_account_snapshot(batch, profile),
        None => store.commit(batch),
    }.map_err(err)?;
    match outcome {
        CommitOutcome::Committed(_) => Ok(true),
        CommitOutcome::StaleConflict => Err("Superseded statusLine snapshot".into()),
    }
}

pub(crate) fn commit_codex_rpc_snapshot(
    store: &StoreHandle,
    mut quotas: Vec<QuotaObservation>,
    mut credit: Option<CreditObservation>,
    cache_key: String,
    now: i64,
    profile: Option<AccountProfile>,
) -> Result<bool, String> {
    let account_id = profile.as_ref().map(|p| p.account_id.clone());
    let scope = account_id.as_deref().and_then(account_scope)
        .unwrap_or_else(|| crate::codex_quota::SCOPE.into());
    if profile.is_none() {
        store.clear_active_account(ProviderId::Codex).map_err(err)?;
    }
    for q in &mut quotas {
        q.scope_id.clone_from(&scope);
    }
    if let Some(c) = &mut credit {
        c.scope_id.clone_from(&scope);
    }
    let mut hash_quotas = quotas.clone();
    for q in &mut hash_quotas {
        q.event_time_ms = None;
        q.ingested_at_ms = 0;
    }
    let mut hash_credit = credit.clone();
    if let Some(c) = &mut hash_credit {
        c.event_time_ms = None;
        c.ingested_at_ms = 0;
    }
    let revision = digest(
        &serde_json::to_vec(&(&cache_key, &hash_quotas, &hash_credit)).map_err(err)?,
    );
    let old = store.source_state(&scope).map_err(err)?;
    if old.as_ref().is_some_and(|s| s.version_token == revision) {
        if let Some(profile) = profile {
            let switched = store.active_account(profile.provider).map_err(err)?
                .is_none_or(|(id, _)| id != profile.account_id);
            store.upsert_active_account(profile).map_err(err)?;
            return Ok(switched);
        }
        return Ok(false);
    }
    for q in &mut quotas {
        q.event_time_ms = Some(now);
        q.event_time_trusted = true;
        q.ingested_at_ms = now;
    }
    if let Some(c) = &mut credit {
        c.event_time_ms = Some(now);
        c.ingested_at_ms = now;
    }
    let expected = old
        .as_ref()
        .map(SourceState::expected_version)
        .unwrap_or_default();
    let batch = CommitBatch {
        expected,
        source: SourceState {
            account_id,
            account_bound_from_ms: None,
            source_id: scope,
            provider: ProviderId::Codex,
            current_path_hash: cache_key,
            volume_serial: String::new(),
            file_index: String::new(),
            creation_time_100ns: None,
            generation: 0,
            committed_offset: 0,
            version_token: revision,
            checkpoint_json: "{}".into(),
            resume_state_json: "{}".into(),
            sealed_before_ms: None,
            updated_at_ms: now,
        },
        mode: CommitMode::ReplaceQuotaSnapshot,
        entries: vec![],
        identity_links: vec![],
        identity_seeds: vec![],
        quotas,
        credits: credit.into_iter().collect(),
    };
    let outcome = match profile {
        Some(profile) => store.commit_account_snapshot(batch, profile),
        None => store.commit(batch),
    }.map_err(err)?;
    match outcome {
        CommitOutcome::Committed(_) => Ok(true),
        CommitOutcome::StaleConflict => Err("Superseded Codex RPC snapshot".into()),
    }
}

pub fn sync_antigravity_once(
    roots: &AntigravityRoots,
    store: &StoreHandle,
    scanners: &mut std::collections::HashMap<String, AntigravityScanner>,
    now_ms: i64,
    force_rebuild: bool,
    scope: ScanScope<'_>,
) -> Result<SyncSummary, String> {
    let start = Instant::now();
    let mut summary = SyncSummary::default();
    let files = scope
        .files(
            &mut summary,
            || {
                tokenpulse_provider_antigravity::paths::discover_transcript_files_while(
                    roots,
                    scope.cancelled,
                )
            },
            |path| tokenpulse_provider_antigravity::paths::describe_log(roots, path),
        )
        .map_err(err)?;
    summary.discovered_files = files.len();
    for file in files {
        if (scope.cancelled)() {
            break;
        }
        let path_hash = digest(file.path.as_os_str().as_encoded_bytes());
        let id = digest(format!("ag:conv:{}", file.conversation_id).as_bytes());
        let scanner = scanners.entry(id.clone()).or_default();
        let old = store.source_state(&id).map_err(err)?;
        let previous = old.as_ref().filter(|_| !force_rebuild);
        let decoded = previous
            .map(|s| serde_json::from_str::<AgDualTrackCheckpoint>(&s.checkpoint_json))
            .transpose();
        let Some(checkpoint) = summary.file_result(&file.path, decoded) else { continue };
        let vmode = if force_rebuild {
            VerificationMode::Full
        } else {
            VerificationMode::Tail
        };
        let scanned = scanner.scan_with_cancel(
            roots, &file.path, &id, checkpoint.as_ref(), vmode, now_ms, scope.cancelled,
        );
        if (scope.cancelled)() {
            break;
        }
        let Some(scan) = summary.file_result(&file.path, scanned) else { continue };
        if !force_rebuild && !scan.rebased {
            if let Some(created) = scan.last_reply_at_ms {
                // A long reply can be created well before its terminal record is appended.
                let at = if scan.scanned_from_offset > 0 { file.mtime_ms } else { created };
                if (0..=120_000).contains(&now_ms.saturating_sub(at)) {
                    summary.finished_replies.push((file.conversation_id.clone(), at));
                }
            }
        }
        let cp = &scan.next_checkpoint;
        summary.scanned_files += 1;
        summary.rebased_files += usize::from(scan.rebased);
        summary.files_with_gaps += usize::from(scan.has_coverage_gap);
        summary.max_validation_bytes_read = summary
            .max_validation_bytes_read
            .max(scan.validation_bytes_read);
        summary.total_validation_bytes_read += scan.validation_bytes_read;
        summary.total_payload_bytes_read += scan.payload_bytes_read;
        let mode = if force_rebuild || scan.rebased || old.is_none() || scan.has_coverage_gap {
            CommitMode::Rebuild {
                complete_without_gaps: scan.complete_without_gaps && scan.scanned_from_offset == 0,
                seen_request_ids: scan
                    .entries
                    .iter()
                    .map(|e| e.request_id.as_ref().unwrap_or(&e.identity_key).clone())
                    .collect(),
            }
        } else {
            CommitMode::Tail
        };
        let expected = old
            .as_ref()
            .map(SourceState::expected_version)
            .unwrap_or_default();
        let Some(checkpoint_json) = summary.file_result(&file.path, serde_json::to_string(cp)) else {
            continue;
        };
        let created = file.identity.creation_time_100ns.map(i64::try_from).transpose();
        let Some(creation_time_100ns) = summary.file_result(&file.path, created) else { continue };
        let revision = digest(
            format!(
                "{}|{}|{}",
                id,
                expected.expected_version_token.as_deref().unwrap_or(""),
                checkpoint_json
            )
            .as_bytes(),
        );
        let generation = match &old {
            Some(s) if force_rebuild || scan.rebased => {
                let Some(next) = s.generation.checked_add(1) else {
                    summary.record_file_error(&file.path, "generation overflow");
                    continue;
                };
                next
            }
            Some(s) => s.generation,
            None => cp.generation,
        };
        let (account_id, account_bound_from_ms) = usage_account(
            store, ProviderId::Antigravity, old.as_ref(), &scan.entries, &mode, now_ms,
        )?;
        let batch = CommitBatch {
            expected,
            source: SourceState {
                account_id,
                account_bound_from_ms,
                source_id: id,
                provider: ProviderId::Antigravity,
                current_path_hash: path_hash,
                volume_serial: file
                    .identity
                    .volume_serial
                    .map(|x| x.to_string())
                    .unwrap_or_default(),
                file_index: file
                    .identity
                    .file_index
                    .map(|x| x.to_string())
                    .unwrap_or_default(),
                creation_time_100ns,
                generation,
                committed_offset: cp.byte_offset,
                version_token: revision,
                checkpoint_json,
                resume_state_json: scan.resume_state_json,
                sealed_before_ms: old.as_ref().and_then(|s| s.sealed_before_ms),
                updated_at_ms: now_ms,
            },
            mode,
            entries: scan.entries,
            identity_links: vec![],
            identity_seeds: vec![],
            quotas: vec![],
            credits: vec![],
        };
        if (scope.cancelled)() {
            break;
        }
        if unchanged_tail(&batch, old.as_ref()) {
            continue;
        }
        match store.commit(batch).map_err(err)? {
            CommitOutcome::Committed(counts) => {
                summary.checkpoint_writes += 1;
                summary.committed_entries += counts.inserted;
            }
            CommitOutcome::StaleConflict => summary.skipped_stale += 1,
        }
    }
    summary.elapsed_ms = start.elapsed().as_millis();
    Ok(summary)
}

#[derive(Debug, Serialize)]
pub struct AntigravityVerifySection {
    pub round1: SyncSummary,
    pub round2: SyncSummary,
    pub round3: SyncSummary,
    pub metrics: UsageMetrics,
    pub latest_turn_cache_hit_ratio: Option<f64>,
    pub incremental_validation_within_limit: bool,
    pub incremental_no_inserts: bool,
    pub metrics_consistent_across_rounds: bool,
}

pub fn run_antigravity_verification(
    roots: &AntigravityRoots,
    db_path: &Path,
) -> Result<AntigravityVerifySection, String> {
    let store = StoreHandle::open(db_path).map_err(err)?;
    let now = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(err)?
            .as_millis(),
    )
    .map_err(err)?;
    let all = || {
        store
            .query_exact_range(i64::MIN, i64::MAX, Some(ProviderId::Antigravity))
            .map(|r| r.aggregate.metrics)
            .map_err(err)
    };
    let mut scanners = std::collections::HashMap::new();
    let round1 = sync_antigravity_once(roots, &store, &mut scanners, now, false, ScanScope::all())?;
    let m1 = all()?;
    let latest_cache = store
        .latest_turn_cache_hit_ratio(Some(ProviderId::Antigravity))
        .map_err(err)?;
    let round2 = sync_antigravity_once(roots, &store, &mut scanners, now, false, ScanScope::all())?;
    let m2 = all()?;
    let round3 = sync_antigravity_once(roots, &store, &mut scanners, now, true, ScanScope::all())?;
    let m3 = all()?;
    Ok(AntigravityVerifySection {
        incremental_validation_within_limit: round2.max_validation_bytes_read <= 8192,
        incremental_no_inserts: round2.committed_entries == 0,
        metrics_consistent_across_rounds: m1 == m2 && m1 == m3,
        round1,
        round2,
        round3,
        metrics: m1,
        latest_turn_cache_hit_ratio: latest_cache,
    })
}

#[derive(Debug, Serialize)]
pub struct VerifyReport {
    pub passed: bool,
    pub round1: SyncSummary,
    pub round2: SyncSummary,
    pub round3: SyncSummary,
    pub round1_all_metrics: UsageMetrics,
    pub round2_all_metrics: UsageMetrics,
    pub round3_all_metrics: UsageMetrics,
    pub dashboard: DashboardSnapshotDto,
    pub latest_quotas: Vec<QuotaObservation>,
    pub latest_credits: Vec<CreditObservation>,
    pub export_json_bytes: usize,
    pub incremental_validation_within_limit: bool,
    pub incremental_no_inserts: bool,
    pub incremental_metrics_equal: bool,
    pub rebuild_metrics_equal: bool,
    pub export_privacy_passed: bool,
    pub report_privacy_passed: bool,
}

fn privacy_ok(json: &str, roots: &CodexRoots) -> bool {
    let home = roots
        .home
        .to_string_lossy()
        .replace('\\', "/")
        .to_lowercase();
    let normalized = json.replace("\\\\", "/").replace('\\', "/").to_lowercase();
    !normalized.contains(&home) && !normalized.contains("auth.json")
}

pub fn run_verification(roots: &CodexRoots, db_path: &Path) -> Result<VerifyReport, String> {
    let path = std::env::current_dir().map_err(err)?.join(db_path);
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut name = path.clone().into_os_string();
        name.push(suffix);
        let candidate = Path::new(&name);
        let parent = candidate.parent().ok_or("missing database parent")?;
        match validate_safe_local_path(parent, candidate) {
            Ok(_) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("unsafe database location".into()),
        }
    }
    let store = StoreHandle::open(path).map_err(err)?;
    let now = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(err)?
            .as_millis(),
    )
    .map_err(err)?;
    let all = || {
        store
            .query_exact_range(i64::MIN, i64::MAX, Some(ProviderId::Codex))
            .map_err(err)
    };
    let round1 = sync_codex_once(roots, &store, now, false, ScanScope::all())?;
    let first = all()?;
    let latest_quotas = store
        .latest_quotas(Some(ProviderId::Codex), None)
        .map_err(err)?;
    let latest_credits = store
        .latest_credits(Some(ProviderId::Codex), None)
        .map_err(err)?;
    let scope = latest_credits
        .iter()
        .max_by_key(|c| c.event_time_ms.unwrap_or(c.ingested_at_ms))
        .map(|c| c.scope_id.clone());
    let dashboard = store
        .query_dashboard_snapshot(now, TimeZoneSpec::FixedOffset { offset_minutes: 0 }, scope)
        .map_err(err)?;
    let exported = export(&first, ExportFormat::Json).map_err(err)?;
    let round2 = sync_codex_once(roots, &store, now, false, ScanScope::all())?;
    let second = all()?.aggregate.metrics;
    let round3 = sync_codex_once(roots, &store, now, true, ScanScope::all())?;
    let third = all()?.aggregate.metrics;
    let metrics = first.aggregate.metrics;
    let mut report = VerifyReport {
        passed: false,
        incremental_validation_within_limit: round2.max_validation_bytes_read <= 8192,
        incremental_no_inserts: round2.committed_entries == 0,
        incremental_metrics_equal: metrics == second,
        rebuild_metrics_equal: metrics == third,
        export_json_bytes: exported.len(),
        export_privacy_passed: privacy_ok(&exported, roots),
        report_privacy_passed: false,
        round1,
        round2,
        round3,
        round1_all_metrics: metrics,
        round2_all_metrics: second,
        round3_all_metrics: third,
        dashboard,
        latest_quotas,
        latest_credits,
    };
    report.report_privacy_passed = privacy_ok(&serde_json::to_string(&report).map_err(err)?, roots);
    report.passed = report.round1.discovered_files > 0
        && [&report.round1, &report.round2, &report.round3]
            .iter()
            .all(|r| r.skipped_stale == 0 && r.file_errors == 0)
        && report.incremental_validation_within_limit
        && report.incremental_no_inserts
        && report.incremental_metrics_equal
        && report.rebuild_metrics_equal
        && report.export_privacy_passed
        && report.report_privacy_passed;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::{fs, io::Write, path::PathBuf};

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn rows(path: &Path, events: &[Value]) {
        let mut file = fs::File::create(path).unwrap();
        for event in events {
            writeln!(file, "{event}").unwrap();
        }
    }
    fn notice(n: u64, last: u64) -> Value {
        json!({"type":"event_msg","payload":{"type":"token_count","info":{
            "total_token_usage":{"input_tokens":n},"last_token_usage":{"input_tokens":last}
        }}})
    }

    #[test]
    fn bad_checkpoint_does_not_block_the_next_codex_file() {
        let dir = std::env::temp_dir().join(format!("tokenpulse-checkpoint-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let fixture = Fixture(dir);
        let roots = CodexRoots::new(fixture.0.join("home"));
        let [active, _, _] = roots.scan_roots();
        fs::create_dir_all(&active).unwrap();
        let bad = active.join("a.jsonl");
        let good = active.join("b.jsonl");
        rows(&bad, &[json!({"type":"session_meta","payload":{"id":"bad"}})]);
        rows(&good, &[json!({"type":"session_meta","payload":{"id":"good"}})]);
        let store = StoreHandle::open(fixture.0.join("usage.db")).unwrap();
        let described = tokenpulse_provider_codex::paths::describe_log(&roots, &bad).unwrap();
        let path_hash = digest(described.path.as_os_str().as_encoded_bytes());
        let batch = CommitBatch {
            expected: Default::default(),
            source: SourceState {
                account_id: None,
                account_bound_from_ms: None,
                source_id: path_hash.clone(), provider: ProviderId::Codex,
                current_path_hash: path_hash, volume_serial: String::new(), file_index: String::new(),
                creation_time_100ns: None, generation: 0, committed_offset: 0,
                version_token: digest(b"old checkpoint"), checkpoint_json: "{}".into(),
                resume_state_json: "{}".into(), sealed_before_ms: None, updated_at_ms: 0,
            },
            mode: CommitMode::Rebuild { complete_without_gaps: true, seen_request_ids: Default::default() },
            entries: vec![], identity_links: vec![],
            identity_seeds: vec![], quotas: vec![], credits: vec![],
        };
        assert!(matches!(store.commit(batch).unwrap(), CommitOutcome::Committed(_)));
        let paths = BTreeSet::from([bad, good]);
        let summary = sync_codex_once(&roots, &store, 1, false, ScanScope {
            paths: Some(&paths), cancelled: &|| false,
        }).unwrap();
        assert_eq!(summary.discovered_files, 2);
        assert_eq!((summary.file_errors, summary.scanned_files, summary.checkpoint_writes), (1, 1, 1));
    }

    #[test]
    fn partial_desktop_refresh_updates_only_observed_periods_in_the_same_window() {
        use crate::desktop_quota::SCOPE;
        use tokenpulse_core_domain::quota::{QuotaPeriodKind::{Weekly, FiveHour}, QuotaSourceKind, QuotaWindowState};
        let dir = std::env::temp_dir().join(format!("tokenpulse-partial-quota-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let fixture = Fixture(dir);
        let store = StoreHandle::open(fixture.0.join("usage.db")).unwrap();
        let row = |period_kind, used_pct, at, reset| QuotaObservation {
            provider: ProviderId::Antigravity, scope_id: SCOPE.into(),
            target_id: "gemini".into(), target_label: "Gemini Models".into(), account_confirmed: false,
            period_kind, used_pct, resets_at_ms: Some(reset), event_time_ms: Some(at),
            event_time_trusted: true, ingested_at_ms: at, source_kind: QuotaSourceKind::CachedSnapshot,
        };
        let save = |key: &str, at, quotas| {
            let snapshot = statusline::StatusLineSnapshot { quotas, credit: None, context: None, scope_tag: None };
            assert!(commit_quota_snapshot(&store, snapshot, key.into(), at, SCOPE).unwrap());
            store.local_quota_snapshot(ProviderId::Antigravity, SCOPE, key.into()).unwrap().0
        };
        let weekly = row(Weekly, Some(61.), 1000, 9000);
        save("one", 1000, vec![weekly.clone(), row(FiveHour, Some(46.), 1000, 7000)]);
        for (at, missing_label) in [(2000, true), (3000, false)] {
            let five = row(FiveHour, Some(100.), at, 7000);
            let mut fresh = vec![five.clone()];
            if !missing_label { fresh.push(row(Weekly, None, at, 11000)); }
            let stored = save("one", at, fresh);
            assert_eq!(stored.len(), 2);
            assert!(stored.contains(&weekly) && stored.contains(&five));
            assert!(matches!(stored.iter().find(|q| q.period_kind == Weekly).unwrap().window_state(9000),
                QuotaWindowState::AwaitingNewActivity { expired_at_ms: 9000, .. }));
        }
        let only = row(FiveHour, Some(0.), 4000, 10000);
        assert_eq!(save("two", 4000, vec![only.clone()]), vec![only]);
    }

    #[test]
    fn desktop_snapshot_is_local_and_scoped_separately_from_cli() {
        use crate::desktop_quota::SCOPE;
        let dir=std::env::temp_dir().join(format!("tokenpulse-uia-quota-{}",std::process::id()));
        fs::create_dir(&dir).unwrap();
        let fixture=Fixture(dir);
        let store=StoreHandle::open(fixture.0.join("usage.db")).unwrap();
        let path=fixture.0.join("sample.json");
        fs::write(&path,br#"{"timestamp_ms":1000,"quota":{"gemini-weekly":{"remaining_fraction":0}}}"#).unwrap();
        let mut cache=StatusLineCache::default();cache.refresh(&store,&path,1000).unwrap();
        for key in ["desktop-1","desktop-2"] {
            let mut snap=statusline::read_path(&path,1000).unwrap();
            for row in &mut snap.quotas {row.scope_id=SCOPE.into();}
            commit_quota_snapshot(&store,snap,key.into(),1000,SCOPE).unwrap();
        }
        let read=|scope,key:String| store.local_quota_snapshot(ProviderId::Antigravity,scope,key).unwrap().0;
        assert!(read(SCOPE,"desktop-1".into()).is_empty());
        assert_eq!(read(SCOPE,"desktop-2".into())[0].used_pct,Some(100.));
        assert_eq!(read(statusline::SCOPE,cache.key.unwrap()).len(),1);
        let merged=store.query_merged_quotas(Some(ProviderId::Antigravity),"local",1000).unwrap();
        assert!(merged.iter().all(|q|q.observation.scope_id!=SCOPE));
    }

    #[test]
    fn statusline_only_commit_survives_idle_polls() {
        use tokenpulse_provider_antigravity::statusline::SCOPE;
        let dir = std::env::temp_dir().join(format!("tokenpulse-statusline-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let fixture = Fixture(dir);
        let path = fixture.0.join("quota.json");
        fs::write(&path, br#"{"timestamp_ms":1000,"plan_tier":"Pro","quota":{"gemini_5h":{"remaining_fraction":0.75}}}"#).unwrap();
        let store = StoreHandle::open(fixture.0.join("usage.db")).unwrap();
        let mut cache = StatusLineCache::default();
        for now in [1000, 2000] {
            assert_eq!(cache.refresh(&store, &path, now).unwrap(), now == 1000);
            let state = store.source_state(SCOPE).unwrap().unwrap();
            assert_eq!(state.updated_at_ms, 1000);
            let quotas = store.query_merged_quotas(Some(ProviderId::Antigravity), "local", now).unwrap();
            assert_eq!(quotas.len(), 1);
            assert_eq!(quotas[0].observation.used_pct, Some(25.));
            let credit = store.query_merged_credit(ProviderId::Antigravity, now).unwrap().unwrap();
            assert_eq!(credit.plan_type.as_deref(), Some("Pro"));
        }
    }

    #[test]
    fn statusline_failure_switch_and_empty_snapshot_never_fill_from_history() {
        let dir = std::env::temp_dir().join(format!("tokenpulse-quota-switch-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let fixture = Fixture(dir);
        let path = fixture.0.join("quota.json");
        let store = StoreHandle::open(fixture.0.join("usage.db")).unwrap();
        let mut cache = StatusLineCache::default();
        let scope_a = account_scope("ag:aaaaaaaaaaaaaaaa").unwrap();
        let scope_b = account_scope("ag:bbbbbbbbbbbbbbbb").unwrap();
        let query = |scope: &str, key: &String| store.local_quota_snapshot(ProviderId::Antigravity, scope, key.clone()).unwrap();
        let write = |account: char, quota: Value| fs::write(&path, json!({
            "scope_tag": account.to_string().repeat(64), "timestamp_ms":1000, "quota":quota
        }).to_string()).unwrap();
        write('a', json!({"gemini_5hr":{"remaining_fraction":0.4}, "claude_week":{"remaining_fraction":0.5}}));
        assert!(cache.refresh(&store, &path, 1001).unwrap());
        let a = cache.key.clone().unwrap();
        assert_eq!(query(&scope_a, &a).0.len(), 2);
        fs::write(&path, "{bad").unwrap();
        assert!(cache.refresh(&store, &path, 2000).is_err());
        assert!(!cache.readable);
        assert_eq!(cache.key.as_ref(), Some(&a));
        assert!(query(&scope_a, &a).0.iter().all(|q| q.event_time_ms == Some(1000)));
        assert!(!cache.refresh(&store, &path, 2001).unwrap()); // Same malformed file is not reparsed.
        assert!(!cache.readable);
        write('b', json!("invalid quota section"));
        assert!(cache.refresh(&store, &path, 2002).is_err());
        let pending = cache.key.clone().unwrap();
        assert_ne!(a, pending);
        assert!(query(&scope_b, &pending).0.is_empty());
        write('b', json!({"claude_week":{"remaining_fraction":0}}));
        assert!(cache.refresh(&store, &path, 3000).unwrap());
        let b = cache.key.clone().unwrap();
        assert_eq!(b, pending);
        assert_ne!(a, b);
        assert_eq!(query(&scope_a, &a).0.len(), 2);
        let (rows, credit) = query(&scope_b, &b);
        assert!(credit.is_none());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].used_pct, Some(100.));
        write('b', json!({}));
        assert!(cache.refresh(&store, &path, 4000).unwrap());
        assert!(query(&scope_b, &b).0.is_empty());
        assert!(cache.refresh(&store, &fixture.0.join("other.json"), 5000).is_err());
        assert!(cache.key.is_none());
    }

    #[test]
    fn offline_fork_dual_views_and_archive_move() {
        let dir = std::env::temp_dir().join(format!(
            "tokenpulse-e2e-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let fixture = Fixture(dir);
        let roots = CodexRoots::new(fixture.0.join("home"));
        let [active, archive, _] = roots.scan_roots();
        fs::create_dir_all(&active).unwrap();
        fs::create_dir(&archive).unwrap();
        fs::write(
            roots.global_state_path(),
            r#"{"electron-persisted-atom-state":{"default-service-tier":"fast"}}"#,
        )
        .unwrap();
        let parent = active.join("parent.jsonl");
        rows(
            &parent,
            &[
                json!({"type":"session_meta","payload":{"id":"parent","model":"gpt-5.4"}}),
                json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"t"}}),
                notice(20, 20),
                json!({"type":"token_usage_record","payload":{"turn_id":"t","response_id":"reply",
                "usage":{"input_tokens":20},"thread_token_usage":{"input_tokens":100},"turn_token_usage":{"input_tokens":20}}}),
                json!({"timestamp":"2024-03-01T00:00:01Z","payload":{"rate_limits":{
                    "primary":{"window_minutes":300,"used_percent":17},
                    "credits":{"has_credits":true,"unlimited":false,"balance":"001.2300"}
                }}}),
            ],
        );
        rows(
            &active.join("child.jsonl"),
            &[
                json!({"type":"session_meta","payload":{"id":"child","timestamp":"2024-03-01T00:00:02.123Z","forked_from_id":"parent"}}),
                json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"old","started_at":1709251201}}),
                notice(100, 100),
                json!({"type":"event_msg","payload":{"type":"task_started","turn_id":"child","started_at":1709251202}}),
                notice(105, 5),
            ],
        );
        fs::write(active.join("short.jsonl"), b"{}\nmalformed\n").unwrap();

        let db = fixture.0.join("usage.db");
        let report = run_verification(&roots, &db).unwrap();
        assert!(report.passed, "{report:?}");
        assert_eq!(report.round1_all_metrics.request_count, 2);
        assert_eq!(report.round1_all_metrics.input_tokens, 25);
        assert_eq!(report.round1.files_with_gaps, 1);
        assert_eq!(report.round2.total_payload_bytes_read, 0);
        assert_eq!(report.round2.checkpoint_writes, 0);
        assert_eq!(report.latest_quotas.len(), 1);
        assert_eq!(report.latest_credits.len(), 1);
        assert_eq!(
            report.latest_credits[0].service_tier.as_deref(),
            Some("fast")
        );
        assert_eq!(
            report.latest_credits[0].state,
            tokenpulse_core_domain::quota::CreditState::Limited {
                balance_text: Some("001.2300".into())
            }
        );

        {
            let store = StoreHandle::open(&db).unwrap();
            let paths = BTreeSet::from([parent.clone(), active.join("removed.jsonl")]);
            let targeted = sync_codex_once(&roots, &store, 0, false, ScanScope {
                paths: Some(&paths), cancelled: &|| false,
            }).unwrap();
            assert_eq!(targeted.scanned_files, 1);
            let interrupted = sync_codex_once(&roots, &store, 0, false, ScanScope {
                paths: Some(&paths), cancelled: &|| true,
            }).unwrap();
            assert_eq!(interrupted.scanned_files, 0);
            assert_eq!(interrupted.checkpoint_writes, 0);
        }

        let moved = archive.join("moved.jsonl");
        fs::rename(parent, &moved).unwrap();
        let after = run_verification(&roots, &db).unwrap();
        assert!(after.passed, "{after:?}");
        assert_eq!(after.round1_all_metrics, report.round1_all_metrics);
        assert_eq!(after.round1.total_payload_bytes_read, 0);
        assert_eq!(after.round1.committed_entries, 0);
    }

    #[test]
    fn codex_rpc_snapshot_replaces_and_supersedes_old_log_plan() {
        use tokenpulse_core_domain::quota::{CreditState, QuotaPeriodKind, QuotaSourceKind};
        let store = StoreHandle::open_in_memory().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "tokenpulse-codex-rpc-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let fixture = Fixture(dir);
        let roots = CodexRoots::new(fixture.0.join("home"));
        let [active, _, _] = roots.scan_roots();
        fs::create_dir_all(&active).unwrap();
        rows(
            &active.join("old.jsonl"),
            &[json!({"timestamp":"2024-03-01T00:00:01Z","payload":{"rate_limits":{
                "primary":{"window_minutes":10080,"used_percent":89,"resets_at":1900000000},
                "credits":{"has_credits":false,"unlimited":false},
                "plan_type":"prolite"
            }}})],
        );
        sync_codex_once(&roots, &store, 1_709_251_202_000, false, ScanScope::all()).unwrap();
        assert_eq!(
            store
                .query_merged_credit(ProviderId::Codex, 1_709_251_203_000)
                .unwrap()
                .unwrap()
                .plan_type
                .as_deref(),
            Some("prolite")
        );

        let quotas = vec![QuotaObservation {
            provider: ProviderId::Codex,
            scope_id: crate::codex_quota::SCOPE.into(),
            account_confirmed: true,
            target_id: "primary".into(),
            target_label: "Primary".into(),
            period_kind: QuotaPeriodKind::Unknown(Some(43_200)),
            used_pct: Some(0.0),
            resets_at_ms: Some(1_950_000_000_000),
            event_time_ms: Some(1_709_251_203_000),
            event_time_trusted: true,
            ingested_at_ms: 1_709_251_203_000,
            source_kind: QuotaSourceKind::LocalRpcVerified,
        }];
        let credit = Some(CreditObservation {
            provider: ProviderId::Codex,
            scope_id: crate::codex_quota::SCOPE.into(),
            event_time_ms: Some(1_709_251_203_000),
            ingested_at_ms: 1_709_251_203_000,
            plan_type: Some("free".into()),
            service_tier: None,
            state: CreditState::None,
            account_confirmed: true,
        });
        assert!(commit_codex_rpc_snapshot(
            &store,
            quotas.clone(),
            credit.clone(),
            "key1".into(),
            1_709_251_203_000,
            None,
        )
        .unwrap());
        // Unchanged re-poll should be a no-op.
        assert!(!commit_codex_rpc_snapshot(
            &store,
            quotas,
            credit,
            "key1".into(),
            1_709_251_204_000,
            None,
        )
        .unwrap());

        let merged_quotas = store
            .query_merged_quotas(Some(ProviderId::Codex), "local", 1_709_251_204_000)
            .unwrap();
        assert_eq!(merged_quotas.len(), 1);
        assert_eq!(
            merged_quotas[0].observation.period_kind,
            QuotaPeriodKind::Unknown(Some(43_200))
        );
        assert_eq!(
            store
                .query_merged_credit(ProviderId::Codex, 1_709_251_204_000)
                .unwrap()
                .unwrap()
                .plan_type
                .as_deref(),
            Some("free")
        );
    }
}
