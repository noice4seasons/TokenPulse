use crate::{
    accounts::account_matches_provider,
    models::{ProviderId, UsageMetrics},
    quota::{CreditState, QuotaPeriodKind, QuotaSourceKind},
};
use serde::{Deserialize, Serialize};

pub const SYNC_SNAPSHOT_VERSION: u32 = 1;
pub const MAX_SYNC_BUCKETS: usize = 16_384;
pub const SYNC_SNAPSHOT_VERSION_V2: u32 = 2;
pub const MAX_SYNC_ACCOUNTS: usize = 32;
pub const MAX_SYNC_QUOTAS: usize = 64;
pub const MAX_SYNC_CREDITS: usize = 32;
pub const MAX_SYNC_CACHE_CANDIDATES: usize = MAX_SYNC_ACCOUNTS + 2;
pub type SyncAccountProfile = crate::accounts::AccountProfile;
pub const MAX_SYNC_WINDOW_DAYS: i64 = 35;
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncHourlyBucket {
    pub provider: ProviderId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    pub display_model: String,
    pub bucket_start_ms: i64,
    pub metrics: UsageMetrics,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncQuotaObservation {
    pub provider: ProviderId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    pub target_id: String,
    pub target_label: String,
    pub period_kind: QuotaPeriodKind,
    pub used_pct: Option<f64>,
    pub resets_at_ms: Option<i64>,
    pub event_time_ms: Option<i64>,
    pub event_time_trusted: bool,
    pub ingested_at_ms: i64,
    pub source_kind: QuotaSourceKind,
    pub account_confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncCreditObservation {
    pub provider: ProviderId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    pub event_time_ms: Option<i64>,
    pub ingested_at_ms: i64,
    pub plan_type: Option<String>,
    pub service_tier: Option<String>,
    pub state: CreditState,
    pub account_confirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncCacheCandidate {
    pub provider: ProviderId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    pub timestamp_ms: i64,
    pub non_cached_input_tokens: u64,
    pub cache_read_tokens: u64,
}

/// Strictly whitelisted per-device snapshot payload serialized to the Nutstore / local sync folder.
/// Never contains raw conversation text, file paths, path hashes, NTFS fingerprints, or credentials.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyncSnapshotPayload {
    pub schema_version: u32,
    pub group_id: String,
    pub device_id: String,
    pub device_name: String,
    pub generation: u64,
    pub seq: u64,
    pub exported_at_ms: i64,
    pub window_from_ms: i64,
    pub window_to_ms: i64,
    pub hourly_buckets: Vec<SyncHourlyBucket>,
    pub quotas: Vec<SyncQuotaObservation>,
    pub credits: Vec<SyncCreditObservation>,
    pub latest_cache_candidates: Vec<SyncCacheCandidate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<SyncAccountProfile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceSyncSnapshot {
    pub payload: SyncSnapshotPayload,
    pub payload_sha256: String,
}

fn is_safe_id(s: &str, max_len: usize) -> bool {
    !s.is_empty()
        && s.len() <= max_len
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn is_safe_label(s: &str, max_len: usize) -> bool {
    !s.is_empty()
        && s.chars().count() <= max_len
        && !s.chars().any(|c| c.is_control())
        && !s.contains("..")
}

pub fn is_valid_device_id(id: &str) -> bool {
    is_safe_id(id, 64)
}

impl SyncQuotaObservation {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.account_id.as_deref().is_some_and(|id| !account_matches_provider(id, self.provider)) {
            return Err("invalid quota account");
        }
        if !is_safe_id(&self.target_id, 48) || !is_safe_label(&self.target_label, 48) {
            return Err("invalid quota target metadata");
        }
        if self.used_pct.is_some_and(|pct| !pct.is_finite() || !(0.0..=100.0).contains(&pct)) {
            return Err("invalid quota percentage");
        }
        Ok(())
    }
}

impl SyncSnapshotPayload {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !matches!(self.schema_version, SYNC_SNAPSHOT_VERSION | SYNC_SNAPSHOT_VERSION_V2) {
            return Err("unsupported sync snapshot version");
        }
        if !is_safe_id(&self.group_id, 48) {
            return Err("invalid sync group_id");
        }
        if !is_safe_id(&self.device_id, 64) {
            return Err("invalid sync device_id");
        }
        if !is_safe_label(&self.device_name, 48) {
            return Err("invalid sync device_name");
        }
        if self.window_from_ms >= self.window_to_ms
            || self.window_from_ms.rem_euclid(HOUR_MS) != 0
            || self.window_to_ms.rem_euclid(HOUR_MS) != 0
        {
            return Err("sync window must be non-empty and hour-aligned");
        }
        let span = self
            .window_to_ms
            .checked_sub(self.window_from_ms)
            .ok_or("sync window overflow")?;
        if span > MAX_SYNC_WINDOW_DAYS * DAY_MS {
            return Err("sync window exceeds maximum allowed span");
        }
        if self.accounts.len() > MAX_SYNC_ACCOUNTS
            || self.hourly_buckets.len() > MAX_SYNC_BUCKETS
            || self.quotas.len() > MAX_SYNC_QUOTAS
            || self.credits.len() > MAX_SYNC_CREDITS
            || self.latest_cache_candidates.len() > MAX_SYNC_CACHE_CANDIDATES
        {
            return Err("sync snapshot exceeds element limits");
        }
        let account_links = self.hourly_buckets.iter().map(|b| (b.account_id.as_deref(), b.provider))
            .chain(self.quotas.iter().map(|q| (q.account_id.as_deref(), q.provider)))
            .chain(self.credits.iter().map(|c| (c.account_id.as_deref(), c.provider)))
            .chain(self.latest_cache_candidates.iter().map(|c| (c.account_id.as_deref(), c.provider)));
        let mut profiles = std::collections::HashSet::new();
        for profile in &self.accounts {
            profile.validate()?;
            if !profiles.insert(profile.account_id.as_str()) {
                return Err("duplicate account profile");
            }
        }
        if self.schema_version == SYNC_SNAPSHOT_VERSION && !self.accounts.is_empty() {
            return Err("account profiles require sync version 2");
        }
        for (id, provider) in account_links {
            if let Some(id) = id {
                if self.schema_version != SYNC_SNAPSHOT_VERSION_V2 || !account_matches_provider(id, provider) {
                    return Err("invalid sync account reference");
                }
            }
        }
        for b in &self.hourly_buckets {
            if !is_safe_label(&b.display_model, 96) {
                return Err("invalid bucket display_model");
            }
            if b.bucket_start_ms < self.window_from_ms
                || b.bucket_start_ms >= self.window_to_ms
                || b.bucket_start_ms.rem_euclid(HOUR_MS) != 0
            {
                return Err("bucket timestamp outside declared sync window");
            }
            if b.metrics.cost_micro_usd < 0 || b.metrics.cache_savings_micro_usd < 0 {
                return Err("negative cost metric in sync bucket");
            }
        }
        for q in &self.quotas {
            q.validate()?;
        }
        for c in &self.credits {
            if let Some(plan) = &c.plan_type {
                if !is_safe_label(plan, 48) {
                    return Err("invalid credit plan_type");
                }
            }
            if let Some(tier) = &c.service_tier {
                if !is_safe_label(tier, 48) {
                    return Err("invalid credit service_tier");
                }
            }
            if let CreditState::Limited {
                balance_text: Some(text),
            } = &c.state
            {
                if !is_safe_label(text, 48) {
                    return Err("invalid credit balance_text");
                }
            }
        }
        for cand in &self.latest_cache_candidates {
            if cand.non_cached_input_tokens == 0 && cand.cache_read_tokens == 0 {
                return Err("empty cache candidate");
            }
        }
        Ok(())
    }
}

impl DeviceSyncSnapshot {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.payload_sha256.len() != 64
            || !self
                .payload_sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit())
        {
            return Err("invalid payload_sha256");
        }
        self.payload.validate()
    }
}

/// Group-scoped LWW record. Restoring a device keeps a newer false record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceRetirement {
    pub device_id: String,
    pub retired: bool,
    pub updated_at_ms: i64,
    pub updated_by_device_id: String,
    pub reason: String,
}

impl DeviceRetirement {
    pub fn validate(&self) -> bool {
        is_safe_id(&self.device_id, 64) && is_safe_id(&self.updated_by_device_id, 64)
            && self.updated_at_ms >= 0 && self.reason.len() <= 256
    }
}
