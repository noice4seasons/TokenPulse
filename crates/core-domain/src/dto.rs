pub use crate::accounts::AccountSummaryDto;
use crate::models::{ProviderId, UsageMetrics};
use crate::quota::{CreditState, ProviderAvailability, QuotaPeriodKind, QuotaWindowState};
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;
const DAY_MS: i64 = 86_400_000;
const MAX_PAGE_SIZE: u32 = 200;

// Reject unsupported versions on both ingress and egress.
mod version {
    use super::PROTOCOL_VERSION;
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &u32, s: S) -> Result<S::Ok, S::Error> {
        if *v != PROTOCOL_VERSION {
            return Err(serde::ser::Error::custom("unsupported protocol version"));
        }
        s.serialize_u32(*v)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
        let v = u32::deserialize(d)?;
        if v != PROTOCOL_VERSION {
            return Err(serde::de::Error::custom("unsupported protocol version"));
        }
        Ok(v)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Coverage {
    Complete,
    Partial,
    Unknown,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AggregateDto {
    pub from_ms: i64,
    pub to_ms: i64,
    pub coverage: Coverage,
    pub metrics: UsageMetrics,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrivacyBadge {
    LocalOnly,
    VerifiedLoopbackEnabled,
    FolderSyncEnabled,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeviceSyncStatus {
    Local,
    Synced,
    Stale,
    Error,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceSyncSummaryDto {
    #[serde(default)]
    pub short_id: String,
    #[serde(default)]
    pub retired: bool,
    #[serde(default)]
    pub last_published_at_ms: Option<i64>,
    #[serde(default)]
    pub bucket_count: u64,
    #[serde(default)]
    pub same_machine_candidate: bool,
    #[serde(default)]
    pub empty_or_orphan_hint: bool,
    #[serde(default)]
    pub total_tokens: u64,
    #[serde(default)]
    pub total_requests: u64,
    #[serde(default)]
    pub total_cost_micro_usd: i64,
    pub device_id: String,
    pub device_name: String,
    pub is_local: bool,
    pub last_synced_at_ms: i64,
    pub today_tokens: u64,
    pub selected_range_tokens: u64,
    pub selected_range_requests: u64,
    pub selected_range_cost_micro_usd: i64,
    pub status: DeviceSyncStatus,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuotaBarDto {
    /// Display label supplied by the local adapter for the selected instance.
    pub target_label: String,
    pub period_kind: QuotaPeriodKind,
    pub state: QuotaWindowState,
    pub observed_at_ms: Option<i64>,
    pub account_confirmed: bool,
    #[serde(default)]
    pub source_device_name: Option<String>,
}
fn default_true() -> bool {
    true
}
fn default_coverage() -> Coverage {
    Coverage::Unknown
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlaySnapshotDto {
    #[serde(with = "version")]
    pub protocol_version: u32,
    #[serde(default = "default_true")]
    pub codex_enabled: bool,
    #[serde(default = "default_true")]
    pub antigravity_enabled: bool,
    pub codex: Vec<QuotaBarDto>,
    #[serde(default)]
    pub codex_account_label: Option<String>,
    #[serde(default)]
    pub antigravity_account_label: Option<String>,
    #[serde(default)]
    pub codex_plan_type: Option<String>,
    #[serde(default)]
    pub antigravity_plan_type: Option<String>,
    #[serde(default)]
    pub antigravity_cached: bool,
    pub antigravity: Vec<QuotaBarDto>,
    pub today_tokens: Option<u64>,
    pub today_coverage: Coverage,
    #[serde(default)]
    pub codex_today_tokens: Option<u64>,
    #[serde(default = "default_coverage")]
    pub codex_today_coverage: Coverage,
    #[serde(default)]
    pub antigravity_today_tokens: Option<u64>,
    #[serde(default = "default_coverage")]
    pub antigravity_today_coverage: Coverage,
    #[serde(default)]
    pub today_models: Vec<ModelUsageDto>,
    pub cache_hit_ratio: Option<f64>,
    pub latest_turn_cache_hit_ratio: Option<f64>,
    pub privacy_badge: PrivacyBadge,
    pub updated_at_ms: i64,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DailyTokenBreakdownDto {
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub non_cached_input_tokens: u64,
    #[serde(default)]
    pub cache_creation_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub reasoning_output_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
    #[serde(default)]
    pub request_count: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DailyHeatmapCellDto {
    #[serde(default)]
    pub codex: DailyTokenBreakdownDto,
    #[serde(default)]
    pub antigravity: DailyTokenBreakdownDto,
    pub date_utc_start_ms: i64,
    pub total_tokens: u64,
    pub request_count: u64,
    /// Intensity bucket in 0..=4 (0 = inactive, 1..=4 = quartile activity tiers).
    pub level: u8,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelUsageDto {
    pub display_model: String,
    pub provider: ProviderId,
    pub metrics: UsageMetrics,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreditCardDto {
    pub state: CreditState,
    pub plan_type: Option<String>,
    pub service_tier: Option<String>,
    pub event_time_ms: Option<i64>,
    pub ingested_at_ms: i64,
    pub account_confirmed: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderCardDto {
    pub provider: ProviderId,
    pub availability: ProviderAvailability,
    pub quotas: Vec<QuotaBarDto>,
    pub credits: Option<CreditCardDto>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DashboardSnapshotDto {
    #[serde(with = "version")]
    pub protocol_version: u32,
    pub today: AggregateDto,
    pub last_7_days: AggregateDto,
    pub last_30_days: AggregateDto,
    pub model_distribution: Vec<ModelUsageDto>,
    pub providers: Vec<ProviderCardDto>,
    /// Share of today's tokens with an exact API-equivalent estimate.
    pub priced_token_coverage_ratio: Option<f64>,
    /// Cache hit ratio of the most recent request with prompt input tokens.
    pub latest_turn_cache_hit_ratio: Option<f64>,
    /// Daily 5-tier activity heatmap cells ordered chronologically.
    pub daily_heatmap: Vec<DailyHeatmapCellDto>,
    /// Participating devices (local + synced peers) with usage breakdown and last sync timestamps.
    #[serde(default)]
    pub devices: Vec<DeviceSyncSummaryDto>,
    /// Selected device filter (`None` means all devices merged).
    #[serde(default)]
    pub selected_device_id: Option<String>,
    #[serde(default)]
    pub accounts: Vec<AccountSummaryDto>,
    #[serde(default)]
    pub selected_account_id: Option<String>,
    /// Timestamp of the local device's last published snapshot to the sync folder.
    #[serde(default)]
    pub sync_last_published_at_ms: Option<i64>,
    #[serde(default)]
    pub drive_pending: bool,
    /// Human-readable sync status warning/error if folder sync encountered an issue.
    #[serde(default)]
    pub sync_error: Option<String>,
    #[serde(default)]
    pub config_recovery_notice: Option<String>,
    #[serde(default)]
    pub active_device_count: usize,
    pub updated_at_ms: i64,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueryGranularity {
    Hour,
    Day,
    Month,
}
impl QueryGranularity {
    pub fn max_span_ms(self) -> i64 {
        match self {
            Self::Hour => 31 * DAY_MS,
            Self::Day => 366 * DAY_MS,
            Self::Month => 3660 * DAY_MS,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageQueryRequest {
    #[serde(with = "version")]
    pub protocol_version: u32,
    pub from_ms: i64,
    pub to_ms: i64,
    pub granularity: QueryGranularity,
    pub offset: u32,
    pub limit: u32,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryError {
    Version,
    TimeRange,
    Page,
    BucketOrder,
}
impl UsageQueryRequest {
    pub fn validate(&self) -> Result<(), QueryError> {
        if self.protocol_version != PROTOCOL_VERSION {
            return Err(QueryError::Version);
        }
        let span = self
            .to_ms
            .checked_sub(self.from_ms)
            .ok_or(QueryError::TimeRange)?;
        if !(1..=self.granularity.max_span_ms()).contains(&span) {
            return Err(QueryError::TimeRange);
        }
        if !(1..=MAX_PAGE_SIZE).contains(&self.limit)
            || self.offset.checked_add(self.limit).is_none()
        {
            return Err(QueryError::Page);
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageQueryResponse {
    #[serde(with = "version")]
    pub protocol_version: u32,
    pub request: UsageQueryRequest,
    /// May be coarser for historical queries outside detail retention.
    pub available_granularity: QueryGranularity,
    pub coverage: Coverage,
    pub rows: Vec<AggregateDto>,
    pub next_offset: Option<u32>,
}
impl UsageQueryResponse {
    pub fn validate(&self) -> Result<(), QueryError> {
        if self.protocol_version != PROTOCOL_VERSION {
            return Err(QueryError::Version);
        }
        self.request.validate()?;
        if self.available_granularity.max_span_ms() < self.request.granularity.max_span_ms() {
            return Err(QueryError::TimeRange);
        }
        if self.rows.len() > self.request.limit as usize {
            return Err(QueryError::Page);
        }
        if let Some(offset) = self.next_offset {
            if self.rows.is_empty() || offset != self.request.offset + self.rows.len() as u32 {
                return Err(QueryError::Page);
            }
        }
        let mut end = self.request.from_ms;
        for row in &self.rows {
            if row.from_ms < end || row.from_ms >= row.to_ms || row.to_ms > self.request.to_ms {
                return Err(QueryError::BucketOrder);
            }
            end = row.to_ms;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_snapshot_deserializes_legacy_payload_with_defaults() {
        let json = r#"{
            "protocol_version": 1,
            "codex": [],
            "antigravity": [],
            "today_tokens": 1234,
            "today_coverage": "Complete",
            "cache_hit_ratio": null,
            "latest_turn_cache_hit_ratio": null,
            "privacy_badge": "LocalOnly",
            "updated_at_ms": 1000
        }"#;
        let dto: OverlaySnapshotDto = serde_json::from_str(json).expect("legacy json should parse");
        assert!(dto.codex_enabled);
        assert!(dto.antigravity_enabled);
        assert_eq!(dto.codex_today_tokens, None);
        assert_eq!(dto.codex_today_coverage, Coverage::Unknown);
        assert_eq!(dto.antigravity_today_tokens, None);
        assert_eq!(dto.antigravity_today_coverage, Coverage::Unknown);
        assert!(dto.today_models.is_empty());
    }
}
