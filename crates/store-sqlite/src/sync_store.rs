use crate::{
    json_column, parse_provider, provider,
    query::ExactRange,
    schema::retained,
    timezone::{daily_bounds_utc, TimeZoneSpec, DAY_MS, HOUR_MS},
    Result, StoreError, StoreHandle,
};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};
use std::{
    cmp::Ordering,
    collections::{btree_map::Entry, BTreeMap},
    sync::atomic::Ordering::Relaxed,
};
use tokenpulse_core_domain::{
    accounts::{account_scope, AccountSummaryDto},
    dto::{
        CreditCardDto, QuotaBarDto, AggregateDto, Coverage, DailyHeatmapCellDto, DailyTokenBreakdownDto, DeviceSyncStatus, DeviceSyncSummaryDto,
        ModelUsageDto, QueryGranularity,
    },
    models::{ProviderId, UsageMetrics},
    quota::{CreditObservation, CreditState, QuotaObservation, QuotaPeriodKind},
    sync::{
        DeviceRetirement, DeviceSyncSnapshot, SyncCacheCandidate, SyncCreditObservation, SyncHourlyBucket,
        SyncQuotaObservation, SyncSnapshotPayload, MAX_SYNC_ACCOUNTS, MAX_SYNC_CREDITS,
        MAX_SYNC_QUOTAS, SYNC_SNAPSHOT_VERSION, SYNC_SNAPSHOT_VERSION_V2,
    },
};

const PROVIDERS: [ProviderId; 2] = [ProviderId::Antigravity, ProviderId::Codex];
const FUTURE_TOLERANCE_MS: i64 = 300_000;
const RESET_TOLERANCE_MS: u64 = 120_000;

#[derive(Debug, Clone)]
pub struct ExportSyncParams {
    pub group_id: String,
    pub device_id: String,
    pub device_name: String,
    pub generation: u64,
    pub seq: u64,
    pub now_ms: i64,
    pub window_days: u32,
    pub include_credits: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteImportOutcome {
    Imported,
    Unchanged,
    IgnoredStale,
    ConflictQuarantined,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceScope {
    All,
    LocalOnly,
    Remote(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedQuota {
    pub observation: QuotaObservation,
    pub source_device_name: Option<String>,
    pub account_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LocalDeviceMeta {
    pub device_id: String,
    pub device_name: String,
    pub last_synced_at_ms: i64,
}

impl StoreHandle {
    pub fn merge_retirements(
        &self,
        group: &str,
        changes: Vec<DeviceRetirement>,
    ) -> Result<Vec<DeviceRetirement>> {
        let group = group.to_owned();
        self.queued(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            for item in changes {
                if !item.validate() { return Err(StoreError::Invalid("invalid retirement record")); }
                tx.execute(
                    "INSERT INTO sync_retired_device (group_id,device_id,retired,updated_at_ms,updated_by_device_id,reason)
                     VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(group_id,device_id) DO UPDATE SET
                        retired=excluded.retired, updated_at_ms=excluded.updated_at_ms,
                        updated_by_device_id=excluded.updated_by_device_id, reason=excluded.reason
                     WHERE (excluded.updated_at_ms,excluded.updated_by_device_id,excluded.retired,excluded.reason)
                         > (updated_at_ms,updated_by_device_id,retired,reason)",
                    params![group,item.device_id,item.retired,item.updated_at_ms,item.updated_by_device_id,item.reason],
                )?;
            }
            let records = tx.prepare("SELECT device_id,retired,updated_at_ms,updated_by_device_id,reason
                 FROM sync_retired_device WHERE group_id=?1 ORDER BY device_id")?
                .query_map([group], |r| Ok(DeviceRetirement {
                    device_id:r.get(0)?, retired:r.get(1)?, updated_at_ms:r.get(2)?,
                    updated_by_device_id:r.get(3)?, reason:r.get(4)?,
                }))?.collect::<rusqlite::Result<Vec<_>>>()?;
            tx.commit()?;
            Ok(records)
        })
    }

    pub fn peer_generation(&self, group: &str, id: &str) -> Result<Option<u64>> {
        let (group, id) = (group.to_owned(), id.to_owned());
        snapshot(self, move |db| {
            Ok(db.query_row(
            "SELECT generation FROM sync_peer WHERE group_id=?1 AND device_id=?2 AND payload_sha256<>''",
            params![group,id], |r| r.get(0)).optional()?)
        })
    }

    pub fn record_peer_scan(
        &self,
        group: &str,
        id: &str,
        same_machine: bool,
        orphan: bool,
    ) -> Result<()> {
        let (group, id) = (group.to_owned(), id.to_owned());
        self.queued(move |db| {
            let tx = db.transaction()?;
            tx.execute(
                "DELETE FROM sync_peer WHERE device_id=?1 AND group_id<>?2",
                params![id, group],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO sync_peer
                (device_id,group_id,device_name,generation,seq,exported_at_ms,imported_at_ms,
                 window_from_ms,window_to_ms,payload_sha256,status)
                VALUES (?1,?2,?1,0,0,0,0,0,0,'','orphan')",
                params![id, group],
            )?;
            tx.execute(
                "INSERT INTO sync_peer_scan VALUES (?1,?2,?3) ON CONFLICT(device_id)
                DO UPDATE SET same_machine=excluded.same_machine,orphan=excluded.orphan",
                params![id, same_machine, orphan],
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    pub fn export_local_sync_payload(&self, params: ExportSyncParams) -> Result<SyncSnapshotPayload> {
        snapshot(self, move |db| export_local(db, params))
    }

    pub fn upsert_remote_sync_snapshot(
        &self,
        snapshot: DeviceSyncSnapshot,
        imported_at_ms: i64,
    ) -> Result<RemoteImportOutcome> {
        snapshot.validate().map_err(StoreError::Invalid)?;
        self.queued(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let outcome = import_remote(&tx, snapshot, imported_at_ms)?;
            tx.commit()?;
            Ok(outcome)
        })
    }

    pub fn record_remote_peer_error(
        &self,
        device_id: &str,
        group_id: &str,
        device_name: &str,
        now_ms: i64,
        error_text: &str,
    ) -> Result<()> {
        let (device_id, group_id, device_name, error_text) = (
            device_id.to_owned(),
            group_id.to_owned(),
            device_name.to_owned(),
            error_text.to_owned(),
        );
        self.queued(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute(
                "DELETE FROM sync_peer WHERE device_id=?1 AND group_id<>?2",
                params![device_id, group_id],
            )?;
            tx.execute(
                "INSERT INTO sync_peer (device_id,group_id,device_name,generation,seq,exported_at_ms,
                    imported_at_ms,window_from_ms,window_to_ms,payload_sha256,status,error_text)
                 VALUES (?1,?2,?3,0,0,0,?4,0,0,'','error',?5)
                 ON CONFLICT(device_id) DO UPDATE SET device_name=excluded.device_name,
                    imported_at_ms=excluded.imported_at_ms,status='error',error_text=excluded.error_text",
                params![device_id, group_id, device_name, now_ms, error_text],
            )?;
            tx.commit()?;
            Ok(())
        })
    }

    pub fn prune_remote_peers(
        &self,
        active_group_id: &str,
        present_device_ids: &[String],
    ) -> Result<usize> {
        let group_id = active_group_id.to_owned();
        let present = serde_json::to_string(present_device_ids)?;
        self.queued(move |db| {
            Ok(db.execute(
                "DELETE FROM sync_peer WHERE group_id<>?1
                   OR device_id NOT IN (SELECT value FROM json_each(?2))",
                params![group_id, present],
            )?)
        })
    }

    pub fn clear_remote_peers(&self) -> Result<usize> {
        self.queued(|db| Ok(db.execute("DELETE FROM sync_peer", [])?))
    }

    pub fn query_merged_exact_range(
        &self,
        from_ms: i64,
        to_ms: i64,
        provider_filter: Option<ProviderId>,
        device_scope: DeviceScope,
    ) -> Result<ExactRange> {
        self.query_merged_exact_range_for_account(from_ms, to_ms, provider_filter, device_scope, None)
    }

    pub fn query_merged_exact_range_for_account(
        &self,
        from_ms: i64,
        to_ms: i64,
        provider_filter: Option<ProviderId>,
        device_scope: DeviceScope,
        account_id: Option<&str>,
    ) -> Result<ExactRange> {
        let account_id = account_id.map(str::to_owned);
        snapshot(self, move |db| {
            merged_exact(db, from_ms, to_ms, provider_filter, &device_scope, account_id.as_deref())
        })
    }

    pub fn query_merged_accounts(
        &self,
        from_ms: i64,
        to_ms: i64,
        now_ms: i64,
        local_device_name: Option<&str>,
        scope: DeviceScope,
    ) -> Result<Vec<AccountSummaryDto>> {
        let local_device_name = local_device_name.map(str::to_owned);
        snapshot(self, move |db| {
            let mut profiles = crate::accounts::merged_profiles(db, local_device_name.as_deref(), &scope)?;
            if scope != DeviceScope::All {
                // Device filters narrow observations and totals. Account edits are shared.
                let group_profiles: BTreeMap<_, _> = crate::accounts::merged_profiles(
                    db, local_device_name.as_deref(), &DeviceScope::All,
                )?.into_iter().map(|(profile, _)| (profile.account_id.clone(), profile)).collect();
                for (profile, _) in &mut profiles {
                    if let Some(shared) = group_profiles.get(&profile.account_id) {
                        profile.alias.clone_from(&shared.alias);
                        profile.alias_updated_at_ms = shared.alias_updated_at_ms;
                        profile.archived = shared.archived;
                        profile.deleted_at_ms = shared.deleted_at_ms;
                        profile.last_seen_ms = shared.last_seen_ms;
                    }
                }
            }
            let mut accounts = Vec::new();
            for (profile, source_device_name) in profiles {
                if profile.deleted_at_ms > 0 && profile.deleted_at_ms >= profile.last_seen_ms {
                    continue;
                }
                let id = Some(profile.account_id.as_str());
                let quotas = resolve_quotas(db, Some(profile.provider), local_device_name.as_deref(), now_ms, &scope, id)?
                    .into_iter().map(|resolved| {
                        let q = resolved.observation;
                        QuotaBarDto {
                            state: q.window_state(now_ms),
                            observed_at_ms: Some(trusted_quota_time(&q).unwrap_or(q.ingested_at_ms)),
                            period_kind: q.period_kind,
                            target_label: q.target_label,
                            account_confirmed: q.account_confirmed,
                            source_device_name: resolved.source_device_name,
                        }
                    }).collect();
                let credits = resolve_credit(db, profile.provider, now_ms, &scope, id)?.map(|c| CreditCardDto {
                    state: c.state, plan_type: c.plan_type, service_tier: c.service_tier,
                    event_time_ms: c.event_time_ms, ingested_at_ms: c.ingested_at_ms,
                    account_confirmed: c.account_confirmed,
                });
                let metrics = merged_exact(db, from_ms, to_ms, Some(profile.provider), &scope, id)?.aggregate.metrics;
                accounts.push(AccountSummaryDto {
                    display_label: profile.display_label().to_owned(),
                    account_id: profile.account_id,
                    provider: profile.provider,
                    short_id: profile.short_id,
                    masked_identity: profile.masked_identity,
                    alias: profile.alias,
                    plan_type: profile.plan_type,
                    first_seen_ms: profile.first_seen_ms,
                    last_seen_ms: profile.last_seen_ms,
                    is_active: profile.is_active,
                    archived: profile.archived,
                    alias_updated_at_ms: profile.alias_updated_at_ms,
                    quotas, credits, source_device_name,
                    range_tokens: metrics.total_tokens,
                    range_requests: metrics.request_count,
                    range_cost_micro_usd: metrics.cost_micro_usd,
                });
            }
            accounts.sort_by_key(|a| (a.archived, !a.is_active, std::cmp::Reverse(a.last_seen_ms)));
            Ok(accounts)
        })
    }

    pub fn query_merged_quotas(
        &self,
        provider_filter: Option<ProviderId>,
        local_device_name: &str,
        now_ms: i64,
    ) -> Result<Vec<ResolvedQuota>> {
        self.query_quotas_for_account(provider_filter, Some(local_device_name), now_ms, DeviceScope::All, None)
    }

    pub fn query_quotas_for_account(
        &self, p: Option<ProviderId>, local_device_name: Option<&str>, now_ms: i64,
        scope: DeviceScope, account_id: Option<&str>,
    ) -> Result<Vec<ResolvedQuota>> {
        let local_device_name = local_device_name.map(str::to_owned);
        let account_id = account_id.map(str::to_owned);
        snapshot(self, move |db| {
            resolve_quotas(db, p, local_device_name.as_deref(), now_ms, &scope, account_id.as_deref())
        })
    }

    pub fn query_merged_credit(
        &self,
        provider_filter: ProviderId,
        now_ms: i64,
    ) -> Result<Option<CreditObservation>> {
        self.query_credit_for_account(provider_filter, now_ms, DeviceScope::All, None)
    }

    pub fn query_credit_for_account(
        &self, p: ProviderId, now_ms: i64, scope: DeviceScope, account_id: Option<&str>,
    ) -> Result<Option<CreditObservation>> {
        let account_id = account_id.map(str::to_owned);
        snapshot(self, move |db| resolve_credit(db, p, now_ms, &scope, account_id.as_deref()))
    }

    pub fn remote_quota_snapshot(&self, p: ProviderId, id: &str, now: i64)
        -> Result<(Vec<QuotaObservation>, Option<CreditObservation>)> {
        let scope = DeviceScope::Remote(id.to_owned());
        snapshot(self, move |db| Ok((
            resolve_quotas(db, Some(p), None, now, &scope, Some(""))?.into_iter().map(|r| r.observation).collect(),
            resolve_credit(db, p, now, &scope, Some(""))?,
        )))
    }

    pub fn query_merged_latest_turn_cache_ratio(
        &self,
        provider_filter: Option<ProviderId>,
        device_scope: DeviceScope,
        now_ms: i64,
    ) -> Result<Option<f64>> {
        self.query_merged_latest_turn_cache_ratio_for_account(provider_filter, device_scope, now_ms, None)
    }

    pub fn query_merged_latest_turn_cache_ratio_for_account(
        &self, provider_filter: Option<ProviderId>, device_scope: DeviceScope, now_ms: i64,
        account_id: Option<&str>,
    ) -> Result<Option<f64>> {
        let account_id = account_id.map(str::to_owned);
        snapshot(self, move |db| {
            let cutoff = now_ms.saturating_add(FUTURE_TOLERANCE_MS);
            let account = account_id.as_deref();
            let local = if matches!(device_scope, DeviceScope::Remote(_)) {
                None
            } else {
                local_cache_candidate(db, provider_filter, cutoff, account)?
            };
            let remote = match &device_scope {
                DeviceScope::LocalOnly => None,
                DeviceScope::All => remote_cache_candidate(db, provider_filter, cutoff, None, account)?,
                DeviceScope::Remote(id) => {
                    remote_cache_candidate(db, provider_filter, cutoff, Some(id), account)?
                }
            };
            let winner = match (local, remote) {
                (Some(local), Some(remote)) if local.timestamp_ms >= remote.timestamp_ms => {
                    Some(local)
                }
                (local, remote) => remote.or(local),
            };
            Ok(winner.and_then(|candidate| {
                let total = u128::from(candidate.non_cached_input_tokens)
                    + u128::from(candidate.cache_read_tokens);
                (total > 0).then(|| candidate.cache_read_tokens as f64 / total as f64)
            }))
        })
    }

    pub fn query_merged_daily_heatmap(
        &self,
        now_ms: i64,
        days: u32,
        tz: TimeZoneSpec,
        provider_filter: Option<ProviderId>,
        device_scope: DeviceScope,
    ) -> Result<Vec<DailyHeatmapCellDto>> {
        self.query_merged_daily_heatmap_for_account(now_ms, days, tz, provider_filter, device_scope, None)
    }

    pub fn query_merged_daily_heatmap_for_account(
        &self, now_ms: i64, days: u32, tz: TimeZoneSpec, provider_filter: Option<ProviderId>,
        device_scope: DeviceScope, account_id: Option<&str>,
    ) -> Result<Vec<DailyHeatmapCellDto>> {
        let account_id = account_id.map(str::to_owned);
        snapshot(self, move |db| {
            daily_heatmap(db, now_ms, days, tz, provider_filter, &device_scope, account_id.as_deref())
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn query_device_summaries(
        &self,
        now_ms: i64,
        range_from_ms: i64,
        range_to_ms: i64,
        today_from_ms: i64,
        today_to_ms: i64,
        provider_filter: Option<ProviderId>,
        local: LocalDeviceMeta,
    ) -> Result<Vec<DeviceSyncSummaryDto>> {
        self.query_device_summaries_for_account(now_ms, range_from_ms, range_to_ms, today_from_ms,
            today_to_ms, provider_filter, local, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn query_device_summaries_for_account(
        &self, now_ms: i64, range_from_ms: i64, range_to_ms: i64, today_from_ms: i64,
        today_to_ms: i64, provider_filter: Option<ProviderId>, local: LocalDeviceMeta,
        account_id: Option<&str>,
    ) -> Result<Vec<DeviceSyncSummaryDto>> {
        let account_id = account_id.map(str::to_owned);
        snapshot(self, move |db| {
            let account = account_id.as_deref();
            let usage = |scope: &DeviceScope| -> Result<(UsageMetrics, UsageMetrics)> {
                let range = merged_exact(db, range_from_ms, range_to_ms, provider_filter, scope, account)?;
                let today = merged_exact(db, today_from_ms, today_to_ms, provider_filter, scope, account)?;
                Ok((range.aggregate.metrics, today.aggregate.metrics))
            };
            let (range, today) = usage(&DeviceScope::LocalOnly)?;
            let local_totals: (u64,u64,u64,i64) = db.query_row(
                "SELECT count(*),coalesce(sum(tokens),0),coalesce(sum(requests),0),coalesce(sum(cost),0)
                 FROM (SELECT sum(total_tokens) tokens,sum(request_count) requests,sum(cost_micro_usd) cost
                 FROM usage_bucket WHERE bucket_kind='hour' GROUP BY provider,display_model,bucket_start_ms,account_id)",
                [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
            let mut summaries = vec![DeviceSyncSummaryDto {
                short_id: short_id(&local.device_id),
                retired: false,
                same_machine_candidate: false,
                empty_or_orphan_hint: false,
                last_published_at_ms: (local.last_synced_at_ms > 0)
                    .then_some(local.last_synced_at_ms),
                bucket_count: local_totals.0,
                total_tokens: local_totals.1,
                total_requests: local_totals.2,
                total_cost_micro_usd: local_totals.3,
                device_id: local.device_id,
                device_name: local.device_name,
                is_local: true,
                last_synced_at_ms: local.last_synced_at_ms,
                today_tokens: today.total_tokens,
                selected_range_tokens: range.total_tokens,
                selected_range_requests: range.request_count,
                selected_range_cost_micro_usd: range.cost_micro_usd,
                status: DeviceSyncStatus::Local,
            }];
            let mut stmt = db.prepare_cached(
                "SELECT p.device_id,p.device_name,p.exported_at_ms,p.status,
                     coalesce(r.retired,0),coalesce(s.same_machine,0),coalesce(s.orphan,0),
                     count(b.device_id),coalesce(sum(b.total_tokens),0),coalesce(sum(b.request_count),0),
                     coalesce(sum(b.cost_micro_usd),0)
                 FROM sync_peer p LEFT JOIN sync_retired_device r USING(group_id,device_id)
                 LEFT JOIN sync_peer_scan s USING(device_id)
                 LEFT JOIN remote_usage_bucket b USING(device_id)
                 GROUP BY p.device_id ORDER BY p.exported_at_ms DESC,p.device_id",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let device_id: String = row.get(0)?;
                let exported_at_ms: i64 = row.get(2)?;
                let status = if row.get::<_, String>(3)? == "error" {
                    DeviceSyncStatus::Error
                } else if now_ms.saturating_sub(exported_at_ms) > 24 * HOUR_MS {
                    DeviceSyncStatus::Stale
                } else {
                    DeviceSyncStatus::Synced
                };
                let (range, today) = usage(&DeviceScope::Remote(device_id.clone()))?;
                summaries.push(DeviceSyncSummaryDto {
                    short_id: short_id(&device_id),
                    retired: row.get(4)?,
                    same_machine_candidate: !row.get::<_, bool>(4)? && row.get(5)?,
                    empty_or_orphan_hint: row.get(6)?,
                    bucket_count: row.get(7)?,
                    total_tokens: row.get(8)?,
                    total_requests: row.get(9)?,
                    total_cost_micro_usd: row.get(10)?,
                    last_published_at_ms: (exported_at_ms > 0).then_some(exported_at_ms),
                    device_id,
                    device_name: row.get(1)?,
                    is_local: false,
                    last_synced_at_ms: exported_at_ms,
                    today_tokens: today.total_tokens,
                    selected_range_tokens: range.total_tokens,
                    selected_range_requests: range.request_count,
                    selected_range_cost_micro_usd: range.cost_micro_usd,
                    status,
                });
            }
            Ok(summaries)
        })
    }
}

fn short_id(id: &str) -> String {
    id.chars()
        .skip(id.chars().count().saturating_sub(8))
        .collect()
}

fn snapshot<T: Send + 'static>(
    store: &StoreHandle,
    f: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
) -> Result<T> {
    let cancel = store.cancel.clone();
    store.read(move |db| {
        if cancel.as_ref().is_some_and(|v| v.load(Relaxed)) {
            return Err(StoreError::Cancelled);
        }
        if let Some(v) = cancel.clone() {
            db.progress_handler(500, Some(move || v.load(Relaxed)));
        }
        let result = (|| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Deferred)?;
            let out = f(&tx)?;
            tx.commit()?;
            Ok(out)
        })();
        db.progress_handler(0, None::<fn() -> bool>);
        if cancel.as_ref().is_some_and(|v| v.load(Relaxed)) {
            Err(StoreError::Cancelled)
        } else {
            result
        }
    })
}

const METRIC_COLUMNS: &str = "request_count,input_tokens,non_cached_input_tokens,cache_read_tokens,
    cache_creation_tokens,output_tokens,reasoning_output_tokens,total_tokens,priced_request_count,
    unpriced_request_count,priced_tokens,cost_micro_usd,cache_savings_micro_usd";
const METRIC_SUMS: &str = "sum(request_count),sum(input_tokens),sum(non_cached_input_tokens),
    sum(cache_read_tokens),sum(cache_creation_tokens),sum(output_tokens),sum(reasoning_output_tokens),
    sum(total_tokens),sum(priced_request_count),sum(unpriced_request_count),sum(priced_tokens),
    sum(cost_micro_usd),sum(cache_savings_micro_usd)";

fn read_metrics(row: &Row<'_>, start: usize) -> rusqlite::Result<UsageMetrics> {
    Ok(UsageMetrics {
        request_count: row.get(start)?,
        input_tokens: row.get(start + 1)?,
        non_cached_input_tokens: row.get(start + 2)?,
        cache_read_tokens: row.get(start + 3)?,
        cache_creation_tokens: row.get(start + 4)?,
        output_tokens: row.get(start + 5)?,
        reasoning_output_tokens: row.get(start + 6)?,
        total_tokens: row.get(start + 7)?,
        priced_request_count: row.get(start + 8)?,
        unpriced_request_count: row.get(start + 9)?,
        priced_tokens: row.get(start + 10)?,
        cost_micro_usd: row.get(start + 11)?,
        cache_savings_micro_usd: row.get(start + 12)?,
    })
}

fn export_local(db: &Connection, params: ExportSyncParams) -> Result<SyncSnapshotPayload> {
    let window_to_ms = params
        .now_ms
        .checked_add(HOUR_MS - params.now_ms.rem_euclid(HOUR_MS))
        .ok_or(StoreError::Invalid("sync window overflow"))?;
    let window_from_ms = window_to_ms
        .checked_sub(i64::from(params.window_days.clamp(1, 34)) * DAY_MS)
        .ok_or(StoreError::Invalid("sync window overflow"))?;
    let sql = format!(
        "SELECT provider,display_model,bucket_start_ms,account_id,{METRIC_SUMS}
         FROM usage_bucket WHERE bucket_kind='hour' AND bucket_start_ms>=?1 AND bucket_start_ms<?2
         GROUP BY provider,display_model,bucket_start_ms,account_id HAVING sum(request_count)>0
         ORDER BY provider,display_model,bucket_start_ms,account_id"
    );
    let mut stmt = db.prepare_cached(&sql)?;
    let hourly_buckets = stmt
        .query_map(params![window_from_ms, window_to_ms], |row| {
            Ok(SyncHourlyBucket {
                account_id: crate::writer::nonempty(row.get(3)?),
                provider: parse_provider(&row.get::<_, String>(0)?)?,
                display_model: row.get(1)?,
                bucket_start_ms: row.get(2)?,
                metrics: read_metrics(row, 4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut accounts = crate::accounts::local_profiles(db)?;
    accounts.sort_by_key(|p| (!p.is_active, std::cmp::Reverse(p.last_seen_ms.max(p.deleted_at_ms))));
    accounts.truncate(MAX_SYNC_ACCOUNTS);
    if !params.include_credits {
        for account in &mut accounts {
            account.plan_type = None;
        }
    }
    let mut quotas = Vec::new();
    let mut credits = Vec::new();
    let mut latest_cache_candidates = Vec::new();
    let local = DeviceScope::LocalOnly;
    let sources = accounts.iter()
        .filter(|p| p.deleted_at_ms == 0)
        .map(|p| (p.provider, p.account_id.as_str()))
        .chain(PROVIDERS.into_iter().map(|provider| (provider, "")));
    for (provider, id) in sources {
        for row in resolve_quotas(db, Some(provider), None, params.now_ms, &local, Some(id))? {
            let q = row.observation;
            let row = SyncQuotaObservation {
                account_id: row.account_id,
                provider: q.provider,
                target_id: q.target_id,
                target_label: q.target_label,
                period_kind: q.period_kind,
                used_pct: q.used_pct,
                resets_at_ms: q.resets_at_ms,
                event_time_ms: q.event_time_ms,
                event_time_trusted: q.event_time_trusted,
                ingested_at_ms: q.ingested_at_ms,
                source_kind: q.source_kind,
                account_confirmed: q.account_confirmed,
            };
            if row.validate().is_ok() {
                quotas.push(row);
            }
        }
        if params.include_credits {
            if let Some(c) = resolve_credit(db, provider, params.now_ms, &local, Some(id))? {
                credits.push(SyncCreditObservation {
                    account_id: (!id.is_empty()).then(|| id.to_owned()),
                    provider: c.provider,
                    event_time_ms: c.event_time_ms,
                    ingested_at_ms: c.ingested_at_ms,
                    plan_type: c.plan_type,
                    service_tier: c.service_tier,
                    state: c.state,
                    account_confirmed: c.account_confirmed,
                });
            }
        }
        if let Some(candidate) = local_cache_candidate(db, Some(provider), i64::MAX, Some(id))? {
            latest_cache_candidates.push(candidate);
        }
    }
    let is_v2 = !accounts.is_empty() || hourly_buckets.iter().any(|b| b.account_id.is_some());
    let quota_limit = if is_v2 { MAX_SYNC_QUOTAS } else { 32 };
    if quotas.len() > quota_limit {
        // Prefer standard windows over model-specific quotas at the protocol limit.
        quotas.sort_by_key(|q| (q.provider == ProviderId::Antigravity,
            matches!(q.period_kind, QuotaPeriodKind::Unknown(_))));
        quotas.truncate(quota_limit);
    }
    credits.truncate(MAX_SYNC_CREDITS);
    accounts.sort_by(|a, b| a.account_id.cmp(&b.account_id));
    let payload = SyncSnapshotPayload {
        accounts,
        schema_version: if is_v2 { SYNC_SNAPSHOT_VERSION_V2 } else { SYNC_SNAPSHOT_VERSION },
        group_id: params.group_id,
        device_id: params.device_id,
        device_name: params.device_name,
        generation: params.generation,
        seq: params.seq,
        exported_at_ms: params.now_ms,
        window_from_ms,
        window_to_ms,
        hourly_buckets,
        quotas,
        credits,
        latest_cache_candidates,
    };
    payload.validate().map_err(StoreError::Invalid)?;
    Ok(payload)
}

fn import_remote(
    db: &Connection,
    snapshot: DeviceSyncSnapshot,
    imported_at_ms: i64,
) -> Result<RemoteImportOutcome> {
    let DeviceSyncSnapshot {
        payload,
        payload_sha256,
    } = snapshot;
    let id = &payload.device_id;
    let previous: Option<(u64, u64, String)> = db
        .query_row(
            "SELECT generation,seq,payload_sha256 FROM sync_peer
             WHERE device_id=?1 AND group_id=?2",
            params![id, payload.group_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    // An error recorded before the first import has no accepted sequence.
    if let Some((generation, seq, sha)) = previous.filter(|(_, _, sha)| !sha.is_empty()) {
        match (payload.generation, payload.seq).cmp(&(generation, seq)) {
            Ordering::Less => return Ok(RemoteImportOutcome::IgnoredStale),
            Ordering::Equal if payload_sha256 == sha => {
                db.execute(
                    "UPDATE sync_peer SET device_name=?2,imported_at_ms=?3,status='synced',
                        error_text=NULL WHERE device_id=?1",
                    params![id, payload.device_name, imported_at_ms],
                )?;
                return Ok(RemoteImportOutcome::Unchanged);
            }
            Ordering::Equal => {
                db.execute(
                    "UPDATE sync_peer SET imported_at_ms=?2,status='error',error_text=?3
                     WHERE device_id=?1",
                    params![id, imported_at_ms, "conflicting snapshot payload for same sequence"],
                )?;
                return Ok(RemoteImportOutcome::ConflictQuarantined);
            }
            Ordering::Greater => {}
        }
    }
    db.execute(
        "INSERT INTO sync_peer (device_id,group_id,device_name,generation,seq,exported_at_ms,
            imported_at_ms,window_from_ms,window_to_ms,payload_sha256,status,error_text)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'synced',NULL)
         ON CONFLICT(device_id) DO UPDATE SET group_id=excluded.group_id,
            device_name=excluded.device_name,generation=excluded.generation,seq=excluded.seq,
            exported_at_ms=excluded.exported_at_ms,imported_at_ms=excluded.imported_at_ms,
            window_from_ms=excluded.window_from_ms,window_to_ms=excluded.window_to_ms,
            payload_sha256=excluded.payload_sha256,status='synced',error_text=NULL",
        params![id, payload.group_id, payload.device_name, payload.generation, payload.seq,
                payload.exported_at_ms, imported_at_ms, payload.window_from_ms,
                payload.window_to_ms, payload_sha256],
    )?;
    for sql in [
        "DELETE FROM remote_usage_bucket WHERE device_id=?1",
        "DELETE FROM remote_quota_observation WHERE device_id=?1",
        "DELETE FROM remote_credit_observation WHERE device_id=?1",
        "DELETE FROM remote_cache_candidate WHERE device_id=?1",
        "DELETE FROM remote_ai_account WHERE device_id=?1",
    ] {
        db.execute(sql, [id])?;
    }
    for profile in &payload.accounts {
        db.execute("INSERT INTO remote_ai_account VALUES(?1,?2,?3)",
            params![id, profile.account_id, serde_json::to_string(profile)?])?;
    }
    let mut buckets = db.prepare_cached(&format!(
        "INSERT INTO remote_usage_bucket (device_id,provider,display_model,bucket_start_ms,
            {METRIC_COLUMNS},account_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)"
    ))?;
    for b in payload.hourly_buckets {
        let m = b.metrics;
        buckets.execute(params![
            id, provider(b.provider), b.display_model, b.bucket_start_ms, m.request_count,
            m.input_tokens, m.non_cached_input_tokens, m.cache_read_tokens,
            m.cache_creation_tokens, m.output_tokens, m.reasoning_output_tokens, m.total_tokens,
            m.priced_request_count, m.unpriced_request_count, m.priced_tokens, m.cost_micro_usd,
            m.cache_savings_micro_usd, b.account_id.as_deref().unwrap_or(""),
        ])?;
    }
    let mut quotas = db.prepare_cached(
        "INSERT INTO remote_quota_observation (device_id,provider,target_id,period_kind,
            effective_ms,event_time_ms,resets_at_ms,ingested_at_ms,observation_json,account_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
    )?;
    for q in payload.quotas {
        let effective = q
            .event_time_ms
            .filter(|_| q.event_time_trusted)
            .unwrap_or(q.ingested_at_ms);
        quotas.execute(params![
            id, provider(q.provider), q.target_id, serde_json::to_string(&q.period_kind)?,
            effective, q.event_time_ms, q.resets_at_ms, q.ingested_at_ms, serde_json::to_string(&q)?,
            q.account_id.as_deref().unwrap_or(""),
        ])?;
    }
    let mut credits = db.prepare_cached(
        "INSERT INTO remote_credit_observation (device_id,provider,effective_ms,event_time_ms,
            ingested_at_ms,plan_type,service_tier,state_json,account_confirmed,account_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
    )?;
    for c in payload.credits {
        credits.execute(params![
            id, provider(c.provider), c.event_time_ms.unwrap_or(c.ingested_at_ms), c.event_time_ms,
            c.ingested_at_ms, c.plan_type, c.service_tier, serde_json::to_string(&c.state)?,
            c.account_confirmed, c.account_id.as_deref().unwrap_or(""),
        ])?;
    }
    let mut cache = db.prepare_cached(
        "INSERT INTO remote_cache_candidate (device_id,provider,timestamp_ms,
            non_cached_input_tokens,cache_read_tokens,account_id) VALUES (?1,?2,?3,?4,?5,?6)",
    )?;
    for c in payload.latest_cache_candidates {
        cache.execute(params![
            id, provider(c.provider), c.timestamp_ms, c.non_cached_input_tokens, c.cache_read_tokens,
            c.account_id.as_deref().unwrap_or(""),
        ])?;
    }
    Ok(RemoteImportOutcome::Imported)
}

pub(crate) fn merged_exact(
    db: &Connection,
    from: i64,
    to: i64,
    p: Option<ProviderId>,
    scope: &DeviceScope,
    account_id: Option<&str>,
) -> Result<ExactRange> {
    if from >= to {
        return Err(StoreError::Invalid("empty time range"));
    }
    let left = from.checked_add((HOUR_MS - from.rem_euclid(HOUR_MS)) % HOUR_MS);
    let right = to.checked_sub(to.rem_euclid(HOUR_MS));
    let interior = left.zip(right).filter(|(a, b)| a < b);
    let detail = |lo: &str, hi: &str| {
        format!(
            "SELECT provider,display_model,{METRIC_COLUMNS} FROM entry_metrics
             WHERE timestamp_ms>={lo} AND timestamp_ms<{hi} AND (?3 IS NULL OR provider=?3) AND (?7 IS NULL OR account_id=?7)"
        )
    };
    let remote_id = match scope {
        DeviceScope::Remote(id) => Some(id.as_str()),
        _ => None,
    };
    let mut parts = Vec::new();
    if remote_id.is_none() {
        if let Some((a, b)) = interior {
            parts.push(format!(
                "SELECT provider,display_model,{METRIC_COLUMNS} FROM usage_bucket
                 WHERE bucket_kind='hour' AND bucket_start_ms>=?4 AND bucket_start_ms<?5
                 AND (?3 IS NULL OR provider=?3) AND (?7 IS NULL OR account_id=?7)"
            ));
            if from < a {
                parts.push(detail("?1", "?4"));
            }
            if b < to {
                parts.push(detail("?5", "?2"));
            }
        } else {
            parts.push(detail("?1", "?2"));
        }
    }
    // Remote data has no edge detail. Aligned non-empty ranges are entirely interior.
    if interior.is_some() && !matches!(scope, DeviceScope::LocalOnly) {
        let device_filter = if remote_id.is_some() {
            "AND device_id=?6"
        } else {
            ""
        };
        parts.push(format!(
            "SELECT provider,display_model,{METRIC_COLUMNS} FROM remote_usage_bucket
             WHERE bucket_start_ms>=?4 AND bucket_start_ms<?5 AND (?3 IS NULL OR provider=?3) AND (?7 IS NULL OR account_id=?7)
             AND device_id IN (SELECT device_id FROM active_sync_peer) {device_filter}"
        ));
    }

    let mut metrics = UsageMetrics::default();
    let mut models = Vec::new();
    if !parts.is_empty() {
        let sql = format!(
            "SELECT provider,display_model,{METRIC_SUMS} FROM ({})
             GROUP BY provider,display_model ORDER BY sum(total_tokens) DESC,provider,display_model",
            parts.join(" UNION ALL ")
        );
        let mut stmt = db.prepare_cached(&sql)?;
        let filter = p.map(provider);
        let (a, b) = interior.unwrap_or_default();
        let mut rows = stmt.query(params![from, to, filter, a, b, remote_id, account_id])?;
        while let Some(row) = rows.next()? {
            let part = read_metrics(row, 2)?;
            metrics = metrics
                .checked_add(&part)
                .ok_or(StoreError::Invalid("aggregate overflow"))?;
            models.push(ModelUsageDto {
                provider: parse_provider(&row.get::<_, String>(0)?)?,
                display_model: row.get(1)?,
                metrics: part,
            });
        }
    }
    let partial = remote_id.is_none() && from < retained(db)?;
    let coverage = exact_coverage(db, partial, p, scope, account_id)?;
    Ok(ExactRange {
        aggregate: AggregateDto {
            from_ms: from,
            to_ms: to,
            metrics,
            coverage,
        },
        models,
        available_granularity: if partial {
            QueryGranularity::Day
        } else {
            QueryGranularity::Hour
        },
    })
}

pub(crate) fn exact_coverage(
    db: &Connection,
    partial: bool,
    p: Option<ProviderId>,
    scope: &DeviceScope,
    account_id: Option<&str>,
) -> Result<Coverage> {
    if let DeviceScope::Remote(id) = scope {
        let status: Option<String> =
            db.query_row("SELECT status FROM active_sync_peer WHERE device_id=?1", [id], |r| r.get(0))
                .optional()?;
        return Ok(match status.as_deref() {
            Some("synced") => Coverage::Complete,
            Some(_) => Coverage::Partial,
            None => Coverage::Unknown,
        });
    }
    if partial {
        return Ok(Coverage::Partial);
    }
    let gaps: Option<bool> = db.query_row(
        "SELECT max(scan_incomplete) FROM usage_source WHERE (?1 IS NULL OR provider=?1) AND (?2 IS NULL OR account_id=?2)",
        params![p.map(provider), account_id],
        |row| row.get(0),
    )?;
    Ok(match gaps {
        None => Coverage::Unknown,
        Some(true) => Coverage::Partial,
        Some(false) if matches!(scope, DeviceScope::All) => {
            let errors: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM active_sync_peer WHERE status NOT IN ('synced','orphan'))",
                [],
                |row| row.get(0),
            )?;
            if errors {
                Coverage::Partial
            } else {
                Coverage::Complete
            }
        }
        Some(false) => Coverage::Complete,
    })
}

fn normalized_plan(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
}

fn codex_plan_cutoff_ms(db: &Connection, cutoff: i64, scope: &DeviceScope, account: &str) -> Result<Option<i64>> {
    const LOCAL: &str = "SELECT plan_type,effective_ms,ingested_at_ms,0 AS is_remote,scope_id \
        FROM credit_observation WHERE ?3 IS NULL AND provider=?1 AND (event_time_ms IS NULL OR event_time_ms<=?2) AND account_id=?4";
    const REMOTE: &str = "SELECT plan_type,effective_ms,ingested_at_ms,1 AS is_remote,device_id \
        FROM remote_credit_observation \
        WHERE (?3 IS NULL OR device_id=?3) AND device_id IN (SELECT device_id FROM active_sync_peer) AND provider=?1 AND (event_time_ms IS NULL OR event_time_ms<=?2) AND account_id=?4";
    const ORDER: &str = "ORDER BY effective_ms DESC,ingested_at_ms DESC,is_remote,scope_id";
    let sql = if *scope != DeviceScope::LocalOnly {
        format!("{LOCAL} UNION ALL {REMOTE} {ORDER}")
    } else {
        format!("{LOCAL} {ORDER}")
    };
    let mut stmt = db.prepare_cached(&sql)?;
    let remote_id = match scope {
        DeviceScope::Remote(id) => Some(id.as_str()),
        _ => None,
    };
    let mut rows = stmt.query(params![provider(ProviderId::Codex), cutoff, remote_id, account])?;
    let mut current_plan: Option<String> = None;
    while let Some(row) = rows.next()? {
        let plan: Option<String> = row.get(0)?;
        let Some(norm) = normalized_plan(plan.as_deref()) else {
            continue;
        };
        let effective_ms: i64 = row.get(1)?;
        match &current_plan {
            None => current_plan = Some(norm),
            Some(active) if active != &norm => return Ok(Some(effective_ms)),
            _ => {}
        }
    }
    Ok(None)
}

fn trusted_quota_time(q: &QuotaObservation) -> Option<i64> {
    q.event_time_ms.filter(|_| q.event_time_trusted)
}

fn quota_order(candidate: &QuotaObservation, current: &QuotaObservation) -> Ordering {
    let candidate_time = trusted_quota_time(candidate);
    let current_time = trusted_quota_time(current);
    let trust_order = candidate_time.is_some().cmp(&current_time.is_some());
    if trust_order != Ordering::Equal {
        return trust_order;
    }
    if let (Some(ct), Some(cur_t)) = (candidate_time, current_time) {
        if ct.abs_diff(cur_t) > FUTURE_TOLERANCE_MS as u64 {
            return ct.cmp(&cur_t);
        }
    }
    if let (Some(a), Some(b)) = (candidate.resets_at_ms, current.resets_at_ms) {
        if a.abs_diff(b) > RESET_TOLERANCE_MS {
            return a.cmp(&b);
        }
    }
    candidate
        .event_time_ms
        .cmp(&current.event_time_ms)
        .then_with(|| match (candidate.used_pct, current.used_pct) {
            (Some(a), Some(b)) => a.partial_cmp(&b).unwrap_or(Ordering::Equal),
            (a, b) => a.is_some().cmp(&b.is_some()),
        })
        .then_with(|| candidate.ingested_at_ms.cmp(&current.ingested_at_ms))
}

fn period_key(period: QuotaPeriodKind) -> (u8, Option<u64>) {
    match period {
        QuotaPeriodKind::FiveHour => (0, None),
        QuotaPeriodKind::Weekly => (1, None),
        QuotaPeriodKind::Unknown(minutes) => (2, minutes),
    }
}

fn quota_slot_target_id(observation: &QuotaObservation) -> Option<String> {
    match (observation.provider, observation.period_kind) {
        // Codex moves the weekly window between `secondary` (dual-window plans) and
        // `primary` (Pro single-window plans). Merge known periods regardless of slot name.
        (ProviderId::Codex, QuotaPeriodKind::FiveHour | QuotaPeriodKind::Weekly) => None,
        _ => Some(observation.target_id.clone()),
    }
}

fn resolve_quotas(
    db: &Connection,
    p: Option<ProviderId>,
    local_device_name: Option<&str>,
    now_ms: i64,
    scope: &DeviceScope,
    account: Option<&str>,
) -> Result<Vec<ResolvedQuota>> {
    let cutoff = now_ms.saturating_add(FUTURE_TOLERANCE_MS);
    let codex_plan_cutoff = if p.is_none() || p == Some(ProviderId::Codex) {
        codex_plan_cutoff_ms(db, cutoff, scope, account.unwrap_or(""))?
    } else {
        None
    };
    let mut winners = BTreeMap::new();
    let mut consider = |observation: QuotaObservation, source_device_name: Option<String>, account_id: Option<String>| {
        if observation.provider == ProviderId::Codex {
            let obs_ms = trusted_quota_time(&observation).unwrap_or(observation.ingested_at_ms);
            if account_id.as_deref().unwrap_or("") == account.unwrap_or("")
                && codex_plan_cutoff.is_some_and(|cut| obs_ms <= cut) {
                return;
            }
        }
        let (period_rank, minutes) = period_key(observation.period_kind);
        let key = (
            provider(observation.provider),
            account_id.clone(),
            period_rank,
            quota_slot_target_id(&observation),
            minutes,
        );
        let candidate = ResolvedQuota {
            observation,
            source_device_name,
            account_id,
        };
        match winners.entry(key) {
            Entry::Vacant(entry) => {
                entry.insert(candidate);
            }
            Entry::Occupied(mut entry) => {
                if quota_order(&candidate.observation, &entry.get().observation).is_gt() {
                    entry.insert(candidate);
                }
            }
        }
    };
    // Reset tolerance is pairwise. Traverse records in a reproducible order.
    let remote_id = match scope { DeviceScope::Remote(id) => Some(id), _ => None };
    let mut local = db.prepare_cached(
        "SELECT observation_json,account_id FROM quota_observation
         WHERE ?3 IS NULL AND scope_id != 'antigravity:desktop-usage'
           AND (?1 IS NULL OR provider=?1) AND (event_time_ms IS NULL OR event_time_ms<=?2)
           AND (?4 IS NULL OR account_id=?4)
         ORDER BY provider,scope_id,target_id,period_kind,effective_ms",
    )?;
    let mut rows = local.query(params![p.map(provider), cutoff, remote_id, account])?;
    while let Some(row) = rows.next()? {
        let observation = serde_json::from_str(&row.get::<_, String>(0)?).map_err(json_column)?;
        consider(observation, local_device_name.map(str::to_owned), crate::writer::nonempty(row.get(1)?));
    }
    if *scope != DeviceScope::LocalOnly {
        let mut remote = db.prepare_cached(
            "SELECT q.observation_json,q.device_id,p.device_name FROM remote_quota_observation q
             JOIN active_sync_peer p ON p.device_id=q.device_id
             WHERE (?1 IS NULL OR q.provider=?1) AND (q.event_time_ms IS NULL OR q.event_time_ms<=?2)
             AND (?3 IS NULL OR q.device_id=?3) AND (?4 IS NULL OR q.account_id=?4)
             ORDER BY q.device_id,q.provider,q.target_id,q.period_kind",
        )?;
        let mut rows = remote.query(params![p.map(provider), cutoff, remote_id, account])?;
        while let Some(row) = rows.next()? {
            let q: SyncQuotaObservation =
                serde_json::from_str(&row.get::<_, String>(0)?).map_err(json_column)?;
            consider(
                QuotaObservation {
                    provider: q.provider,
                    scope_id: q.account_id.as_deref().and_then(account_scope).unwrap_or(row.get(1)?),
                    account_confirmed: q.account_confirmed,
                    target_id: q.target_id,
                    target_label: q.target_label,
                    period_kind: q.period_kind,
                    used_pct: q.used_pct,
                    resets_at_ms: q.resets_at_ms,
                    event_time_ms: q.event_time_ms,
                    event_time_trusted: q.event_time_trusted,
                    ingested_at_ms: q.ingested_at_ms,
                    source_kind: q.source_kind,
                },
                Some(row.get(2)?), q.account_id,
            );
        }
    }
    let mut latest_by_account = BTreeMap::new();
    for quota in winners.values().filter(|rq| rq.observation.provider == ProviderId::Codex) {
        if let Some(time) = trusted_quota_time(&quota.observation) {
            let latest = latest_by_account.entry(quota.account_id.clone()).or_insert(time);
            *latest = (*latest).max(time);
        }
    }
    winners.retain(|_, rq| {
        rq.observation.provider != ProviderId::Codex
            || latest_by_account.get(&rq.account_id).is_none_or(|latest| {
                trusted_quota_time(&rq.observation)
                    .is_some_and(|t| latest.saturating_sub(t) <= FUTURE_TOLERANCE_MS)
            })
    });
    Ok(winners.into_values().collect())
}

fn resolve_credit(
    db: &Connection,
    p: ProviderId,
    now_ms: i64,
    scope: &DeviceScope,
    account: Option<&str>,
) -> Result<Option<CreditObservation>> {
    const LOCAL: &str =
        "SELECT scope_id,event_time_ms,ingested_at_ms,plan_type,service_tier,state_json,
            account_confirmed,effective_ms,0 AS is_remote,account_id
         FROM credit_observation WHERE ?3 IS NULL AND provider=?1 AND (event_time_ms IS NULL OR event_time_ms<=?2) AND (?4 IS NULL OR account_id=?4)";
    const REMOTE: &str =
        "SELECT device_id,event_time_ms,ingested_at_ms,plan_type,service_tier,state_json,
            account_confirmed,effective_ms,1 AS is_remote,account_id
         FROM remote_credit_observation
         WHERE (?3 IS NULL OR device_id=?3) AND device_id IN (SELECT device_id FROM active_sync_peer) AND provider=?1 AND (event_time_ms IS NULL OR event_time_ms<=?2) AND (?4 IS NULL OR account_id=?4)";
    const ORDER: &str = "ORDER BY effective_ms DESC,ingested_at_ms DESC,is_remote,scope_id";
    let sql = if *scope != DeviceScope::LocalOnly {
        format!("{LOCAL} UNION ALL {REMOTE} {ORDER}")
    } else {
        format!("{LOCAL} {ORDER}")
    };
    let mut stmt = db.prepare_cached(&sql)?;
    let cutoff = now_ms.saturating_add(FUTURE_TOLERANCE_MS);
    let remote_id = match scope { DeviceScope::Remote(id) => Some(id), _ => None };
    let mut rows = stmt.query(params![provider(p), cutoff, remote_id, account])?;
    let mut latest = None;
    let mut state = None;
    let mut plan = None;
    let mut plan_norm: Option<String> = None;
    let mut tier = None;
    let mut winner_account: Option<String> = None;
    while let Some(row) = rows.next()? {
        let row_account: String = row.get(9)?;
        if winner_account.get_or_insert_with(|| row_account.clone()) != &row_account {
            continue;
        }
        let row_plan: Option<String> = row.get(3)?;
        if let Some(norm) = normalized_plan(row_plan.as_deref()) {
            match &plan_norm {
                None => plan_norm = Some(norm),
                Some(active) if active != &norm => break,
                _ => {}
            }
        }
        if plan.is_none() {
            plan = row_plan.filter(|s| !s.trim().is_empty());
        }
        if tier.is_none() {
            tier = row.get(4)?;
        }
        if state.is_none() {
            let observation = CreditObservation {
                provider: p,
                scope_id: account_scope(&row_account).unwrap_or(row.get(0)?),
                event_time_ms: row.get(1)?,
                ingested_at_ms: row.get(2)?,
                plan_type: None,
                service_tier: None,
                state: serde_json::from_str(&row.get::<_, String>(5)?).map_err(json_column)?,
                account_confirmed: row.get(6)?,
            };
            if observation.state != CreditState::Unknown {
                state = Some(observation);
            } else if latest.is_none() {
                latest = Some(observation);
            }
        }
        if state.is_some() && plan.is_some() && tier.is_some() {
            break;
        }
    }
    // The observation metadata follows the selected state.
    Ok(state.or(latest).map(|mut c| {
        c.plan_type = plan;
        c.service_tier = tier;
        c
    }))
}

fn read_cache_candidate(row: &Row<'_>) -> rusqlite::Result<SyncCacheCandidate> {
    Ok(SyncCacheCandidate {
        account_id: crate::writer::nonempty(row.get(4)?),
        provider: parse_provider(&row.get::<_, String>(0)?)?,
        timestamp_ms: row.get(1)?,
        non_cached_input_tokens: row.get(2)?,
        cache_read_tokens: row.get(3)?,
    })
}

fn local_cache_candidate(
    db: &Connection,
    p: Option<ProviderId>,
    cutoff: i64,
    account: Option<&str>,
) -> Result<Option<SyncCacheCandidate>> {
    let mut stmt = db.prepare_cached(
        "SELECT provider,timestamp_ms,non_cached_input_tokens,cache_read_tokens,account_id FROM usage_entry
         WHERE (?1 IS NULL OR provider=?1) AND timestamp_ms<=?2
         AND (?3 IS NULL OR account_id=?3) AND (non_cached_input_tokens+cache_read_tokens)>0
         ORDER BY timestamp_ms DESC,rowid DESC LIMIT 1",
    )?;
    Ok(stmt
        .query_row(params![p.map(provider), cutoff, account], read_cache_candidate)
        .optional()?)
}

fn remote_cache_candidate(
    db: &Connection,
    p: Option<ProviderId>,
    cutoff: i64,
    device_id: Option<&str>,
    account: Option<&str>,
) -> Result<Option<SyncCacheCandidate>> {
    let mut stmt = db.prepare_cached(
        "SELECT provider,timestamp_ms,non_cached_input_tokens,cache_read_tokens,account_id
         FROM remote_cache_candidate WHERE device_id IN (SELECT device_id FROM active_sync_peer) AND (?1 IS NULL OR provider=?1) AND timestamp_ms<=?2
         AND (?3 IS NULL OR device_id=?3) AND (?4 IS NULL OR account_id=?4) AND (non_cached_input_tokens+cache_read_tokens)>0
         ORDER BY timestamp_ms DESC,device_id,provider LIMIT 1",
    )?;
    Ok(stmt
        .query_row(params![p.map(provider), cutoff, device_id, account], read_cache_candidate)
        .optional()?)
}

pub(crate) fn daily_heatmap(
    db: &Connection,
    now_ms: i64,
    days: u32,
    tz: TimeZoneSpec,
    provider_filter: Option<ProviderId>,
    device_scope: &DeviceScope,
    account_id: Option<&str>,
) -> Result<Vec<DailyHeatmapCellDto>> {
    let bounds = daily_bounds_utc(now_ms, days, tz)?;
    // Whole hours survive local detail compaction. For fractional-hour
    // time zones, use local entries on the two edges of each civil day.
    // Peer snapshots carry whole hours only, as in merged_exact.
    let intervals: Vec<_> = bounds
        .iter()
        .map(|&(start, end)| {
            let left = start
                .saturating_add((HOUR_MS - start.rem_euclid(HOUR_MS)) % HOUR_MS)
                .min(end);
            let right = (end - end.rem_euclid(HOUR_MS)).max(left);
            [start, left, right, end]
        })
        .collect();
    let mut cells: Vec<_> = bounds
        .iter()
        .map(|&(start, _)| DailyHeatmapCellDto {
            date_utc_start_ms: start,
            total_tokens: 0,
            request_count: 0,
            level: 0,
            codex: Default::default(),
            antigravity: Default::default(),
        })
        .collect();
    let include_local = !matches!(device_scope, DeviceScope::Remote(_));
    let include_remote = *device_scope != DeviceScope::LocalOnly;
    let remote_id = match device_scope {
        DeviceScope::Remote(id) => Some(id),
        _ => None,
    };
    let columns = "provider,cache_read_tokens,non_cached_input_tokens,cache_creation_tokens,\
                   output_tokens,reasoning_output_tokens,total_tokens,request_count";
    let mut stmt = db.prepare_cached(&format!(
        "WITH days AS MATERIALIZED (
            SELECT key AS day, value->>0 AS start, value->>1 AS lo,
                   value->>2 AS hi, value->>3 AS end FROM json_each(?1)
         ), parts AS (
            SELECT day,{columns} FROM days CROSS JOIN usage_bucket
              ON bucket_kind='hour' AND bucket_start_ms>=lo AND bucket_start_ms<hi
              WHERE ?2 AND (?3 IS NULL OR provider=?3) AND (?6 IS NULL OR account_id=?6)
            UNION ALL
            SELECT day,{columns} FROM days CROSS JOIN remote_usage_bucket
              ON bucket_start_ms>=lo AND bucket_start_ms<hi
              WHERE ?4 AND device_id IN (SELECT device_id FROM active_sync_peer) AND (?5 IS NULL OR device_id=?5) AND (?3 IS NULL OR provider=?3) AND (?6 IS NULL OR account_id=?6)
            UNION ALL
            SELECT day,{columns} FROM days CROSS JOIN entry_metrics
              ON timestamp_ms>=start AND timestamp_ms<lo
              WHERE ?2 AND start<lo AND (?3 IS NULL OR provider=?3) AND (?6 IS NULL OR account_id=?6)
            UNION ALL
            SELECT day,{columns} FROM days CROSS JOIN entry_metrics
              ON timestamp_ms>=hi AND timestamp_ms<end
              WHERE ?2 AND hi<end AND (?3 IS NULL OR provider=?3) AND (?6 IS NULL OR account_id=?6)
         ) SELECT day,provider,sum(cache_read_tokens),sum(non_cached_input_tokens),
                  sum(cache_creation_tokens),sum(output_tokens),sum(reasoning_output_tokens),
                  sum(total_tokens),sum(request_count) FROM parts GROUP BY day,provider"
    ))?;
    let mut rows = stmt.query(params![
        serde_json::to_string(&intervals)?,
        include_local,
        provider_filter.map(provider),
        include_remote,
        remote_id,
        account_id
    ])?;
    let mut max_tokens = 0;
    while let Some(row) = rows.next()? {
        let cell = &mut cells[row.get::<_, usize>(0)?];
        let breakdown = DailyTokenBreakdownDto {
            cache_read_tokens: row.get(2)?,
            non_cached_input_tokens: row.get(3)?,
            cache_creation_tokens: row.get(4)?,
            output_tokens: row.get(5)?,
            reasoning_output_tokens: row.get(6)?,
            total_tokens: row.get(7)?,
            request_count: row.get(8)?,
        };
        cell.total_tokens += breakdown.total_tokens;
        cell.request_count += breakdown.request_count;
        match parse_provider(&row.get::<_, String>(1)?)? {
            ProviderId::Codex => cell.codex = breakdown,
            ProviderId::Antigravity => cell.antigravity = breakdown,
        }
        max_tokens = max_tokens.max(cell.total_tokens);
    }
    for cell in &mut cells {
        cell.level = heatmap_level(cell.total_tokens, max_tokens);
    }
    Ok(cells)
}

fn heatmap_level(tokens: u64, max_tokens: u64) -> u8 {
    if tokens == 0 || max_tokens == 0 {
        return 0;
    }
    let ratio = tokens as f64 / max_tokens as f64;
    if ratio <= 0.25 {
        1
    } else if ratio <= 0.50 {
        2
    } else if ratio <= 0.75 {
        3
    } else {
        4
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CommitBatch, CommitMode, CommitOutcome, SourceState};
    use std::sync::{atomic::AtomicBool, Arc};
    use tokenpulse_core_domain::{
        models::{PricingPrecision, TokenVector, UsageEntry},
        quota::QuotaSourceKind,
    };

    const NOW: i64 = DAY_MS + 4 * HOUR_MS;
    const CODEX: ProviderId = ProviderId::Codex;

    fn export_params(include_credits: bool) -> ExportSyncParams {
        ExportSyncParams {
            group_id: "group".into(),
            device_id: "local".into(),
            device_name: "Local workstation".into(),
            generation: 1,
            seq: 7,
            now_ms: NOW,
            window_days: 2,
            include_credits,
        }
    }

    fn remote(id: &str, token_count: u64) -> DeviceSyncSnapshot {
        let mut hourly_buckets = Vec::new();
        if token_count != 0 {
            hourly_buckets.push(SyncHourlyBucket {
                account_id: None,
                provider: CODEX,
                display_model: "GPT".into(),
                bucket_start_ms: HOUR_MS,
                metrics: UsageMetrics {
                    request_count: 1,
                    input_tokens: token_count,
                    non_cached_input_tokens: token_count,
                    total_tokens: token_count,
                    priced_request_count: 1,
                    priced_tokens: token_count,
                    cost_micro_usd: 12,
                    ..UsageMetrics::default()
                },
            });
        }
        DeviceSyncSnapshot {
            payload: SyncSnapshotPayload {
                accounts: Vec::new(),
                schema_version: SYNC_SNAPSHOT_VERSION,
                group_id: "group".into(),
                device_id: id.into(),
                device_name: format!("Device {id}"),
                generation: 1,
                seq: 2,
                exported_at_ms: NOW,
                window_from_ms: 0,
                window_to_ms: NOW + HOUR_MS,
                hourly_buckets,
                quotas: Vec::new(),
                credits: Vec::new(),
                latest_cache_candidates: Vec::new(),
            },
            payload_sha256: "a".repeat(64),
        }
    }

    fn quota(period: QuotaPeriodKind, event: i64, reset: i64, used_pct: f64) -> SyncQuotaObservation {
        SyncQuotaObservation {
            account_id: None,
            provider: CODEX,
            target_id: "main".into(),
            target_label: "Main".into(),
            period_kind: period,
            used_pct: Some(used_pct),
            resets_at_ms: Some(reset),
            event_time_ms: Some(event),
            event_time_trusted: true,
            ingested_at_ms: NOW,
            source_kind: QuotaSourceKind::LocalLogSession,
            account_confirmed: true,
        }
    }

    fn local_quota(q: SyncQuotaObservation, scope: &str) -> QuotaObservation {
        QuotaObservation {
            provider: q.provider,
            scope_id: scope.into(),
            target_id: q.target_id,
            target_label: q.target_label,
            period_kind: q.period_kind,
            used_pct: q.used_pct,
            resets_at_ms: q.resets_at_ms,
            event_time_ms: q.event_time_ms,
            event_time_trusted: q.event_time_trusted,
            ingested_at_ms: q.ingested_at_ms,
            source_kind: q.source_kind,
            account_confirmed: q.account_confirmed,
        }
    }

    fn turn(id: &str, timestamp_ms: i64) -> UsageEntry {
        UsageEntry {
            raw_model: "Private raw label".into(),
            display_model: "GPT".into(),
            request_id: Some(id.into()),
            identity_key: id.into(),
            identity_origin: "session".into(),
            identity_aliases: Vec::new(),
            timestamp_ms,
            provider: CODEX,
            tokens: TokenVector {
                input_tokens: 8,
                non_cached_input_tokens: 6,
                cache_read_tokens: 2,
                ..TokenVector::default()
            },
            cost_micro_usd: Some(3),
            cache_savings_micro_usd: Some(1),
            price_rule_id: Some("rule".into()),
            pricing_precision: PricingPrecision::Exact { rule_id: "rule".into() },
            single_request_evidence: true,
        }
    }

    fn commit_local(
        store: &StoreHandle,
        source_id: &str,
        entries: Vec<UsageEntry>,
        quotas: Vec<QuotaObservation>,
        credits: Vec<CreditObservation>,
    ) {
        let outcome = store.commit(CommitBatch {
            expected: Default::default(),
            source: SourceState {
                account_id: None,
                account_bound_from_ms: None,
                source_id: source_id.into(),
                provider: entries.first().map_or(CODEX, |e| e.provider),
                current_path_hash: "hash".into(),
                volume_serial: "volume".into(),
                file_index: source_id.into(),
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
            entries,
            identity_links: Vec::new(),
            identity_seeds: Vec::new(),
            quotas,
            credits,
        }).unwrap();
        assert!(matches!(outcome, CommitOutcome::Committed(_)));
    }

    fn credit(event: i64, state: CreditState, plan: Option<&str>, tier: Option<&str>) -> CreditObservation {
        CreditObservation {
            provider: CODEX,
            scope_id: "private-scope".into(),
            event_time_ms: Some(event),
            ingested_at_ms: NOW,
            plan_type: plan.map(str::to_owned),
            service_tier: tier.map(str::to_owned),
            state,
            account_confirmed: true,
        }
    }

    #[test]
    fn version_two_preserves_same_device_accounts_and_merges_alias_edits() {
        use tokenpulse_core_domain::accounts::AccountProfile;
        let store = StoreHandle::open_in_memory().unwrap();
        let receiver = StoreHandle::open_in_memory().unwrap();
        let v1 = store.export_local_sync_payload(export_params(true)).unwrap();
        let old_json = serde_json::to_string(&v1).unwrap();
        assert_eq!(v1.schema_version, SYNC_SNAPSHOT_VERSION);
        assert!(!old_json.contains("accounts"));
        receiver.upsert_remote_sync_snapshot(DeviceSyncSnapshot {
            payload: serde_json::from_str(&old_json).unwrap(), payload_sha256: "1".repeat(64),
        }, NOW).unwrap();

        let first = "codex:aaaaaaaaaaaaaaaa";
        let second = "codex:bbbbbbbbbbbbbbbb";
        for (idx, (id, used, balance)) in [(first, 25., "12"), (second, 75., "34")].into_iter().enumerate() {
            let at = NOW - 100 + idx as i64;
            let scope = account_scope(id).unwrap();
            let plan = if idx == 0 { "plus" } else { "pro" };
            let profile = AccountProfile::observed(id.into(), Some("a***@example.com".into()), Some(plan.into()), at).unwrap();
            let mut c = credit(at, CreditState::Limited { balance_text: Some(balance.into()) }, Some(plan), None);
            c.scope_id.clone_from(&scope);
            let mut batch = crate::tests::batch(&store, &scope, vec![]);
            batch.source.account_id = Some(id.into());
            batch.mode = CommitMode::ReplaceQuotaSnapshot;
            batch.quotas.push(local_quota(quota(QuotaPeriodKind::FiveHour, at, NOW + DAY_MS, used), &scope));
            batch.credits.push(c);
            assert!(matches!(store.commit_account_snapshot(batch, profile).unwrap(), CommitOutcome::Committed(_)));
            let mut batch = crate::tests::batch(&store, &format!("usage-{idx}"), vec![turn(&format!("turn-{idx}"), NOW)]);
            batch.source.account_id = Some(id.into());
            store.commit(batch).unwrap();
        }
        store.set_account_alias(first.into(), Some("Main".into()), NOW).unwrap();
        let mut params = export_params(true);
        params.seq += 1;
        let payload = store.export_local_sync_payload(params).unwrap();
        assert_eq!(payload.schema_version, SYNC_SNAPSHOT_VERSION_V2);
        assert_eq!((payload.accounts.len(), payload.hourly_buckets.len(), payload.quotas.len(), payload.credits.len()), (2, 2, 2, 2));
        let json = serde_json::to_string(&payload).unwrap();
        assert!(!json.contains("alice@example.com"));
        let snapshot = DeviceSyncSnapshot {
            payload: serde_json::from_str(&json).unwrap(), payload_sha256: "2".repeat(64),
        };
        assert_eq!(receiver.upsert_remote_sync_snapshot(snapshot, NOW).unwrap(), RemoteImportOutcome::Imported);
        let compare = || receiver.query_merged_accounts(0, NOW + HOUR_MS, NOW, Some("Receiver"), DeviceScope::All).unwrap();
        let accounts = compare();
        for (id, used, balance) in [(first, 25., "12"), (second, 75., "34")] {
            let a = accounts.iter().find(|a| a.account_id == id).unwrap();
            assert_eq!(a.range_requests, 1);
            assert!(matches!(a.quotas[0].state, tokenpulse_core_domain::quota::QuotaWindowState::Active { used_pct, .. } if used_pct == used));
            assert_eq!(a.credits.as_ref().unwrap().state, CreditState::Limited { balance_text: Some(balance.into()) });
        }
        receiver.set_account_alias(first.into(), Some("Newer alias".into()), NOW + 1).unwrap();
        let a = compare().into_iter().find(|a| a.account_id == first).unwrap();
        assert_eq!(a.display_label, "Newer alias");
        receiver.set_account_archived(first.into(), true, NOW + 2).unwrap();
        assert!(compare().iter().find(|a| a.account_id == first).unwrap().archived);
        receiver.set_account_archived(first.into(), false, NOW + 3).unwrap();
        assert!(!compare().iter().find(|a| a.account_id == first).unwrap().archived);
        receiver.delete_account(first.into(), NOW + 4).unwrap();
        assert!(compare().iter().all(|a| a.account_id != first));
        assert_eq!(receiver.query_merged_exact_range_for_account(0, NOW + HOUR_MS, None, DeviceScope::All, Some(first))
            .unwrap().aggregate.metrics.request_count, 1);
    }

    #[test]
    fn antigravity_export_limits_preserve_usage_codex_and_known_windows() {
        use ProviderId::Antigravity;
        use QuotaPeriodKind::{FiveHour, Weekly, Unknown};
        let store = StoreHandle::open_in_memory().unwrap();
        let codex = quota(Weekly, NOW, NOW + DAY_MS, 21.);
        let ag = |id: &str, name: &str, period| local_quota(SyncQuotaObservation {
            provider: Antigravity, target_id: id.into(), target_label: name.into(),
            ..quota(period, NOW, NOW + DAY_MS, 5.)
        }, "local");
        let mut rows = vec![local_quota(codex.clone(), "local"),
            ag("group", "Group", FiveHour), ag("group", "Group", Weekly),
            ag("invalid id", "Group", Weekly), ag("long_label", &"A".repeat(49), FiveHour),
            ag(&"a".repeat(49), "Group", Weekly)];
        rows.extend((0..MAX_SYNC_QUOTAS).map(|i| ag(&format!("model{i}"), "Model", Unknown(None))));
        commit_local(&store, "local", vec![turn("turn", NOW)], rows, vec![]);
        let payload = store.export_local_sync_payload(export_params(false)).unwrap();
        assert!(payload.validate().is_ok());
        assert_eq!(payload.hourly_buckets[0].metrics.total_tokens, 8);
        assert_eq!(payload.quotas.len(), 32);
        assert!(payload.quotas.contains(&codex));
        let known: Vec<_> = payload.quotas.iter()
            .filter(|q| q.provider == Antigravity && !matches!(q.period_kind, Unknown(_)))
            .map(|q| (q.target_id.as_str(), q.period_kind)).collect();
        assert_eq!(known, [("group", FiveHour), ("group", Weekly)]);
        assert_eq!(store.query_merged_quotas(Some(Antigravity), "local", NOW).unwrap().len(),
            MAX_SYNC_QUOTAS + 5);
    }

    #[test]
    fn remote_quota_snapshot_keeps_only_selected_device_quota_and_credit() {
        let store = StoreHandle::open_in_memory().unwrap();
        let ag = ProviderId::Antigravity;
        let base = SyncQuotaObservation { provider: ag, ..quota(QuotaPeriodKind::Weekly, NOW, NOW + DAY_MS, 99.) };
        commit_local(&store, "local", vec![], vec![local_quota(base.clone(), "local")],
            vec![CreditObservation { provider: ag, ..credit(NOW, CreditState::Unknown, Some("Local"), None) }]);
        for (id, used) in [("one", 10.), ("two", 20.)] {
            let mut peer = remote(id, 0);
            peer.payload.quotas.push(SyncQuotaObservation { used_pct: Some(used), ..base.clone() });
            peer.payload.credits.push(SyncCreditObservation { account_id: None, provider: ag, event_time_ms: Some(NOW),
                ingested_at_ms: NOW, plan_type: Some(id.into()), service_tier: None,
                state: CreditState::Unknown, account_confirmed: false });
            store.upsert_remote_sync_snapshot(peer, NOW).unwrap();
        }
        for (id, used) in [("one", 10.), ("two", 20.)] {
            let (rows, credit) = store.remote_quota_snapshot(ag, id, NOW).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!((rows[0].scope_id.as_str(), rows[0].used_pct), (id, Some(used)));
            assert_eq!(credit.unwrap().plan_type.as_deref(), Some(id));
        }
        assert_eq!(store.remote_quota_snapshot(ag, "missing", NOW).unwrap(), (vec![], None));
    }

    #[test]
    fn export_is_local_only_and_aggregates_across_sources() {
        let store = StoreHandle::open_in_memory().unwrap();
        let local = quota(QuotaPeriodKind::FiveHour, NOW - 2, NOW + HOUR_MS, 21.0);
        let balance = CreditState::Limited { balance_text: Some(" 1.000 ".into()) };
        commit_local(
            &store,
            "one",
            vec![turn("first", HOUR_MS + 1), turn("next-hour", NOW + HOUR_MS)],
            vec![local_quota(local.clone(), "first-session")],
            vec![credit(NOW - 2, balance.clone(), Some("Pro"), None)],
        );
        commit_local(
            &store,
            "two",
            vec![turn("second", HOUR_MS + 2)],
            vec![local_quota(
                quota(QuotaPeriodKind::FiveHour, NOW - 3, NOW + HOUR_MS, 50.0),
                "second-session",
            )],
            vec![credit(NOW - 1, CreditState::Unknown, None, Some("Tier"))],
        );
        let mut peer = remote("remote", 200);
        peer.payload.quotas.push(quota(QuotaPeriodKind::Weekly, NOW, NOW + 7 * DAY_MS, 40.0));
        peer.payload.credits.push(SyncCreditObservation {
            account_id: None,
            provider: CODEX,
            event_time_ms: Some(NOW),
            ingested_at_ms: NOW,
            plan_type: Some("Remote Pro".into()),
            service_tier: None,
            state: CreditState::Unlimited,
            account_confirmed: false,
        });
        peer.payload.latest_cache_candidates.push(SyncCacheCandidate {
            account_id: None,
            provider: CODEX,
            timestamp_ms: NOW + 2 * HOUR_MS,
            non_cached_input_tokens: 1,
            cache_read_tokens: 9,
        });
        store.upsert_remote_sync_snapshot(peer, NOW).unwrap();

        let payload = store.export_local_sync_payload(export_params(true)).unwrap();
        assert_eq!(payload.window_to_ms, NOW + HOUR_MS);
        assert_eq!(payload.window_from_ms, NOW + HOUR_MS - 2 * DAY_MS);
        assert_eq!(payload.hourly_buckets.len(), 1);
        assert_eq!(payload.hourly_buckets[0].metrics.request_count, 2);
        assert_eq!(payload.hourly_buckets[0].metrics.total_tokens, 16);
        assert_eq!(payload.quotas, vec![local]);
        assert_eq!(payload.credits.len(), 1);
        assert_eq!(payload.credits[0].state, balance);
        assert_eq!(payload.credits[0].plan_type.as_deref(), Some("Pro"));
        assert_eq!(payload.credits[0].service_tier.as_deref(), Some("Tier"));
        assert_eq!(payload.latest_cache_candidates.len(), 1);
        assert_eq!(payload.latest_cache_candidates[0].timestamp_ms, NOW + HOUR_MS);
        assert!(store.export_local_sync_payload(export_params(false)).unwrap().credits.is_empty());

        let merged = store.query_merged_credit(CODEX, NOW).unwrap().unwrap();
        assert_eq!(merged.state, CreditState::Unlimited);
        assert_eq!(merged.plan_type.as_deref(), Some("Remote Pro"));
        assert_eq!(merged.service_tier.as_deref(), Some("Tier"));
        let json = serde_json::to_string(&payload).unwrap();
        for private in ["private-scope", "first-session", "Private raw label", "Remote Pro"] {
            assert!(!json.contains(private));
        }
    }

    #[test]
    fn remote_import_is_atomic_and_recovers_from_sequence_conflicts() {
        use RemoteImportOutcome::*;
        let store = StoreHandle::open_in_memory().unwrap();
        let original = remote("peer", 20);
        let scope = DeviceScope::Remote("peer".into());
        let current = || store.query_merged_exact_range(0, DAY_MS, None, scope.clone()).unwrap();
        assert_eq!(store.upsert_remote_sync_snapshot(original.clone(), NOW).unwrap(), Imported);
        let mut duplicate = original.clone();
        duplicate.payload.device_name = "Renamed".into();
        assert_eq!(store.upsert_remote_sync_snapshot(duplicate, NOW + 1).unwrap(), Unchanged);

        let mut stale = remote("peer", 200);
        stale.payload.generation = 0;
        stale.payload.seq = u64::MAX;
        assert_eq!(store.upsert_remote_sync_snapshot(stale, NOW + 2).unwrap(), IgnoredStale);
        let mut older_sequence = remote("peer", 200);
        older_sequence.payload.seq -= 1;
        assert_eq!(store.upsert_remote_sync_snapshot(older_sequence, NOW + 3).unwrap(), IgnoredStale);

        let mut conflict = remote("peer", 100);
        conflict.payload_sha256 = "b".repeat(64);
        for time in [NOW + 4, NOW + 5] {
            assert_eq!(store.upsert_remote_sync_snapshot(conflict.clone(), time).unwrap(), ConflictQuarantined);
            assert_eq!(current().aggregate.coverage, Coverage::Partial);
            assert_eq!(current().aggregate.metrics.total_tokens, 20);
        }
        assert_eq!(store.upsert_remote_sync_snapshot(original, NOW + 6).unwrap(), Unchanged);
        assert_eq!(current().aggregate.coverage, Coverage::Complete);

        conflict.payload.seq += 1;
        let mut invalid = conflict.clone();
        invalid.payload.hourly_buckets.push(invalid.payload.hourly_buckets[0].clone());
        assert!(store.upsert_remote_sync_snapshot(invalid, NOW + 7).is_err());
        assert_eq!(current().aggregate.metrics.total_tokens, 20);
        assert_eq!(store.upsert_remote_sync_snapshot(conflict, NOW + 8).unwrap(), Imported);
        assert_eq!(current().aggregate.metrics.total_tokens, 100);
    }

    #[test]
    fn quotas_merge_across_devices_and_follow_window_resets() {
        let store = StoreHandle::open_in_memory().unwrap();
        let short_reset = NOW + HOUR_MS;
        let weekly_reset = NOW + 6 * DAY_MS;
        let five_hour = QuotaPeriodKind::FiveHour;
        let weekly = QuotaPeriodKind::Weekly;
        commit_local(
            &store, "source", Vec::new(),
            vec![
                local_quota(quota(five_hour, NOW - 1, short_reset, 90.0), "a"),
                local_quota(quota(weekly, NOW - 2, weekly_reset, 40.0), "b"),
            ],
            Vec::new(),
        );
        let mut peer = remote("peer", 0);
        let mut untrusted = quota(five_hour, NOW, short_reset + 8 * HOUR_MS, 100.0);
        untrusted.event_time_trusted = false;
        let mut future = remote("future", 0);
        future.payload.quotas = vec![
            untrusted,
            quota(weekly, NOW + FUTURE_TOLERANCE_MS + 1, weekly_reset + DAY_MS, 100.0),
        ];
        store.upsert_remote_sync_snapshot(future, NOW).unwrap();
        peer.payload.quotas = vec![
            quota(five_hour, NOW - 2, short_reset + 120_000, 100.0),
            quota(weekly, NOW - 1, weekly_reset, 50.0),
        ];
        store.upsert_remote_sync_snapshot(peer.clone(), NOW).unwrap();

        let merged = || store.query_merged_quotas(Some(CODEX), "This PC", NOW).unwrap();
        let rows = merged();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].observation.period_kind, five_hour);
        assert_eq!(rows[0].source_device_name.as_deref(), Some("This PC"));
        assert_eq!(rows[1].observation.period_kind, weekly);
        assert_eq!(rows[1].source_device_name.as_deref(), Some("Device peer"));

        peer.payload.seq += 1;
        peer.payload.quotas[0].resets_at_ms = Some(short_reset + 120_001);
        peer.payload.quotas[0].used_pct = Some(2.0);
        store.upsert_remote_sync_snapshot(peer, NOW).unwrap();
        let rows = merged();
        assert_eq!(rows[0].observation.used_pct, Some(2.0));
        assert_eq!(rows[0].source_device_name.as_deref(), Some("Device peer"));
        assert_eq!(rows[1].observation.used_pct, Some(50.0));
    }

    #[test]
    fn codex_known_period_merges_primary_and_secondary_slots() {
        let store = StoreHandle::open_in_memory().unwrap();
        let mut local_weekly = quota(QuotaPeriodKind::Weekly, NOW - 10, NOW + 3 * DAY_MS, 16.0);
        local_weekly.target_id = "primary".into();
        local_weekly.target_label = "Primary".into();
        let mut stale_local_secondary =
            quota(QuotaPeriodKind::Weekly, NOW - 20 * DAY_MS, NOW - 17 * DAY_MS, 26.0);
        stale_local_secondary.target_id = "secondary".into();
        stale_local_secondary.target_label = "Secondary".into();
        let mut unknown_a = quota(QuotaPeriodKind::Unknown(Some(60)), NOW - 10, NOW + HOUR_MS, 10.0);
        unknown_a.target_id = "primary".into();
        let mut unknown_b = quota(QuotaPeriodKind::Unknown(Some(60)), NOW - 10, NOW + HOUR_MS, 20.0);
        unknown_b.target_id = "secondary".into();
        commit_local(
            &store,
            "source",
            Vec::new(),
            vec![
                local_quota(local_weekly.clone(), "new-session"),
                local_quota(stale_local_secondary.clone(), "old-session"),
                local_quota(unknown_a, "u-a"),
                local_quota(unknown_b, "u-b"),
            ],
            Vec::new(),
        );

        let mut peer = remote("peer", 0);
        peer.payload.quotas = vec![stale_local_secondary];
        store.upsert_remote_sync_snapshot(peer, NOW).unwrap();

        let merged = store.query_merged_quotas(Some(CODEX), "This PC", NOW).unwrap();
        let weekly: Vec<_> = merged
            .iter()
            .filter(|q| q.observation.period_kind == QuotaPeriodKind::Weekly)
            .collect();
        assert_eq!(weekly.len(), 1);
        assert_eq!(weekly[0].observation.target_id, "primary");
        assert_eq!(weekly[0].observation.used_pct, Some(16.0));
        assert_eq!(weekly[0].source_device_name.as_deref(), Some("This PC"));

        // Unknown periods keep distinct target_id slots intact.
        let unknown_count = merged
            .iter()
            .filter(|q| q.observation.period_kind == QuotaPeriodKind::Unknown(Some(60)))
            .count();
        assert_eq!(unknown_count, 2);

        // Local sync export also collapses stale secondary weekly slots.
        let exported = store.export_local_sync_payload(export_params(false)).unwrap();
        let exported_weekly: Vec<_> = exported
            .quotas
            .iter()
            .filter(|q| q.period_kind == QuotaPeriodKind::Weekly)
            .collect();
        assert_eq!(exported_weekly, vec![&local_weekly]);
    }

    #[test]
    fn batched_heatmap_matches_exact_local_days_and_peer_scope() {
        let store = StoreHandle::open_in_memory().unwrap();
        let mut hour = turn("hour", HOUR_MS);
        hour.tokens.cache_creation_tokens = 3;
        hour.tokens.input_tokens += 3;
        hour.tokens.output_tokens = 5;
        hour.tokens.reasoning_output_tokens = 1;
        commit_local(
            &store,
            "source",
            vec![
                turn("previous", -HOUR_MS),
                turn("edge", -1),
                hour,
                turn("next", DAY_MS - HOUR_MS / 2),
            ],
            vec![],
            vec![],
        );
        let mut peer = remote("peer", 50);
        let mut local_ag = turn("ag", HOUR_MS + 1);
        local_ag.provider = ProviderId::Antigravity;
        commit_local(&store, "ag-source", vec![local_ag], vec![], vec![]);
        let mut ag = peer.payload.hourly_buckets[0].clone();
        ag.provider = ProviderId::Antigravity;
        ag.metrics.cache_read_tokens = 11;
        ag.metrics.cache_creation_tokens = 7;
        ag.metrics.non_cached_input_tokens = 19;
        ag.metrics.input_tokens = 37;
        ag.metrics.output_tokens = 13;
        ag.metrics.reasoning_output_tokens = 5;
        peer.payload.hourly_buckets.push(ag);
        store.upsert_remote_sync_snapshot(peer, NOW).unwrap();
        for tz in [
            TimeZoneSpec::FixedOffset { offset_minutes: 0 },
            TimeZoneSpec::FixedOffset {
                offset_minutes: 330,
            },
            TimeZoneSpec::DstRule {
                std_offset_minutes: 0,
                dst_offset_minutes: 60,
                spring_transition_utc_ms: HOUR_MS,
                fall_transition_utc_ms: 2 * DAY_MS,
            },
        ] {
            let bounds = daily_bounds_utc(NOW, 3, tz).unwrap();
            for scope in [
                DeviceScope::All,
                DeviceScope::LocalOnly,
                DeviceScope::Remote("peer".into()),
            ] {
                for p in [None, Some(CODEX), Some(ProviderId::Antigravity)] {
                    let cells = store
                        .query_merged_daily_heatmap(NOW, 3, tz, p, scope.clone())
                        .unwrap();
                    if scope == DeviceScope::LocalOnly {
                        assert_eq!(cells, store.query_daily_heatmap(NOW, 3, tz, p).unwrap());
                    }
                    assert_eq!(cells.len(), bounds.len());
                    for (cell, &(start, end)) in cells.iter().zip(&bounds) {
                        let metrics = store
                            .query_merged_exact_range(start, end, p, scope.clone())
                            .unwrap()
                            .aggregate
                            .metrics;
                        assert_eq!(cell.codex.total_tokens + cell.antigravity.total_tokens, cell.total_tokens);
                        for (provider, part) in [(CODEX, &cell.codex), (ProviderId::Antigravity, &cell.antigravity)] {
                            if p.is_some_and(|selected| selected != provider) {
                                assert_eq!(*part, DailyTokenBreakdownDto::default());
                                continue;
                            }
                            let expected = store.query_merged_exact_range(start, end, Some(provider), scope.clone())
                                .unwrap().aggregate.metrics;
                            assert_eq!(*part, DailyTokenBreakdownDto {
                                cache_read_tokens: expected.cache_read_tokens,
                                non_cached_input_tokens: expected.non_cached_input_tokens,
                                cache_creation_tokens: expected.cache_creation_tokens,
                                output_tokens: expected.output_tokens,
                                reasoning_output_tokens: expected.reasoning_output_tokens,
                                total_tokens: expected.total_tokens,
                                request_count: expected.request_count,
                            });
                        }
                        assert_eq!(
                            (
                                cell.date_utc_start_ms,
                                cell.total_tokens,
                                cell.request_count
                            ),
                            (start, metrics.total_tokens, metrics.request_count)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn usage_merges_full_remote_hours_with_local_edges_and_filters() {
        let store = StoreHandle::open_in_memory().unwrap();
        commit_local(
            &store, "source",
            vec![turn("left", 100), turn("interior", HOUR_MS + 50), turn("right", 2 * HOUR_MS + 5)],
            Vec::new(), Vec::new(),
        );
        let mut one = remote("one", 50);
        let mut edge = one.payload.hourly_buckets[0].clone();
        edge.bucket_start_ms = 0;
        one.payload.hourly_buckets.push(edge);
        one.payload.latest_cache_candidates.push(SyncCacheCandidate {
            account_id: None,
            provider: CODEX,
            timestamp_ms: 3 * HOUR_MS,
            non_cached_input_tokens: 1,
            cache_read_tokens: 3,
        });
        store.upsert_remote_sync_snapshot(one, NOW).unwrap();
        let mut two = remote("two", 10);
        two.payload.hourly_buckets[0].provider = ProviderId::Antigravity;
        two.payload.hourly_buckets[0].display_model = "Other".into();
        store.upsert_remote_sync_snapshot(two, NOW).unwrap();

        let range = |scope, p| store.query_merged_exact_range(1, 2 * HOUR_MS + 20, p, scope).unwrap();
        let all = range(DeviceScope::All, None);
        assert_eq!(all.aggregate.metrics.total_tokens, 84);
        assert_eq!(all.aggregate.metrics.request_count, 5);
        assert_eq!(all.models.iter().map(|m| m.metrics.total_tokens).collect::<Vec<_>>(), [74, 10]);
        assert_eq!(all.aggregate.coverage, Coverage::Complete);
        assert_eq!(range(DeviceScope::All, Some(CODEX)).aggregate.metrics.total_tokens, 74);
        assert_eq!(range(DeviceScope::Remote("one".into()), None).aggregate.metrics.total_tokens, 50);
        assert_eq!(range(DeviceScope::LocalOnly, None), store.query_exact_range(1, 2 * HOUR_MS + 20, None).unwrap());
        assert!(store.query_merged_exact_range(1, HOUR_MS, None, DeviceScope::Remote("one".into())).unwrap().models.is_empty());
        assert_eq!(store.query_merged_exact_range(0, HOUR_MS, None, DeviceScope::Remote("missing".into())).unwrap().aggregate.coverage, Coverage::Unknown);

        store.record_remote_peer_error("one", "group", "One", NOW, "read failed").unwrap();
        assert_eq!(range(DeviceScope::All, None).aggregate.coverage, Coverage::Partial);
        assert_eq!(range(DeviceScope::Remote("one".into()), None).aggregate.metrics.total_tokens, 50);
        assert_eq!(store.query_merged_latest_turn_cache_ratio(Some(CODEX), DeviceScope::All, NOW).unwrap(), Some(0.75));
        assert_eq!(store.query_merged_latest_turn_cache_ratio(None, DeviceScope::LocalOnly, NOW).unwrap(), Some(0.25));
        let days = store.query_merged_daily_heatmap(
            NOW, 2, TimeZoneSpec::FixedOffset { offset_minutes: 0 }, None, DeviceScope::Remote("one".into()),
        ).unwrap();
        assert_eq!((days[0].total_tokens, days[0].level, days[1].level), (100, 4, 0));
        let cancelled = store.with_cancellation(Arc::new(AtomicBool::new(true)));
        assert!(matches!(
            cancelled.query_merged_exact_range(0, DAY_MS, None, DeviceScope::All),
            Err(StoreError::Cancelled)
        ));
    }

    #[test]
    fn retirement_filters_all_aggregates_and_keeps_confirmation_totals() {
        let store = StoreHandle::open_in_memory().unwrap();
        let mut peer = remote("old", 35);
        peer.payload
            .quotas
            .push(quota(QuotaPeriodKind::Weekly, NOW, NOW + DAY_MS, 44.0));
        peer.payload.credits.push(SyncCreditObservation {
            account_id: None,
            provider: CODEX,
            event_time_ms: Some(NOW),
            ingested_at_ms: NOW,
            plan_type: None,
            service_tier: None,
            state: CreditState::Unlimited,
            account_confirmed: true,
        });
        peer.payload
            .latest_cache_candidates
            .push(SyncCacheCandidate {
                account_id: None,
                provider: CODEX,
                timestamp_ms: NOW,
                non_cached_input_tokens: 1,
                cache_read_tokens: 1,
            });
        store.upsert_remote_sync_snapshot(peer, NOW).unwrap();
        let change = |group: &str, retired: bool, updated_at_ms: i64| {
            store
                .merge_retirements(
                    group,
                    vec![DeviceRetirement {
                        device_id: "old".into(),
                        retired,
                        updated_at_ms,
                        updated_by_device_id: "local".into(),
                        reason: "test".into(),
                    }],
                )
                .unwrap()
        };
        let check = |included: bool| {
            for scope in [DeviceScope::All, DeviceScope::Remote("old".into())] {
                let range = store
                    .query_merged_exact_range(0, DAY_MS, None, scope.clone())
                    .unwrap();
                assert_eq!(
                    range.aggregate.metrics.total_tokens,
                    if included { 35 } else { 0 }
                );
                assert_eq!(range.models.len(), usize::from(included));
                let days = store
                    .query_merged_daily_heatmap(
                        NOW,
                        2,
                        TimeZoneSpec::FixedOffset { offset_minutes: 0 },
                        None,
                        scope.clone(),
                    )
                    .unwrap();
                assert_eq!(days[0].total_tokens, range.aggregate.metrics.total_tokens);
                assert_eq!(
                    store
                        .query_merged_latest_turn_cache_ratio(None, scope, NOW)
                        .unwrap()
                        .is_some(),
                    included
                );
            }
            assert_eq!(
                store.query_merged_credit(CODEX, NOW).unwrap().is_some(),
                included
            );
            assert_eq!(
                store.query_merged_quotas(None, "local", NOW).unwrap().len(),
                usize::from(included)
            );
            let rows = store
                .query_device_summaries(
                    NOW,
                    0,
                    DAY_MS,
                    0,
                    DAY_MS,
                    None,
                    LocalDeviceMeta {
                        device_id: "local".into(),
                        device_name: "local".into(),
                        last_synced_at_ms: 0,
                    },
                )
                .unwrap();
            assert_eq!(rows[1].retired, !included);
            assert_eq!(
                (
                    rows[1].bucket_count,
                    rows[1].total_tokens,
                    rows[1].total_requests,
                    rows[1].total_cost_micro_usd
                ),
                (1, 35, 1, 12)
            );
        };
        change("other-group", true, 200);
        check(true);
        change("group", true, 3);
        check(false);
        change("group", false, 2);
        check(false);
        change("group", false, 4);
        check(true);
    }

    #[test]
    fn device_summaries_are_ordered_and_peer_removal_cascades() {
        let store = StoreHandle::open_in_memory().unwrap();
        commit_local(&store, "source", vec![turn("today", NOW)], Vec::new(), Vec::new());
        let mut old = remote("old", 20);
        old.payload.exported_at_ms = NOW - DAY_MS - 1;
        let mut threshold = remote("threshold", 12);
        threshold.payload.exported_at_ms = NOW - DAY_MS;
        let mut other_group = remote("other", 40);
        other_group.payload.group_id = "different".into();
        store.upsert_remote_sync_snapshot(old, NOW - 1).unwrap();
        store.upsert_remote_sync_snapshot(threshold, NOW).unwrap();
        store.upsert_remote_sync_snapshot(other_group, NOW).unwrap();

        store.record_remote_peer_error("error", "group", "Broken", NOW, "missing file").unwrap();
        let summaries = || store.query_device_summaries(
            NOW, 0, 2 * DAY_MS, DAY_MS, 2 * DAY_MS, Some(CODEX),
            LocalDeviceMeta {
                device_id: "local".into(),
                device_name: "This PC".into(),
                last_synced_at_ms: NOW - 10,
            },
        ).unwrap();
        let rows = summaries();
        assert_eq!(rows.iter().map(|row| row.device_id.as_str()).collect::<Vec<_>>(),
                   ["local", "other", "threshold", "old", "error"]);
        assert!(rows[0].is_local);
        assert_eq!(rows[0].status, DeviceSyncStatus::Local);
        assert_eq!(rows[0].today_tokens, 8);
        assert_eq!(rows[0].last_synced_at_ms, NOW - 10);
        assert_eq!(rows[2].status, DeviceSyncStatus::Synced);
        assert_eq!(rows[3].status, DeviceSyncStatus::Stale);
        assert_eq!(rows[3].last_synced_at_ms, NOW - DAY_MS - 1);
        assert_eq!(rows[3].selected_range_tokens, 20);
        assert_eq!(rows[3].selected_range_requests, 1);
        assert_eq!(rows[3].selected_range_cost_micro_usd, 12);
        assert_eq!(rows[4].status, DeviceSyncStatus::Error);
        assert_eq!(rows[4].selected_range_tokens, 0);

        let mut recovery = remote("error", 15);
        recovery.payload.generation = 0;
        recovery.payload.seq = 0;
        assert_eq!(store.upsert_remote_sync_snapshot(recovery, NOW).unwrap(), RemoteImportOutcome::Imported);
        assert_eq!(store.prune_remote_peers("group", &["old".into(), "other".into()]).unwrap(), 3);
        assert_eq!(summaries().len(), 2);
        assert_eq!(store.clear_remote_peers().unwrap(), 1);
        assert_eq!(store.clear_remote_peers().unwrap(), 0);
        assert_eq!(summaries().len(), 1);
        assert!(store.query_merged_exact_range(0, DAY_MS, None, DeviceScope::All).unwrap().models.is_empty());
    }

    #[test]
    fn codex_plan_downgrade_drops_old_local_and_remote_windows() {
        let store = StoreHandle::open_in_memory().unwrap();
        let monthly = QuotaPeriodKind::Unknown(Some(43_200));
        commit_local(
            &store,
            "old-plus",
            Vec::new(),
            vec![local_quota(
                quota(QuotaPeriodKind::FiveHour, NOW - 20 * DAY_MS, NOW - 19 * DAY_MS, 10.0),
                "s-plus",
            )],
            vec![credit(NOW - 20 * DAY_MS, CreditState::Limited { balance_text: Some("5".into()) }, Some("plus"), Some("old-tier"))],
        );
        commit_local(
            &store,
            "old-prolite",
            Vec::new(),
            vec![local_quota(
                quota(QuotaPeriodKind::Weekly, NOW - 2 * HOUR_MS, NOW + 3 * DAY_MS, 89.0),
                "s-prolite",
            )],
            vec![credit(NOW - 2 * HOUR_MS, CreditState::None, Some("prolite"), Some("fast"))],
        );
        let mut peer = remote("peer", 0);
        peer.payload.quotas = vec![quota(QuotaPeriodKind::Weekly, NOW - HOUR_MS, NOW + 3 * DAY_MS, 87.0)];
        peer.payload.credits = vec![SyncCreditObservation {
            account_id: None,
            provider: CODEX,
            event_time_ms: Some(NOW - HOUR_MS),
            ingested_at_ms: NOW,
            plan_type: Some("prolite".into()),
            service_tier: Some("fast".into()),
            state: CreditState::None,
            account_confirmed: true,
        }];
        store.upsert_remote_sync_snapshot(peer, NOW).unwrap();

        commit_local(
            &store,
            "new-free",
            Vec::new(),
            vec![local_quota(
                quota(monthly, NOW - 1_000, NOW + 30 * DAY_MS, 0.0),
                "s-free",
            )],
            vec![credit(NOW - 1_000, CreditState::None, Some("free"), None)],
        );

        let quotas = store.query_merged_quotas(Some(CODEX), "This PC", NOW).unwrap();
        assert_eq!(quotas.len(), 1);
        assert_eq!(quotas[0].observation.period_kind, monthly);
        assert_eq!(quotas[0].observation.used_pct, Some(0.0));

        let merged_credit = store.query_merged_credit(CODEX, NOW).unwrap().unwrap();
        assert_eq!(merged_credit.plan_type.as_deref(), Some("free"));
        assert_eq!(merged_credit.service_tier, None);
    }

    #[test]
    fn codex_plan_upgrade_drops_longer_reset_free_window() {
        let store = StoreHandle::open_in_memory().unwrap();
        let monthly = QuotaPeriodKind::Unknown(Some(43_200));
        commit_local(
            &store,
            "old-free",
            Vec::new(),
            vec![local_quota(
                quota(monthly, NOW - 2 * HOUR_MS, NOW + 30 * DAY_MS, 50.0),
                "s-free",
            )],
            vec![credit(NOW - 2 * HOUR_MS, CreditState::None, Some("free"), None)],
        );
        commit_local(
            &store,
            "new-prolite",
            Vec::new(),
            vec![local_quota(
                quota(QuotaPeriodKind::Weekly, NOW - 1_000, NOW + 7 * DAY_MS, 5.0),
                "s-prolite",
            )],
            vec![credit(NOW - 1_000, CreditState::None, Some("prolite"), None)],
        );
        let quotas = store.query_merged_quotas(Some(CODEX), "This PC", NOW).unwrap();
        assert_eq!(quotas.len(), 1);
        assert_eq!(quotas[0].observation.period_kind, QuotaPeriodKind::Weekly);
        assert_eq!(quotas[0].observation.used_pct, Some(5.0));
    }

    #[test]
    fn codex_newer_observation_beyond_skew_beats_later_reset() {
        let store = StoreHandle::open_in_memory().unwrap();
        commit_local(
            &store,
            "older-later-reset",
            Vec::new(),
            vec![local_quota(
                quota(QuotaPeriodKind::Weekly, NOW - 2 * HOUR_MS, NOW + 6 * DAY_MS, 80.0),
                "s-1",
            )],
            Vec::new(),
        );
        commit_local(
            &store,
            "newer-earlier-reset",
            Vec::new(),
            vec![local_quota(
                quota(QuotaPeriodKind::Weekly, NOW - 1_000, NOW + 2 * DAY_MS, 15.0),
                "s-2",
            )],
            Vec::new(),
        );
        let quotas = store.query_merged_quotas(Some(CODEX), "This PC", NOW).unwrap();
        assert_eq!(quotas.len(), 1);
        assert_eq!(quotas[0].observation.used_pct, Some(15.0));
    }

    #[test]
    fn codex_plan_change_with_no_windows_clears_previous_quotas() {
        let store = StoreHandle::open_in_memory().unwrap();
        commit_local(
            &store,
            "old-prolite",
            Vec::new(),
            vec![local_quota(
                quota(QuotaPeriodKind::Weekly, NOW - 2 * HOUR_MS, NOW + 3 * DAY_MS, 89.0),
                "s-prolite",
            )],
            vec![credit(NOW - 2 * HOUR_MS, CreditState::None, Some("prolite"), None)],
        );
        commit_local(
            &store,
            "new-free-empty",
            Vec::new(),
            Vec::new(),
            vec![credit(NOW - 1_000, CreditState::None, Some("free"), None)],
        );
        let quotas = store.query_merged_quotas(Some(CODEX), "This PC", NOW).unwrap();
        assert!(quotas.is_empty());
    }
}



