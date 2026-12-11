use crate::{
    config_store::{default_device_name, load_state, save_state, AppPaths, PersistedState},
    export_dialog::{pick_sync_folder, save_export},
    folder_sync::{
        claim_device, restore_device, retire_device, sync_folder_once, validate_sync_root,
        verify_claim_candidate, SyncRuntimeState,
    },
    pipeline::{sync_antigravity_once, sync_codex_once, ScanScope, StatusLineCache, SyncSummary},
    single_instance::{activate_message_id, InstanceGuard},
};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokenpulse_core_domain::{
    accounts::{account_scope, AccountProfile},
    config::{AppConfig, Language, Theme},
    dto::{
        Coverage, CreditCardDto, DashboardSnapshotDto, OverlaySnapshotDto, PrivacyBadge,
        ProviderCardDto, QuotaBarDto, PROTOCOL_VERSION,
    },
    models::ProviderId,
    quota::{
        should_alert_low_quota, CreditObservation, ProviderAvailability, QuotaObservation, QuotaPeriodKind,
        QuotaWindowState,
    },
};
use tokenpulse_provider_antigravity::{AntigravityRoots, AntigravityScanner};
use tokenpulse_provider_codex::CodexRoots;
use tokenpulse_scheduler::{
    debounce::{DebounceQueue, DirtyKey},
    power::{CancelToken, CancellationController, PauseReason, ResumeAction},
    watcher::{DirectoryWatcher, WatchEvent, WatchTarget},
};
use tokenpulse_store_sqlite::{
    DeviceScope, ExactRange, ExportFormat, LocalDeviceMeta, StoreHandle, TimeZoneSpec,
};
use tokenpulse_ui_detail_web::{DetailHostError, DetailWindowHost, AccountAction, DeviceAction, HostCommand};
use tokenpulse_ui_win32::{
    self as native, format_reset_duration, is_pro_plan, OverlayWindow, PowerSessionEvent,
    TrayCommand, TrayHost, TrayIconState, TrayMenuState, OVERLAY_ACTION_CONTEXT_MENU,
    OVERLAY_ACTION_MOVED, OVERLAY_ACTION_OPEN_DETAIL, TRAY_MESSAGE,
};
use windows::{
    core::{w, Error, HSTRING},
    Win32::{
        Foundation::*,
        System::{
            Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
            LibraryLoader::GetModuleHandleW,
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
            Threading::{GetCurrentProcess, GetCurrentThreadId},
        },
        UI::{
            Shell::{Shell_NotifyIconGetRect, NIN_SELECT, NOTIFYICONIDENTIFIER},
            WindowsAndMessaging::*,
        },
    },
};

const WM_SYNC_DONE: u32 = WM_APP + 0x42;
const WM_OVERLAY_ACTION: u32 = WM_APP + 0x43;
const TRAY_ID: u16 = 1;
const WATCH_HEALTH_INTERVAL: Duration = Duration::from_secs(60);
const INVENTORY_INTERVAL: Duration = Duration::from_secs(300);
const BENCH_TIMER: usize = 1;
type AppResult<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

// Scheduler generations protect publications. Each generation also has its
// own SQLite progress flag so a quick resume cannot revive an old query.
#[derive(Default)]
struct Gate {
    ctl: CancellationController,
    sql_cancel: Mutex<Arc<AtomicBool>>,
}
impl Gate {
    fn begin(&self) -> Option<(CancelToken, Arc<AtomicBool>)> {
        let flag = self.sql_cancel.lock().unwrap();
        self.ctl.active_token().map(|token| (token, flag.clone()))
    }
    fn manual_refresh(&self) -> Option<Work> {
        self.ctl.active_token().map(Work::ManualRefresh)
    }
    fn interrupt(&self, change: impl FnOnce(&CancellationController)) {
        let mut flag = self.sql_cancel.lock().unwrap();
        change(&self.ctl);
        flag.store(true, Ordering::Release);
        *flag = Arc::default();
    }
}

#[derive(Clone, Default)]
struct SyncShared {
    identity_path: PathBuf,
    publish_paused: bool,
    recovery_notice: Option<String>,
    ag_cache_key: Option<String>,
    ag_quota_scope: Option<String>,
    ag_cache_readable: bool,
    desktop_readable: bool,
    codex_rpc_readable: bool,
    device_id: String,
    device_name: String,
    generation: u64,
    seq: u64,
    last_published_at_ms: Option<i64>,
    drive_pending: bool,
    last_error: Option<String>,
    sync_enabled: bool,
}

impl SyncShared {
    fn copy_identity_to(&self, state: &mut PersistedState) {
        state.device_id.clone_from(&self.device_id);
        state.sync_generation = self.generation;
        state.sync_seq = self.seq;
    }
}

#[derive(Default, Clone, PartialEq, Eq)]
struct Filter {
    provider: Option<ProviderId>,
    days: u32,
    device_id: Option<String>,
    account_id: Option<String>,
}
impl Filter {
    fn new(provider: &str, range: &str, device_id: Option<String>, account_id: Option<String>) -> AppResult<Self> {
        Ok(Self {
            provider: match provider {
                "all" => None,
                "codex" => Some(ProviderId::Codex),
                "antigravity" => Some(ProviderId::Antigravity),
                _ => return Err("Invalid provider".into()),
            },
            days: match range {
                "today" => 1,
                "7d" => 7,
                "30d" => 30,
                _ => return Err("Invalid range".into()),
            },
            device_id,
            account_id,
        })
    }
    fn device_scope(&self, local_device_id: &str) -> DeviceScope {
        match self.device_id.as_deref() {
            None => DeviceScope::All,
            Some("local") => DeviceScope::LocalOnly,
            Some(id) if id == local_device_id => DeviceScope::LocalOnly,
            Some(id) => DeviceScope::Remote(id.to_owned()),
        }
    }
}

// Use the same explicit UTC reporting calendar as pipeline::run_verification.
fn calendar() -> TimeZoneSpec {
    TimeZoneSpec::FixedOffset { offset_minutes: 0 }
}
fn utc_bounds(now: i64, days: u32) -> (i64, i64) {
    const DAY: i64 = 86_400_000;
    let end = now - now.rem_euclid(DAY) + DAY;
    (end - i64::from(days.max(1)) * DAY, end)
}

fn forbidden_sync_roots(app_data_dir: &Path) -> Vec<PathBuf> {
    let mut roots = vec![app_data_dir.to_path_buf()];
    if let Ok(codex) = CodexRoots::from_env() {
        roots.push(codex.home);
    }
    if let Ok(ag) = AntigravityRoots::from_env() {
        roots.push(ag.brain_dir);
    }
    roots
}

struct Frame {
    overlay: OverlaySnapshotDto,
    ag_today_tokens: Option<u64>,
    quotas: Vec<QuotaObservation>,
}

fn effective(q: &QuotaObservation) -> i64 {
    q.event_time_ms
        .filter(|_| q.event_time_trusted)
        .unwrap_or(q.ingested_at_ms)
}

fn antigravity_bars(
    store: &StoreHandle, sync: &SyncShared, now: i64, scope: DeviceScope, account: Option<&AccountProfile>,
) -> AppResult<(Vec<QuotaBarDto>, ProviderAvailability, Option<CreditObservation>)> {
    let mut bars = Vec::new();
    if let Some(account) = account {
        let scoped = if matches!(scope, DeviceScope::Remote(_)) { scope } else { DeviceScope::LocalOnly };
        let id = Some(account.account_id.as_str());
        let observations = store.query_quotas_for_account(Some(ProviderId::Antigravity), None, now,
            scoped.clone(), id).map_err(err)?;
        bars.extend(observations.into_iter().map(|row| quota_bar(row.observation, now, row.source_device_name)));
        let credit = store.query_credit_for_account(ProviderId::Antigravity, now, scoped.clone(), id).map_err(err)?;
        let availability = if scoped == DeviceScope::LocalOnly && sync.ag_cache_readable {
            ProviderAvailability::Available
        } else {
            ProviderAvailability::CachedOnly
        };
        return Ok((bars, availability, credit));
    }
    let (mut rows, mut credit) = match (&scope, &sync.ag_cache_key) {
        (DeviceScope::Remote(id), _) => store.remote_quota_snapshot(ProviderId::Antigravity, id, now).map_err(err)?,
        (_, Some(key)) if sync.ag_quota_scope.as_deref() == Some(tokenpulse_provider_antigravity::statusline::SCOPE)
            => store.local_quota_snapshot(ProviderId::Antigravity,
                tokenpulse_provider_antigravity::statusline::SCOPE, key.clone()).map_err(err)?,
        _ => Default::default(),
    };
    // The verified window key scopes writes. Display the last committed device-local
    // reading even when there is no active window to refresh it.
    let desktop_rows = if matches!(scope, DeviceScope::Remote(_)) {
        Vec::new()
    } else {
        store.latest_quotas(Some(ProviderId::Antigravity), Some(crate::desktop_quota::SCOPE.into())).map_err(err)?
    };
    let has_desktop = desktop_rows.iter().any(|q| q.used_pct.is_some());
    if has_desktop {
        rows.retain(|q| matches!(q.period_kind, QuotaPeriodKind::Unknown(_)));
        for model in &mut rows { model.target_label = format!("CLI · {}", model.target_label); }
        credit = None; // The desktop popup does not establish that the CLI uses the same account.
        rows.extend(desktop_rows);
    }
    let has_quotas = !rows.is_empty();
    for obs in rows {
        let state = obs.window_state(now);
        bars.push(QuotaBarDto {
            observed_at_ms: Some(effective(&obs)), target_label: obs.target_label, period_kind: obs.period_kind,
            account_confirmed: obs.account_confirmed, source_device_name: None, state,
        });
    }
    if has_quotas {
        let available = if has_desktop { sync.desktop_readable && bars.iter().any(|q| q.target_label == "Gemini Models" && q.observed_at_ms.is_some_and(|at| (0..=60_000).contains(&now.saturating_sub(at)))) } else { sync.ag_cache_readable && !matches!(scope, DeviceScope::Remote(_)) };
        return Ok((bars, if available { ProviderAvailability::Available } else { ProviderAvailability::CachedOnly }, credit));
    }
    for (hours, period_kind, window_label) in [(5, QuotaPeriodKind::FiveHour, "5h"), (168, QuotaPeriodKind::Weekly, "7d")] {
        let range = store.query_merged_exact_range(now.saturating_sub(hours * 3_600_000), now,
            Some(ProviderId::Antigravity), scope.clone()).map_err(err)?.aggregate;
        bars.push(QuotaBarDto {
            target_label: window_label.into(), period_kind, observed_at_ms: Some(now),
            account_confirmed: false, source_device_name: None,
            state: QuotaWindowState::TokenWindow { total_tokens: range.metrics.total_tokens,
                request_count: range.metrics.request_count, window_label: window_label.into() },
        });
    }
    Ok((bars, ProviderAvailability::CachedOnly, credit))
}

fn quota_bar(obs: QuotaObservation, now: i64, source_device_name: Option<String>) -> QuotaBarDto {
    QuotaBarDto {
        state: obs.window_state(now),
        observed_at_ms: Some(effective(&obs)),
        period_kind: obs.period_kind,
        target_label: obs.target_label,
        account_confirmed: obs.account_confirmed,
        source_device_name,
    }
}

fn cached_frame(store: &StoreHandle, sync: &SyncShared, now: i64) -> AppResult<Frame> {
    let (lo, hi) = utc_bounds(now, 1);
    let today_range = store
        .query_merged_exact_range(lo, hi, None, DeviceScope::All)
        .map_err(err)?;
    let today = today_range.aggregate;
    let today_models = today_range.models;
    let codex_today = store
        .query_merged_exact_range(lo, hi, Some(ProviderId::Codex), DeviceScope::All)
        .map_err(err)?
        .aggregate;
    let ag = store
        .query_merged_exact_range(lo, hi, Some(ProviderId::Antigravity), DeviceScope::All)
        .map_err(err)?
        .aggregate;
    let codex_account = store.current_account_profile(ProviderId::Codex, DeviceScope::All).map_err(err)?;
    let ag_account = store.current_account_profile(ProviderId::Antigravity, DeviceScope::All).map_err(err)?;
    let codex_id = Some(codex_account.as_ref().map_or("", |p| p.account_id.as_str()));
    let source_name = sync.sync_enabled.then_some(sync.device_name.as_str());
    let resolved_quotas = store
        .query_quotas_for_account(Some(ProviderId::Codex), source_name, now, DeviceScope::All, codex_id)
        .map_err(err)?;
    let codex_plan_type = store
        .query_credit_for_account(ProviderId::Codex, now, DeviceScope::All, codex_id)
        .map_err(err)?
        .and_then(|c| c.plan_type)
        .or_else(|| codex_account.as_ref().and_then(|p| p.plan_type.clone()));
    let metrics = today.metrics;
    let prompt =
        u128::from(metrics.non_cached_input_tokens) + u128::from(metrics.cache_read_tokens);
    let (antigravity, ag_availability, ag_credit) = antigravity_bars(store, sync, now, DeviceScope::All, ag_account.as_ref())?;
    let overlay = OverlaySnapshotDto {
        codex_account_label: codex_account.as_ref().map(|p| p.display_label().to_owned()),
        antigravity_account_label: ag_account.as_ref().map(|p| p.display_label().to_owned()),
        protocol_version: PROTOCOL_VERSION,
        codex_enabled: true,
        antigravity_enabled: true,
        codex: resolved_quotas
            .iter()
            .map(|rq| QuotaBarDto {
                target_label: rq.observation.target_label.clone(),
                period_kind: rq.observation.period_kind,
                state: rq.observation.window_state(now),
                observed_at_ms: Some(effective(&rq.observation)),
                account_confirmed: rq.observation.account_confirmed,
                source_device_name: if sync.sync_enabled {
                    rq.source_device_name.clone()
                } else {
                    None
                },
            })
            .collect(),
        codex_plan_type,
        antigravity,
        antigravity_cached: ag_availability == ProviderAvailability::CachedOnly,
        antigravity_plan_type: ag_credit.and_then(|c| c.plan_type)
            .or_else(|| ag_account.as_ref().and_then(|p| p.plan_type.clone())),
        today_tokens: (today.coverage != Coverage::Unknown).then_some(metrics.total_tokens),
        today_coverage: today.coverage,
        codex_today_tokens: (codex_today.coverage != Coverage::Unknown)
            .then_some(codex_today.metrics.total_tokens),
        codex_today_coverage: codex_today.coverage,
        antigravity_today_tokens: (ag.coverage != Coverage::Unknown)
            .then_some(ag.metrics.total_tokens),
        antigravity_today_coverage: ag.coverage,
        today_models,
        cache_hit_ratio: (prompt > 0).then(|| metrics.cache_read_tokens as f64 / prompt as f64),
        latest_turn_cache_hit_ratio: store
            .query_merged_latest_turn_cache_ratio(None, DeviceScope::All, now)
            .map_err(err)?,
        privacy_badge: if sync.sync_enabled {
            PrivacyBadge::FolderSyncEnabled
        } else {
            PrivacyBadge::LocalOnly
        },
        updated_at_ms: now,
    };
    let quotas = resolved_quotas
        .into_iter()
        .map(|rq| rq.observation)
        .collect();
    Ok(Frame {
        overlay,
        quotas,
        ag_today_tokens: (ag.coverage != Coverage::Unknown).then_some(ag.metrics.total_tokens),
    })
}

fn selected_range(
    store: &StoreHandle,
    sync: &SyncShared,
    now: i64,
    filter: &Filter,
) -> AppResult<ExactRange> {
    let (lo, hi) = utc_bounds(now, filter.days);
    store
        .query_merged_exact_range_for_account(lo, hi, filter.provider,
            filter.device_scope(&sync.device_id), filter.account_id.as_deref())
        .map_err(err)
}

fn dashboard(
    store: &StoreHandle,
    sync: &SyncShared,
    now: i64,
    filter: &Filter,
) -> AppResult<DashboardSnapshotDto> {
    let scope = filter.device_scope(&sync.device_id);
    let (today_lo, today_hi) = utc_bounds(now, 1);
    let (d7_lo, d7_hi) = utc_bounds(now, 7);
    let (d30_lo, d30_hi) = utc_bounds(now, 30);
    let (sel_lo, sel_hi) = utc_bounds(now, filter.days);
    let account_id = filter.account_id.as_deref();
    let local_name = sync.sync_enabled.then_some(sync.device_name.as_str());
    let accounts = store.query_merged_accounts(sel_lo, sel_hi, now, local_name, scope.clone()).map_err(err)?;
    let selected = account_id.and_then(|id| accounts.iter().find(|a| a.account_id == id));

    let today_range = store
        .query_merged_exact_range_for_account(today_lo, today_hi, filter.provider, scope.clone(), account_id)
        .map_err(err)?;
    let week = store
        .query_merged_exact_range_for_account(d7_lo, d7_hi, filter.provider, scope.clone(), account_id)
        .map_err(err)?;
    let month = store
        .query_merged_exact_range_for_account(d30_lo, d30_hi, filter.provider, scope.clone(), account_id)
        .map_err(err)?;
    let model_distribution = match filter.days {
        7 => week.models,
        30 => month.models,
        _ => today_range.models,
    };
    let last_7_days = week.aggregate;
    let last_30_days = month.aggregate;
    let mut providers = Vec::new();
    for p in [ProviderId::Codex, ProviderId::Antigravity] {
        if filter.provider.is_some_and(|wanted| wanted != p) {
            continue;
        }
        if account_id.is_some() {
            if let Some(account) = selected.filter(|a| a.provider == p) {
                providers.push(ProviderCardDto {
                    provider: p,
                    availability: ProviderAvailability::CachedOnly,
                    quotas: account.quotas.clone(),
                    credits: account.credits.clone(),
                });
            }
            continue;
        }
        let active = accounts.iter().find(|a| a.provider == p && a.is_active);
        let (bars, availability, credit) = if p == ProviderId::Antigravity {
            let active = store.current_account_profile(p, scope.clone()).map_err(err)?;
            antigravity_bars(store, sync, now, scope.clone(), active.as_ref())?
        } else {
            let id = Some(active.map_or("", |a| a.account_id.as_str()));
            let quotas = store.query_quotas_for_account(Some(p), local_name, now, scope.clone(), id).map_err(err)?;
            let bars = quotas
                .into_iter()
                .map(|rq| QuotaBarDto {
                    state: rq.observation.window_state(now),
                    observed_at_ms: Some(effective(&rq.observation)),
                    target_label: rq.observation.target_label,
                    period_kind: rq.observation.period_kind,
                    account_confirmed: rq.observation.account_confirmed,
                    source_device_name: if sync.sync_enabled {
                        rq.source_device_name
                    } else {
                        None
                    },
                })
                .collect();
            (
                bars,
                if sync.codex_rpc_readable {
                    ProviderAvailability::Available
                } else {
                    ProviderAvailability::CachedOnly
                },
                store.query_credit_for_account(p, now, scope.clone(), id).map_err(err)?,
            )
        };
        providers.push(ProviderCardDto {
            provider: p,
            availability,
            quotas: bars,
            credits: credit.map(|c| CreditCardDto {
                state: c.state,
                plan_type: c.plan_type,
                service_tier: c.service_tier,
                event_time_ms: c.event_time_ms,
                ingested_at_ms: c.ingested_at_ms,
                account_confirmed: c.account_confirmed,
            }),
        });
    }
    let latest_turn_cache_hit_ratio = store
        .query_merged_latest_turn_cache_ratio_for_account(filter.provider, scope.clone(), now, account_id)
        .map_err(err)?;
    let daily_heatmap = store
        .query_merged_daily_heatmap_for_account(now, 365, calendar(), filter.provider, scope, account_id)
        .map_err(err)?;
    let mut devices = store
        .query_device_summaries_for_account(
            now,
            sel_lo,
            sel_hi,
            today_lo,
            today_hi,
            filter.provider,
            LocalDeviceMeta {
                device_id: sync.device_id.clone(),
                device_name: sync.device_name.clone(),
                last_synced_at_ms: sync.last_published_at_ms.unwrap_or(now),
            },
            account_id,
        )
        .map_err(err)?;
    if let Some(local) = devices.first_mut() {
        local.last_published_at_ms = sync.last_published_at_ms;
    }
    Ok(DashboardSnapshotDto {
        accounts,
        selected_account_id: filter.account_id.clone(),
        protocol_version: PROTOCOL_VERSION,
        priced_token_coverage_ratio: today_range.aggregate.metrics.priced_token_coverage_ratio(),
        latest_turn_cache_hit_ratio,
        daily_heatmap,
        today: today_range.aggregate,
        last_7_days,
        last_30_days,
        model_distribution,
        providers,
        active_device_count: devices
            .iter()
            .filter(|d| d.is_local || (!d.retired && !d.empty_or_orphan_hint))
            .count(),
        devices,
        config_recovery_notice: sync.recovery_notice.clone(),
        selected_device_id: filter.device_id.clone(),
        sync_last_published_at_ms: sync.last_published_at_ms,
        drive_pending: sync.drive_pending,
        sync_error: sync.last_error.clone(),
        updated_at_ms: now,
    })
}

#[derive(Clone, Copy, Default)]
enum QuotaStatus {
    #[default]
    None,
    Waiting,
    Unavailable,
    SaveFailed,
}

impl QuotaStatus {
    fn message(self, zh: bool) -> Option<&'static str> {
        match (self, zh) {
            (Self::None, _) => None,
            (Self::Waiting, true) => Some("请切回 Antigravity 窗口并暂停输入几秒，以读取桌面额度。"),
            (Self::Waiting, false) => Some("Switch to Antigravity and pause input briefly to read desktop quota."),
            (Self::Unavailable, true) => Some("多次尝试后仍未能识别桌面额度，已有观测值会保留。"),
            (Self::Unavailable, false) => Some("Desktop quota could not be read after several attempts. Any previous reading is retained."),
            (Self::SaveFailed, true) => Some("桌面额度保存失败，已有观测值会保留。"),
            (Self::SaveFailed, false) => Some("Desktop quota could not be saved. Any previous reading is retained."),
        }
    }
}

#[derive(Default)]
struct RefreshResult {
    updated: bool,
    codex_error: bool,
    ag_error: bool,
    sync_error: bool,
    display_error: bool,
    quota: QuotaStatus,
}

impl RefreshResult {
    fn record_scan(&mut self, scan: &SyncSummary, provider: ProviderId) {
        self.updated |= scan.committed_entries > 0 || scan.observations_written;
        let partial = scan.file_errors > 0 || scan.files_with_gaps > 0 || scan.skipped_stale > 0;
        match provider {
            ProviderId::Codex => self.codex_error |= partial,
            ProviderId::Antigravity => self.ag_error |= partial,
        }
    }

    fn message(&self, zh: bool) -> String {
        let mut parts = Vec::new();
        if self.updated {
            parts.push(if zh { "已刷新，数据已更新。" } else { "Refreshed. Data updated." });
        } else if !self.codex_error && !self.ag_error {
            parts.push(if zh { "已检查，暂无新记录。" } else { "Checked. No new records." });
        }
        if self.codex_error {
            parts.push(if zh { "部分 Codex 日志未能读取。" } else { "Some Codex logs could not be read." });
        }
        if self.ag_error {
            parts.push(if zh { "部分 Antigravity 日志未能读取。" } else { "Some Antigravity logs could not be read." });
        }
        if self.sync_error {
            parts.push(if zh { "多设备同步未完成。" } else { "Device sync did not finish." });
        }
        if self.display_error {
            parts.push(if zh { "部分界面未能更新。" } else { "Some views could not be updated." });
        }
        parts.extend(self.quota.message(zh));
        parts.join(if zh { "" } else { " " })
    }
}

enum Feedback {
    Background,
    Manual(RefreshResult),
    QuotaFailure(QuotaStatus),
}

enum Read {
    Initial,
    Snapshot(CancelToken, Arc<AtomicBool>, Feedback),
    Detail(u64, Filter, Option<ExportFormat>, Arc<AtomicBool>),
    Stop,
}
enum Work {
    ManualRefresh(CancelToken),
    Watch(WatchEvent),
    Refresh { full: bool },
    SyncNow,
    Account { session: u64, action: AccountAction, target: String },
    Device {
        session: u64,
        action: DeviceAction,
        target: String,
        state: Box<PersistedState>,
    },
    Reprice,
    Stop,
}
impl From<WatchEvent> for Work {
    fn from(value: WatchEvent) -> Self {
        Self::Watch(value)
    }
}
enum Event {
    Cached(Box<Frame>),
    Synced(CancelToken, AppResult<Box<Frame>>, Feedback),
    SyncSeqAdvanced,
    DriveSetup(AppResult<Option<(String,String)>>),
    DriveStatus,
    AccountFinished {
        session: u64,
        deleted: Option<String>,
        result: AppResult<()>,
    },
    DeviceFinished {
        session: u64,
        action: DeviceAction,
        target: String,
        result: AppResult<()>,
    },
    AutoUpdateStaged(crate::updater::StagedUpdate),
    ManualUpdateChecked {
        from_tray: bool,
        result: Result<crate::updater::UpdateCheckOutcome, String>,
    },
    ManualUpdateStaged {
        from_tray: bool,
        result: Result<crate::updater::StagedUpdate, String>,
    },
    Detail(u64, Arc<AtomicBool>, Box<DashboardSnapshotDto>),
    Export(u64, Arc<AtomicBool>, ExportFormat, Box<ExactRange>),
    Web(u64, HostCommand),
    Tray(isize),
    OverlayAction(usize),
    Open,
    Power,
    Exit,
    Error(String),
    Fatal(String),
}

#[derive(Clone, serde::Serialize)]
struct UpdateUiStatus {
    state: &'static str,
    current_version: &'static str,
    latest_tag: Option<String>,
    error: Option<String>,
}

impl Default for UpdateUiStatus {
    fn default() -> Self {
        Self {
            state: "idle",
            current_version: crate::updater::APP_VERSION,
            latest_tag: None,
            error: None,
        }
    }
}

struct FlagGuard(Arc<AtomicBool>);
impl Drop for FlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Clone)]
struct Mailbox {
    // HWND is STA-owned. Other threads use its numeric value only for PostMessageW.
    hwnd: usize,
    sender: Sender<Event>,
}
impl Mailbox {
    fn post(&self, event: Event) {
        if self.sender.send(event).is_ok() {
            unsafe {
                let _ = PostMessageW(HWND(self.hwnd as _), WM_SYNC_DONE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn read_loop(
    store: StoreHandle,
    sync_shared: Arc<Mutex<SyncShared>>,
    settings: Arc<Mutex<AppConfig>>,
    gate: Arc<Gate>,
    rx: Receiver<Read>,
    ui: Mailbox,
    shutdown: Arc<AtomicBool>,
) {
    let reader = store.with_cancellation(shutdown.clone());
    let mut cache = StatusLineCache::default();
    while let Ok(job) = rx.recv() {
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let now = now_ms();
        let mut sync = sync_shared.lock().unwrap().clone();
        match &job {
            Read::Stop => break,
            Read::Snapshot(token, ..) if token.is_cancelled() => continue,
            Read::Detail(_, _, _, flag) if flag.load(Ordering::Acquire) => continue,
            _ => {}
        }
        let (ag_enabled, poll_secs) = {
            let cfg = settings.lock().unwrap();
            (cfg.antigravity.enabled, cfg.antigravity.poll_interval_secs)
        };
        let uses_local_quotas = match &job {
            Read::Detail(_, filter, format, _) => format.is_none() && filter.provider != Some(ProviderId::Codex)
                && !matches!(filter.device_scope(&sync.device_id), DeviceScope::Remote(_)),
            _ => true,
        };
        if !ag_enabled || gate.ctl.active_token().is_none() { sync.desktop_readable = false; }
        let mut quota_written = false;
        if ag_enabled && uses_local_quotas {
            // The file is already the producer's local cache. On open or on the
            // existing polling tick only decode it again if its revision changed.
            let running = gate.ctl.active_token().is_some();
            if running {
                if let Ok(path) = tokenpulse_provider_antigravity::statusline::snapshot_path() {
                    quota_written = cache.refresh(&reader, &path, now).unwrap_or(false);
                }
            }
            sync.ag_cache_key.clone_from(&cache.key);
            sync.ag_quota_scope.clone_from(&cache.quota_scope);
            sync.ag_cache_readable = running && cache.readable && cache.observed_at_ms.is_some_and(|at|
                (0..=i64::from(poll_secs) * 1_000).contains(&now.saturating_sub(at)));
        }
        match job {
            Read::Stop => break,
            Read::Initial => match cached_frame(&reader, &sync, now) {
                Ok(frame) => {
                    ui.post(Event::Cached(Box::new(frame)));
                }
                Err(e) => {
                    ui.post(Event::Fatal(e));
                    break;
                }
            },
            Read::Snapshot(token, flag, mut feedback) => {
                if let Feedback::Manual(summary) = &mut feedback {
                    summary.updated |= quota_written;
                }
                if token.is_cancelled() {
                    continue;
                }
                let live = store.with_cancellation(flag);
                let frame = cached_frame(&live, &sync, now).map(Box::new);
                token.publish_if_current(|| ui.post(Event::Synced(token.clone(), frame, feedback)));
            }
            Read::Detail(id, filter, format, flag) => {
                if flag.load(Ordering::Acquire) {
                    continue;
                }
                let reader = store.with_cancellation(flag.clone());
                let result = if let Some(format) = format {
                    selected_range(&reader, &sync, now, &filter)
                        .map(|r| Event::Export(id, flag.clone(), format, Box::new(r)))
                } else {
                    dashboard(&reader, &sync, now, &filter)
                        .map(|d| Event::Detail(id, flag.clone(), Box::new(d)))
                };
                if !flag.load(Ordering::Acquire) {
                    ui.post(result.unwrap_or_else(Event::Error));
                }
            }
        }
    }
}

#[derive(Default)]
struct ChangedFiles {
    all: bool,
    paths: BTreeSet<PathBuf>,
}
impl ChangedFiles {
    fn add(&mut self, base: &Path, paths: Vec<PathBuf>) {
        if !self.all {
            self.paths
                .extend(paths.into_iter().map(|path| base.join(path)));
            if self.paths.len() > 1024 {
                self.paths.clear();
                self.all = true;
            }
        }
    }
    fn scope<'a>(&'a self, cancelled: &'a dyn Fn() -> bool) -> ScanScope<'a> {
        ScanScope {
            paths: (!self.all).then_some(&self.paths),
            cancelled,
        }
    }
    fn pending(&self) -> bool {
        self.all || !self.paths.is_empty()
    }
}

#[derive(Default)]
struct PendingScan {
    repriced: bool,
    manual: Option<(CancelToken, RefreshResult)>,
    ag_poll: bool,
    codex: ChangedFiles,
    ag: ChangedFiles,
    maintenance: bool,
}
impl PendingScan {
    fn ag_scope<'a>(&'a self, cancelled: &'a dyn Fn() -> bool) -> ScanScope<'a> {
        if self.ag_poll && self.ag.paths.is_empty() {
            ScanScope { paths: None, cancelled }
        } else {
            self.ag.scope(cancelled)
        }
    }

    fn reconcile(&mut self) {
        self.codex.all = true;
        self.ag.all = true;
        self.maintenance = true;
    }
}

// Reconcile newly bound roots and keep polling if notifications are unavailable.
fn refresh_log_watch(
    watcher: &mut Option<DirectoryWatcher<Work>>,
    start: impl FnOnce() -> std::io::Result<DirectoryWatcher<Work>>,
) -> bool {
    let result = match watcher {
        Some(w) => w.refresh_changed(),
        None => start().map(|new| {
            *watcher = Some(new);
            true
        }),
    };
    result.unwrap_or_else(|e| {
        eprintln!("TokenPulse: log watcher: {e}");
        true
    })
}

fn scan_loop(
    desktop_capture: bool,
    store: &StoreHandle,
    data_dir: &Path,
    settings: &Mutex<AppConfig>,
    sync_shared: &Mutex<SyncShared>,
    gate: &Gate,
    tx: Sender<Work>,
    rx: Receiver<Work>,
    reads: &Sender<Read>,
    ui: &Mailbox,
) -> AppResult<()> {
    let mut codex = CodexRoots::from_env().map_err(err);
    let mut ag = AntigravityRoots::from_env().map_err(err);
    let mut forbidden_roots = forbidden_sync_roots(data_dir);
    let mut scanners: HashMap<String, AntigravityScanner> = HashMap::new();
    let mut watcher: Option<DirectoryWatcher<Work>> = None;
    let mut ag_watcher: Option<DirectoryWatcher<Work>> = None;
    let mut sync_watcher: Option<(PathBuf, DirectoryWatcher<Work>)> = None;
    let mut sync_runtime = {
        let s = sync_shared.lock().unwrap();
        SyncRuntimeState::from_disk(
            s.device_id.clone(),
            s.generation,
            s.seq,
            s.identity_path.clone(),
            s.publish_paused,
        )
    };
    let mut queue = DebounceQueue::new(Default::default());
    let mut periodic = Instant::now() + WATCH_HEALTH_INTERVAL;
    let mut pending = PendingScan::default();
    let mut desktop_monitor = crate::local_quota::Collector::default();
    let mut manual_quota: Option<CancelToken> = None;
    let mut next_desktop = Instant::now();
    let mut codex_rpc = crate::codex_quota::Collector::default();
    let mut next_codex_rpc = Instant::now() + Duration::from_secs(2);
    let started_at = now_ms();
    let mut next_ag_poll = Instant::now();
    let mut next_inventory = Instant::now() + INVENTORY_INTERVAL;
    let mut full = false;
    let mut force_sync = false;
    let mut drive=crate::drive::Drive::default();
    let mut drive_wake=None;
    let mut drive_completions=HashMap::<String,i64>::new();
    let mut started = false;
    // Use the same persistence and UI feedback for timer, manual and reply reads.
    let refresh_quota = |enabled: bool, summary: Option<&mut RefreshResult>,
                         desktop_monitor: &mut crate::local_quota::Collector,
                         next_desktop: &mut Instant, manual_quota: &mut Option<CancelToken>| -> AppResult<()> {
        let token = gate.begin().filter(|_| enabled);
        let change = if token.is_some() {
            let change = desktop_monitor.tick(now_ms());
            *next_desktop = desktop_monitor.wake(Instant::now());
            change
        } else {
            *next_desktop = Instant::now() + Duration::from_secs(5);
            desktop_monitor.clear()
        };
        use crate::desktop_quota::Change;
        if token.is_none() || manual_quota.as_ref().is_some_and(|r| r.is_cancelled()) {
            *manual_quota = None;
        }
        let mut quota_result = None;
        let mut shared = sync_shared.lock().unwrap();
        let changed = match change {
            Change::Clear | Change::CachedOnly | Change::Failed => std::mem::take(&mut shared.desktop_readable),
            Change::Unavailable => {
                quota_result = Some((QuotaStatus::Unavailable, false));
                std::mem::take(&mut shared.desktop_readable)
            }
            change @ (Change::Snapshot(..) | Change::AccountSnapshot { .. })
                if token.as_ref().is_some_and(|(t,_)| !t.is_cancelled()) =>
            {
                let (key, mut rows, account) = match change {
                    Change::Snapshot(key, rows) => (key, rows, None),
                    Change::AccountSnapshot { key, rows, account_id, masked_identity } => {
                        (key, rows, Some((account_id, masked_identity)))
                    }
                    _ => unreachable!(),
                };
                let mut scope = crate::desktop_quota::SCOPE.to_owned();
                let mut enriched = false;
                if let Some((id, masked)) = account {
                    if store.active_account(ProviderId::Antigravity).map_err(err)?
                        .is_some_and(|(active, _)| active == id)
                    {
                        if let Some(account_scope) = account_scope(&id) {
                            scope = format!("{account_scope}/desktop");
                            for q in &mut rows {
                                q.account_confirmed = true;
                            }
                            if let Some(masked) = masked {
                                enriched = store.enrich_active_account_identity(id, masked).map_err(err)?;
                            }
                        }
                    }
                }
                let snapshot = tokenpulse_provider_antigravity::statusline::StatusLineSnapshot {
                    quotas: rows, credit: None, context: None, scope_tag: None,
                };
                let saved = crate::pipeline::commit_quota_snapshot(store, snapshot, key, now_ms(), &scope)
                    .map(|written| written || enriched);
                shared.desktop_readable = saved.is_ok();
                match saved {
                    Ok(written) => {
                        quota_result = Some((QuotaStatus::None, written));
                    }
                    Err(error) => {
                        eprintln!("TokenPulse: could not save desktop quota: {error}");
                        quota_result = Some((QuotaStatus::SaveFailed, false));
                    }
                }
                true
            }
            _ => false,
        };
        drop(shared);
        let mut feedback = Feedback::Background;
        if let Some((status, written)) = quota_result {
            if manual_quota.take().is_some_and(|request| !request.is_cancelled()) {
                if let Some(summary) = summary {
                    summary.quota = status;
                    summary.updated |= written;
                } else if matches!(status, QuotaStatus::Unavailable | QuotaStatus::SaveFailed) {
                    feedback = Feedback::QuotaFailure(status);
                }
            }
        }
        if changed || matches!(feedback, Feedback::QuotaFailure(_)) {
            if let Some((t, f)) = token {
                reads.send(Read::Snapshot(t, f, feedback)).map_err(err)?;
            }
        }
        Ok(())
    };
    loop {
        let now = Instant::now();
        if drive_wake.is_some_and(|t|now>=t){
            drive_wake=None;
            queue.mark_dirty(DirtyKey::Source(()),now);
        }
        if desktop_capture && now >= next_desktop {
            let enabled = started && settings.lock().unwrap().antigravity.enabled;
            refresh_quota(enabled, pending.manual.as_mut().map(|(_, s)| s),
                &mut desktop_monitor, &mut next_desktop, &mut manual_quota)?;
        }
        if desktop_capture && started && now >= next_codex_rpc {
            let enabled = settings.lock().unwrap().codex.enabled;
            if let Some((t, f)) = gate.begin().filter(|_| enabled) {
                let prev_readable = sync_shared.lock().unwrap().codex_rpc_readable;
                let change = codex_rpc.tick(now_ms());
                next_codex_rpc = codex_rpc.wake(Instant::now());
                use crate::codex_quota::RpcChange;
                let mut changed = false;
                let mut written = false;
                match change {
                    RpcChange::Snapshot(snap) => {
                        match crate::pipeline::commit_codex_rpc_snapshot(
                            store,
                            snap.quotas,
                            snap.credit,
                            snap.cache_key,
                            now_ms(),
                            snap.account,
                        ) {
                            Ok(w) => {
                                written = w;
                                sync_shared.lock().unwrap().codex_rpc_readable = true;
                                changed = w || !prev_readable;
                            }
                            Err(error) => {
                                eprintln!("TokenPulse: could not save Codex RPC quota: {error}");
                                sync_shared.lock().unwrap().codex_rpc_readable = false;
                                changed = prev_readable;
                            }
                        }
                    }
                    RpcChange::Unavailable => {
                        sync_shared.lock().unwrap().codex_rpc_readable = false;
                        let had_account = store.active_account(ProviderId::Codex).map_err(err)?.is_some();
                        if had_account {
                            store.clear_active_account(ProviderId::Codex).map_err(err)?;
                        }
                        changed = prev_readable || had_account;
                    }
                    RpcChange::None => {}
                }
                if written {
                    if let Some((_, s)) = &mut pending.manual {
                        s.updated = true;
                    }
                    if settings.lock().unwrap().folder_sync.enabled {
                        force_sync = true;
                        queue.mark_dirty(DirtyKey::Source(()), Instant::now());
                    }
                }
                if changed && !t.is_cancelled() {
                    reads.send(Read::Snapshot(t, f, Feedback::Background)).map_err(err)?;
                }
            } else {
                codex_rpc.clear();
                next_codex_rpc = Instant::now() + Duration::from_secs(30);
                let prev = std::mem::replace(&mut sync_shared.lock().unwrap().codex_rpc_readable, false);
                if prev {
                    if let Some((t, f)) = gate.begin() {
                        reads.send(Read::Snapshot(t, f, Feedback::Background)).map_err(err)?;
                    }
                }
            }
        }
        if now >= next_ag_poll {
            let ag_config = &settings.lock().unwrap().antigravity;
            next_ag_poll = now + Duration::from_secs(u64::from(ag_config.poll_interval_secs.max(1)));
            if started && ag_config.enabled {
                pending.ag_poll = true;
                queue.mark_dirty(DirtyKey::Source(()), now);
            }
        }
        if now >= periodic {
            periodic = now + WATCH_HEALTH_INTERVAL;
            if started {
                pending.maintenance = true;
                if now >= next_inventory {
                    pending.reconcile();
                    next_inventory = now + INVENTORY_INTERVAL;
                }
                queue.reconcile_all(now);
            }
        }
        if !queue.drain_ready(now).is_empty() {
            if let Some((token, flag)) = gate.begin() {
                let rebuild = std::mem::take(&mut full);
                let mut changes = std::mem::take(&mut pending);
                let cancelled = || token.is_cancelled();
                let live = store.with_cancellation(flag.clone());
                let config = settings.lock().unwrap().clone();
                let mut summary = changes.manual.take()
                    .filter(|(request, _)| !request.is_cancelled())
                    .map(|(_, result)| result);
                if summary.is_some() {
                    changes.reconcile();
                    force_sync |= config.folder_sync.enabled;
                    if codex.is_err() && config.codex.enabled {
                        codex = CodexRoots::from_env().map_err(err);
                        if let Ok(roots) = &codex { forbidden_roots.push(roots.home.clone()); }
                    }
                    if ag.is_err() && config.antigravity.enabled {
                        ag = AntigravityRoots::from_env().map_err(err);
                        if let Ok(roots) = &ag { forbidden_roots.push(roots.brain_dir.clone()); }
                    }
                }
                let publish_now = std::mem::take(&mut force_sync);
                let drive_mode=desktop_capture && config.folder_sync.enabled && config.folder_sync.webdav_connection.is_some();
                let mut completed=false;
                let mut quota_due=false;
                let mut completion=|id:String,at:i64| {
                    if drive_mode && at>=started_at && at<=now_ms() {
                        let last=drive_completions.entry(id).or_default();
                        if at>*last {*last=at;completed=true;}
                    }
                };
                if config.codex.enabled {
                    let result = codex.as_ref().map_err(Clone::clone).and_then(|codex| {
                        if changes.maintenance {
                            changes.codex.all |= refresh_log_watch(
                                &mut watcher,
                                || DirectoryWatcher::codex(&codex.home, tx.clone()),
                            );
                        }
                        if changes.codex.pending() && !cancelled() {
                            let scan=sync_codex_once(
                                codex,
                                &live,
                                now_ms(),
                                rebuild,
                                changes.codex.scope(&cancelled),
                            )?;
                            if let Some(s) = &mut summary { s.record_scan(&scan, ProviderId::Codex); }
                            for (id,at) in scan.finished_replies {completion(id,at);}
                        }
                        Ok(())
                    });
                    if let Err(e) = result {
                        if !token.is_cancelled() {
                            eprintln!("TokenPulse: Codex scan: {e}");
                            if let Some(s) = &mut summary { s.codex_error = true; }
                        }
                    }
                } else {
                    watcher.take();
                }
                if !config.antigravity.enabled {
                    ag_watcher.take();
                }
                if !token.is_cancelled() && config.antigravity.enabled {
                    let result = ag.as_ref().map_err(Clone::clone).and_then(|ag| {
                        if changes.maintenance {
                            changes.ag.all |= refresh_log_watch(
                                &mut ag_watcher,
                                || DirectoryWatcher::antigravity(&ag.brain_dir, tx.clone()),
                            );
                        }
                        if (changes.ag_poll || changes.ag.pending()) && !cancelled() {
                            let ag_scan = sync_antigravity_once(
                                ag,
                                &live,
                                &mut scanners,
                                now_ms(),
                                rebuild,
                                changes.ag_scope(&cancelled),
                            )?;
                            if let Some(s) = &mut summary { s.record_scan(&ag_scan, ProviderId::Antigravity); }
                            for (id,at) in ag_scan.finished_replies {
                                completion(format!("ag:{id}"),at);
                                if desktop_capture && at >= started_at { quota_due |= desktop_monitor.reply(id,at); }
                            }
                        }
                        Ok(())
                    });
                    if let Err(e) = result {
                        if !token.is_cancelled() {
                            eprintln!("TokenPulse: Antigravity scan: {e}");
                            if let Some(s) = &mut summary { s.ag_error = true; }
                        }
                    }
                }
                if !token.is_cancelled() {
                    // Coalesce one scan batch and read before potentially slow WebDAV I/O.
                    if quota_due {
                        refresh_quota(true, summary.as_mut(), &mut desktop_monitor,
                            &mut next_desktop, &mut manual_quota)?;
                    }
                    let sync_now_ms = now_ms();
                    let cache=Path::new(config.folder_sync.sync_dir.as_deref().unwrap_or(""));
                    if drive_mode {drive.select(config.folder_sync.webdav_connection.as_deref().unwrap(),cache,&config.folder_sync.group_id,&sync_runtime.device_id);}
                    else {drive=Default::default();drive_wake=None;}
                    // Remember a deferred reply even when no more log events arrive.
                    if drive_mode {
                        drive_wake = drive.schedule.defer_until(
                            Instant::now(), completed || changes.repriced, publish_now,
                        );
                    }
                    let drive_due = drive_mode && drive_wake.is_none();
                    let sync_res = sync_folder_once(
                        &config.folder_sync,
                        &mut sync_runtime,
                        &live,
                        &forbidden_roots,
                        sync_now_ms,
                        publish_now || drive_due || completed || changes.repriced,
                    );
                    let dev_name = if config.folder_sync.device_name.trim().is_empty() {
                        default_device_name()
                    } else {
                        config.folder_sync.device_name.clone()
                    };
                    match sync_res {
                        Ok(outcome) => {
                            if drive_due && outcome.publication_error.is_none() && outcome.published_at_ms.is_some(){
                                if let Some(devices)=outcome.active_watch_dir.as_deref(){
                                    {
                                        let mut s=sync_shared.lock().unwrap();
                                        s.drive_pending=drive.unconfirmed(sync_runtime.seq);
                                    }
                                    ui.post(Event::DriveStatus);
                                    drive.sync(cache,devices,&config.folder_sync.group_id,&sync_runtime.device_id,sync_runtime.seq,now_ms);
                                    drive_wake = drive.schedule.defer_until(Instant::now(), false, false);
                                    if token.is_cancelled() {continue;}
                                    // Import any validated, downloaded peers without another cloud request.
                                    queue.mark_dirty(DirtyKey::Source(()),Instant::now());
                                }
                            }
                            {
                                let mut shared = sync_shared.lock().unwrap();
                                shared.device_name = dev_name;
                                shared.seq = sync_runtime.seq;
                                shared.last_published_at_ms = if drive_mode {drive.confirmed.map(|(_,at)|at)}else{outcome.published_at_ms};
                                shared.drive_pending=drive_mode && (outcome.publication_error.is_some() || drive.unconfirmed(sync_runtime.seq));
                                shared.sync_enabled = config.folder_sync.enabled
                                    && config.folder_sync.sync_dir.is_some();
                                shared.last_error = if outcome.publication_error.is_some() {
                                    outcome.publication_error
                                } else if outcome.peer_errors > 0 {
                                    Some(format!(
                                        "{} peer snapshot(s) failed validation",
                                        outcome.peer_errors
                                    ))
                                } else {
                                    drive.error.clone()
                                };
                            }
                            if outcome.seq_advanced {
                                ui.post(Event::SyncSeqAdvanced);
                            }
                            match outcome.active_watch_dir {
                                Some(watch_dir) => {
                                    let needs_rebind = sync_watcher
                                        .as_ref()
                                        .is_none_or(|(dir, _)| dir != &watch_dir);
                                    if needs_rebind {
                                        if let Some((_, mut old_w)) = sync_watcher.take() {
                                            let _ = old_w.stop();
                                        }
                                        if let Ok(w) =
                                            DirectoryWatcher::devices(&watch_dir, tx.clone())
                                        {
                                            sync_watcher = Some((watch_dir, w));
                                            // Import files replaced between the directory scan and registration.
                                            queue.mark_dirty(DirtyKey::Source(()), Instant::now());
                                        }
                                    } else if changes.maintenance {
                                        if let Some((_, w)) = &mut sync_watcher {
                                            if w.refresh_changed().unwrap_or(false) {
                                                queue.mark_dirty(
                                                    DirtyKey::Source(()),
                                                    Instant::now(),
                                                );
                                            }
                                        }
                                    }
                                }
                                None => {
                                    if let Some((_, mut old_w)) = sync_watcher.take() {
                                        let _ = old_w.stop();
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            let mut shared = sync_shared.lock().unwrap();
                            shared.drive_pending=drive_mode;
                            shared.device_name = dev_name;
                            shared.sync_enabled =
                                config.folder_sync.enabled && config.folder_sync.sync_dir.is_some();
                            shared.last_error = Some(e);
                        }
                    }
                }
                if !token.is_cancelled() {
                    if let Some(s) = &mut summary {
                        s.sync_error = config.folder_sync.enabled && sync_shared.lock().unwrap().last_error.is_some();
                    }
                    let feedback = summary.map_or(Feedback::Background, Feedback::Manual);
                    reads.send(Read::Snapshot(token, flag, feedback)).map_err(err)?;
                }
            }
        }
        let deadline = queue.next_deadline().unwrap_or(periodic).min(periodic).min(next_ag_poll);
        let deadline = if desktop_capture {
            let d = deadline.min(next_desktop);
            if started { d.min(next_codex_rpc) } else { d }
        } else {
            deadline
        };
        let deadline=drive_wake.map_or(deadline,|t|deadline.min(t));
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Work::Watch(event)) => {
                match event {
                    WatchEvent::Files(WatchTarget::Codex(root), paths) => {
                        if let Ok(roots) = &codex {
                            pending.codex.add(&roots.home.join(root.name()), paths);
                        }
                    }
                    WatchEvent::Files(WatchTarget::Antigravity, paths) => {
                        if let Ok(roots) = &ag {
                            pending.ag.add(&roots.brain_dir, paths);
                        }
                    }
                    WatchEvent::Dirty(_) | WatchEvent::DirectoryChanged(WatchTarget::Codex(_)) => {
                        pending.codex.all = true
                    }
                    WatchEvent::DirectoryChanged(WatchTarget::Antigravity) => pending.ag.all = true,
                    WatchEvent::Files(WatchTarget::Devices, _)
                    | WatchEvent::DirectoryChanged(WatchTarget::Devices) => {}
                    WatchEvent::OverflowReconcile => pending.reconcile(),
                }
                queue.mark_dirty(DirtyKey::Source(()), Instant::now());
            }
            Ok(Work::Refresh { full: rebuild }) => {
                next_desktop = Instant::now();
                next_codex_rpc = Instant::now() + Duration::from_secs(2);
                pending.reconcile();
                started = true;
                full |= rebuild;
                queue.reconcile_all(Instant::now());
            }
            Ok(Work::ManualRefresh(request)) => {
                if request.is_cancelled() { continue; }
                let mut summary = RefreshResult::default();
                if desktop_capture && settings.lock().unwrap().antigravity.enabled {
                    manual_quota = Some(request.clone());
                    desktop_monitor.request_usage();
                    next_desktop = Instant::now();
                    summary.quota = QuotaStatus::Waiting;
                }
                if desktop_capture && settings.lock().unwrap().codex.enabled {
                    codex_rpc.request_now();
                    next_codex_rpc = Instant::now();
                }
                pending.manual = Some((request, summary));
                started = true;
                queue.reconcile_all(Instant::now());
            }
            Ok(Work::SyncNow) => {
                pending.reconcile();
                started = true;
                force_sync = true;
                queue.reconcile_all(Instant::now());
            }
            Ok(Work::Account { session, action, target }) => {
                let now = now_ms();
                let deleted = matches!(&action, AccountAction::Delete).then(|| target.clone());
                let result = match action {
                    AccountAction::Rename(alias) => store.set_account_alias(target, alias, now),
                    AccountAction::Archive => store.set_account_archived(target, true, now),
                    AccountAction::Restore => store.set_account_archived(target, false, now),
                    AccountAction::Delete => store.delete_account(target, now),
                }.map_err(err);
                if result.is_ok() {
                    queue.mark_dirty(DirtyKey::Source(()), Instant::now());
                    if let Some((token, flag)) = gate.begin() {
                        let _ = reads.send(Read::Snapshot(token, flag, Feedback::Background));
                    }
                }
                ui.post(Event::AccountFinished { session, deleted, result });
            }
            Ok(Work::Device { session, action, target, mut state }) => {
                let cfg = &state.config.folder_sync;
                let cloud=cfg.webdav_connection.is_some();
                let now = now_ms();
                let result = if cfg.webdav_connection.is_some() {
                    Err("Device retirement and identity claims are available only for folder sync.".into())
                } else if *cfg != settings.lock().unwrap().folder_sync {
                    Err("Sync settings changed. Refresh the device list and try again.".into())
                } else if gate.begin().is_none() {
                    Err("Resume synchronization before managing devices.".into())
                } else {
                    match action {
                        DeviceAction::RetireDevice => retire_device(
                            cfg, &sync_runtime, store, &forbidden_roots, &target, "user", now,
                        ),
                        DeviceAction::RestoreDevice => restore_device(
                            cfg, &sync_runtime, store, &forbidden_roots, &target, now,
                        ),
                        DeviceAction::ClaimDevice => verify_claim_candidate(cfg, store, &forbidden_roots, &target)
                            .and_then(|()| claim_device(
                                &target, &mut state, &data_dir.join("config.json"), &mut sync_runtime,
                                store, &forbidden_roots, now,
                            )),
                    }
                };
                // A claim may have committed its identity before publication failed.
                {
                    let mut shared = sync_shared.lock().unwrap();
                    shared.device_id.clone_from(&sync_runtime.device_id);
                    shared.generation = sync_runtime.generation;
                    shared.seq = sync_runtime.seq;
                    if !cloud {shared.last_published_at_ms = sync_runtime.last_published_at_ms;}
                }
                ui.post(Event::DeviceFinished { session, action, target, result });
                queue.mark_dirty(DirtyKey::Source(()), Instant::now());
            }
            Ok(Work::Reprice) => {
                if let Some(cat) = tokenpulse_core_domain::pricing::active_catalog() {
                    if let Ok(Some(updated)) = store.reprice_entries_if_needed(cat) {
                        if updated > 0 {
                            pending.repriced = true;
                            started = true;
                            queue.reconcile_all(Instant::now());
                        }
                        if let Some((token, flag)) = gate.begin() {
                            let _ = reads.send(Read::Snapshot(token, flag, Feedback::Background));
                        }
                    }
                }
            }
            Ok(Work::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    // Persist the newest local snapshot even if the network is unavailable.
    let final_cfg = settings.lock().unwrap().folder_sync.clone();
    if final_cfg.enabled && final_cfg.sync_dir.is_some() {
        if let Ok(outcome) = sync_folder_once(
            &final_cfg,
            &mut sync_runtime,
            store,
            &forbidden_roots,
            now_ms(),
            true,
        ) {
            if desktop_capture && final_cfg.webdav_connection.is_some() && outcome.publication_error.is_none() && outcome.published_at_ms.is_some() && drive.unconfirmed(sync_runtime.seq) {
                if let (Some(cache),Some(devices))=(final_cfg.sync_dir.as_deref(),outcome.active_watch_dir.as_deref()){
                    drive.select(final_cfg.webdav_connection.as_deref().unwrap(),Path::new(cache),&final_cfg.group_id,&sync_runtime.device_id);
                    drive.sync(Path::new(cache),devices,&final_cfg.group_id,&sync_runtime.device_id,sync_runtime.seq,now_ms);
                }
            }
            if outcome.seq_advanced {
                let mut shared = sync_shared.lock().unwrap();
                shared.seq = sync_runtime.seq;
                shared.last_published_at_ms = if final_cfg.webdav_connection.is_some(){drive.confirmed.map(|(_,at)|at)}else{outcome.published_at_ms};
            }
        }
    }
    if let Some(mut w) = watcher {
        w.stop().map_err(err)?;
    }
    if let Some((_, mut w)) = sync_watcher {
        w.stop().map_err(err)?;
    }
    Ok(())
}

struct Workers {
    tx: Sender<Work>,
    settings: Arc<Mutex<AppConfig>>,
    sync_shared: Arc<Mutex<SyncShared>>,
    reads: Sender<Read>,
    gate: Arc<Gate>,
    shutdown: Arc<AtomicBool>,
    join: Option<JoinHandle<AppResult<()>>>,
}
impl Workers {
    fn start(
        desktop_capture: bool,
        path: PathBuf,
        data_dir: PathBuf,
        config: AppConfig,
        sync_shared: SyncShared,
        ui: Mailbox,
        gate: Arc<Gate>,
        tx: Sender<Work>,
        rx: Receiver<Work>,
    ) -> AppResult<Self> {
        let (reads, queries) = mpsc::channel();
        reads.send(Read::Initial).map_err(err)?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let stop = shutdown.clone();
        let cancel = gate.clone();
        let requests = tx.clone();
        let reader_tx = reads.clone();
        let settings = Arc::new(Mutex::new(config));
        let worker_settings = settings.clone();
        let shared = Arc::new(Mutex::new(sync_shared));
        let reader_shared = shared.clone();
        let reader_settings = settings.clone();
        let reader_gate = gate.clone();
        let worker_shared = shared.clone();
        let join = thread::Builder::new()
            .name("TokenPulse sync".into())
            .spawn(move || {
                let run = || -> AppResult<()> {
                    let store = StoreHandle::open(path).map_err(err)?;
                    let source = store.clone();
                    let target = ui.clone();
                    let reader = thread::Builder::new()
                        .name("TokenPulse cache".into())
                        .spawn(move || read_loop(source, reader_shared, reader_settings, reader_gate, queries, target, stop))
                        .map_err(err)?;
                    let outcome = scan_loop(
                        desktop_capture,
                        &store,
                        &data_dir,
                        &worker_settings,
                        &worker_shared,
                        &cancel,
                        requests,
                        rx,
                        &reader_tx,
                        &ui,
                    );
                    let _ = reader_tx.send(Read::Stop);
                    reader.join().map_err(|_| "Cache thread panicked")?;
                    outcome
                };
                let result = run();
                if let Err(e) = &result {
                    ui.post(Event::Fatal(e.clone()));
                }
                result
            })
            .map_err(err)?;
        Ok(Self {
            tx,
            settings,
            sync_shared: shared,
            reads,
            gate,
            shutdown,
            join: Some(join),
        })
    }
    fn stop(&mut self) -> AppResult<()> {
        let Some(join) = self.join.take() else {
            return Ok(());
        };
        self.shutdown.store(true, Ordering::Release);
        self.gate.interrupt(|c| {
            c.disable();
        });
        let _ = self.tx.send(Work::Stop);
        let _ = self.reads.send(Read::Stop);
        join.join().map_err(|_| "Sync thread panicked")?
    }
}
impl Drop for Workers {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

// Keep application code outside the window procedure. Menus, common dialogs,
// and WebView2 initialization/teardown can all run nested message pumps.
struct Route {
    ui: Mailbox,
    gate: Arc<Gate>,
    work: Sender<Work>,
    activate: u32,
}
thread_local! { static ROUTE: RefCell<Option<Route>> = const { RefCell::new(None) }; }

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_SYNC_DONE {
        return LRESULT(0);
    }
    let handled = ROUTE.with(|slot| {
        let route = slot.borrow();
        let Some(route) = route.as_ref() else {
            return false;
        };
        let event = if msg == TRAY_MESSAGE {
            Event::Tray(lp.0)
        } else if msg == WM_OVERLAY_ACTION {
            Event::OverlayAction(wp.0)
        } else if msg != 0 && msg == route.activate {
            Event::Open
        } else if msg == WM_CLOSE || (msg==WM_ENDSESSION && wp.0!=0) {
            Event::Exit
        } else if let Some(change) = native::classify_window_message(msg, wp.0) {
            let (reason, pause) = match change {
                PowerSessionEvent::Suspended => (PauseReason::SystemSuspended, true),
                PowerSessionEvent::Resumed => (PauseReason::SystemSuspended, false),
                PowerSessionEvent::SessionLocked => (PauseReason::ScreenLocked, true),
                PowerSessionEvent::SessionUnlocked => (PauseReason::ScreenLocked, false),
            };
            if pause {
                route.gate.interrupt(|controller| {
                    controller.pause(reason);
                });
            } else if route.gate.ctl.resume(reason) == ResumeAction::FullReconcile {
                let _ = route.work.send(Work::Refresh { full: true });
            }
            Event::Power
        } else {
            return false;
        };
        route.ui.post(event);
        true
    });
    if handled {
        LRESULT(isize::from(msg == WM_POWERBROADCAST))
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
    }
}

struct HostWindow {
    hwnd: HWND,
    instance: HINSTANCE,
    registered: bool,
    subscribed: bool,
}
impl HostWindow {
    fn create() -> AppResult<Self> {
        unsafe {
            let instance = GetModuleHandleW(None).map_err(err)?.into();
            let app_icon = LoadImageW(
                instance,
                windows::core::PCWSTR(1 as *const u16),
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE | LR_SHARED,
            )
            .map(|h| HICON(h.0))
            .unwrap_or_default();
            let class = WNDCLASSW {
                lpfnWndProc: Some(host_proc),
                lpszClassName: w!("TokenPulse.AppHost"),
                hInstance: instance,
                hIcon: app_icon,
                ..Default::default()
            };
            let registered = RegisterClassW(&class) != 0;
            if !registered && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(err(Error::from_win32()));
            }
            let mut host = Self {
                hwnd: HWND::default(),
                instance,
                registered,
                subscribed: false,
            };
            host.hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.lpszClassName,
                w!("TokenPulse"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                instance,
                None,
            )
            .map_err(err)?;
            native::register_session_notifications(host.hwnd).map_err(err)?;
            host.subscribed = true;
            Ok(host)
        }
    }
}
impl Drop for HostWindow {
    fn drop(&mut self) {
        ROUTE.with(|r| {
            r.borrow_mut().take();
        });
        if self.subscribed {
            let _ = native::unregister_session_notifications(self.hwnd);
        }
        unsafe {
            if !self.hwnd.is_invalid() {
                let _ = DestroyWindow(self.hwnd);
            }
            if self.registered {
                let _ = UnregisterClassW(w!("TokenPulse.AppHost"), self.instance);
            }
        }
    }
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

fn detail_hwnd() -> AppResult<HWND> {
    // The supplied host keeps its HWND private. Restrict lookup to the thread
    // that owns this host so a concurrent benchmark cannot receive focus.
    unsafe {
        let mut after = HWND::default();
        loop {
            let hwnd =
                FindWindowExW(None, after, w!("TokenPulse.Detail.Web"), None).map_err(err)?;
            if GetWindowThreadProcessId(hwnd, None) == GetCurrentThreadId() {
                return Ok(hwnd);
            }
            after = hwnd;
        }
    }
}

struct Desktop {
    hwnd: HWND,
    paths: AppPaths,
    state: PersistedState,
    tray: Option<TrayHost>,
    overlay: Option<OverlayWindow>,
    detail: Option<DetailWindowHost>,
    detail_session: u64,
    view_revision: u64,
    ready: bool,
    filter: Filter,
    frame: Option<Frame>,
    paused: bool,
    bench: bool,
    update_in_flight: Arc<AtomicBool>,
    drive_connecting: bool,
    update_status: UpdateUiStatus,
    available_update: Option<crate::updater::UpdateCandidate>,
    pending_update: Option<crate::updater::StagedUpdate>,
    ui: Mailbox,
    workers: Workers,
}
impl Desktop {
    fn setup_overlay(&mut self) -> AppResult<()> {
        if !self.state.overlay_visible {
            if let Some(o) = &self.overlay {
                self.state.taskbar_offset_x = o.taskbar_offset_x();
            }
            self.overlay.take();
            return Ok(());
        }
        let fresh = self.overlay.is_none();
        if fresh {
            let created = OverlayWindow::create().map_err(err)?;
            created.set_action_host(self.hwnd, WM_OVERLAY_ACTION);
            self.overlay = Some(created);
        }
        let o = self.overlay.as_ref().unwrap();
        let config = &self.state.config;
        o.set_theme(config.theme).map_err(err)?;
        o.set_language(config.language).map_err(err)?;
        o.set_opacity(config.overlay_opacity_pct).map_err(err)?;
        o.set_taskbar_anchor(config.taskbar_position, self.state.taskbar_offset_x)
            .map_err(err)?;
        self.paint_overlay()?;
        if fresh {
            o.show().map_err(err)?;
        }
        Ok(())
    }
    fn paint_overlay(&self) -> AppResult<()> {
        if let (Some(o), Some(f)) = (&self.overlay, &self.frame) {
            let mut dto = f.overlay.clone();
            dto.codex_enabled = self.state.config.codex.enabled;
            dto.antigravity_enabled = self.state.config.antigravity.enabled;
            if !dto.codex_enabled {
                dto.codex.clear();
                dto.codex_plan_type = None;
                dto.codex_today_tokens = None;
                dto.codex_today_coverage = Coverage::Unknown;
            }
            let ag = if dto.antigravity_enabled {
                f.ag_today_tokens
            } else {
                dto.antigravity.clear();
                dto.antigravity_plan_type = None;
                dto.antigravity_today_tokens = None;
                dto.antigravity_today_coverage = Coverage::Unknown;
                None
            };
            dto.today_models.retain(|m| match m.provider {
                ProviderId::Codex => dto.codex_enabled,
                ProviderId::Antigravity => dto.antigravity_enabled,
            });
            o.update_snapshot_with_offline_tokens(dto, ag)
                .map_err(err)?;
        }
        Ok(())
    }
    fn tray_status(&mut self) -> AppResult<()> {
        let active = self.workers.gate.ctl.active_token().is_some();
        let cfg = &self.state.config;
        let now = now_ms();
        let threshold = f64::from(cfg.low_quota_threshold_pct);
        let mut status = TrayIconState::Offline;
        let mut lines = Vec::new();
        if cfg.folder_sync.enabled && cfg.folder_sync.webdav_connection.is_some() {
            let s=self.workers.sync_shared.lock().unwrap();
            let zh=cfg.language==Language::ZhCn;
            let text=if s.last_error.is_some(){if zh{"同步失败，稍后重试"}else{"Sync failed"}}
                else if s.drive_pending || s.last_published_at_ms.is_none(){if zh{"待云端确认"}else{"Awaiting confirmation"}}
                else if zh{"云端已确认"}else{"Confirmed"};
            lines.push(format!("坚果云 WebDAV · {text}"));
        }
        if let Some(f) = &self.frame {
            let hide_5h = is_pro_plan(f.overlay.codex_plan_type.as_deref());
            if cfg.codex.enabled && !f.quotas.is_empty() {
                let relevant: Vec<_> = f
                    .quotas
                    .iter()
                    .filter(|q| !(hide_5h && q.period_kind == QuotaPeriodKind::FiveHour))
                    .collect();
                for q in &relevant {
                    let period = match q.period_kind.short_tag() {
                        Some(tag) => tag,
                        None if !q.target_label.is_empty() => q.target_label.clone(),
                        None => continue,
                    };
                    if let QuotaWindowState::Active {
                        remaining_pct,
                        resets_in_ms,
                        ..
                    } = q.window_state(now)
                    {
                        let reset_part = resets_in_ms
                            .filter(|ms| *ms > 0)
                            .map(|ms| {
                                let dur = format_reset_duration(ms, cfg.language);
                                if cfg.language == Language::ZhCn {
                                    format!(" · {dur}后重置")
                                } else {
                                    format!(" · {dur}")
                                }
                            })
                            .unwrap_or_default();
                        lines.push(format!("Codex {period}: {remaining_pct:.0}%{reset_part}"));
                    }
                }
                status = if relevant
                    .iter()
                    .any(|q| should_alert_low_quota(q, threshold, now))
                {
                    TrayIconState::LowQuota
                } else {
                    TrayIconState::Healthy
                };
            }
            if let Some(tokens) = f.overlay.today_tokens {
                let label = if cfg.language == Language::ZhCn {
                    "今日"
                } else {
                    "Today"
                };
                lines.push(format!("{label}: {tokens} tokens"));
                if status == TrayIconState::Offline {
                    status = TrayIconState::Healthy;
                }
            }
        }
        let tooltip = lines.join("\n");
        if !active {
            status = TrayIconState::Paused;
        }
        if self.tray.is_none() {
            self.tray = TrayHost::new(self.hwnd, TRAY_ID, status, cfg.language).ok();
        }
        if let Some(tray) = &mut self.tray {
            let _ = tray.update(status, cfg.language, &tooltip);
            if active && cfg.codex.enabled && !self.bench {
                if let Some(f) = &self.frame {
                    let hide_5h = is_pro_plan(f.overlay.codex_plan_type.as_deref());
                    for q in &f.quotas {
                        if hide_5h && q.period_kind == QuotaPeriodKind::FiveHour {
                            continue;
                        }
                        let _ = tray.notify_low_quota(
                            q,
                            threshold,
                            now,
                            i64::from(cfg.cooldown_minutes) * 60_000,
                        );
                    }
                }
            }
        }
        Ok(())
    }
    fn persist(&mut self) -> AppResult<()> {
        if self.bench {
            return Ok(());
        }
        if let Some(o) = &self.overlay {
            self.state.taskbar_offset_x = o.taskbar_offset_x();
        }
        save_state(&self.paths.config_path, &self.state)
    }
    fn apply(&mut self, mut next: PersistedState) -> AppResult<()> {
        next.config = next.config.sanitized();
        let before = self.state.clone();
        let startup_changed = next.config.start_on_login != before.config.start_on_login;
        let exe = if startup_changed {
            Some(std::env::current_exe().map_err(err)?)
        } else {
            None
        };
        if let Some(exe) = &exe {
            native::autostart::set_enabled(next.config.start_on_login, exe)?;
        }
        let providers_changed = next.config.codex != before.config.codex
            || next.config.antigravity != before.config.antigravity;
        let sync_changed = next.config.folder_sync != before.config.folder_sync;
        if next.config.folder_sync.device_name.trim().is_empty() {
            next.config.folder_sync.device_name = default_device_name();
        }
        self.state = next;
        if let Err(e) = self.setup_overlay().and_then(|()| self.persist()) {
            self.state = before;
            if let Some(exe) = &exe {
                native::autostart::set_enabled(self.state.config.start_on_login, exe)?;
            }
            self.setup_overlay()?;
            return Err(e);
        }
        if providers_changed || sync_changed {
            *self.workers.settings.lock().unwrap() = self.state.config.clone();
            {
                let mut shared = self.workers.sync_shared.lock().unwrap();
                shared.device_name = self.state.config.folder_sync.device_name.clone();
                shared.sync_enabled = self.state.config.folder_sync.enabled
                    && self.state.config.folder_sync.sync_dir.is_some();
                if sync_changed {
                    shared.last_published_at_ms=None;
                    shared.drive_pending=shared.sync_enabled && self.state.config.folder_sync.webdav_connection.is_some();
                    shared.last_error=None;
                }
                if !shared.sync_enabled {
                    shared.last_error = None;
                }
            }
            self.workers.gate.interrupt(|c| c.invalidate());
            let work = if sync_changed {
                Work::SyncNow
            } else {
                Work::Refresh { full: false }
            };
            self.workers.tx.send(work).map_err(err)?;
        }
        self.tray_status()?;
        self.read_detail(None)
    }
    fn read_detail(&self, format: Option<ExportFormat>) -> AppResult<()> {
        if self.ready {
            let flag = self.workers.gate.sql_cancel.lock().unwrap().clone();
            self.workers
                .reads
                .send(Read::Detail(
                    self.view_revision,
                    self.filter.clone(),
                    format,
                    flag,
                ))
                .map_err(err)?;
        }
        Ok(())
    }
    fn push(&self, mut d: DashboardSnapshotDto) -> AppResult<()> {
        if let Some(host) = self.detail.as_ref().filter(|_| self.ready) {
            for card in &mut d.providers {
                let enabled = match card.provider {
                    ProviderId::Codex => self.state.config.codex.enabled,
                    ProviderId::Antigravity => self.state.config.antigravity.enabled,
                };
                if !enabled {
                    card.availability = ProviderAvailability::Disabled;
                    if card.provider == ProviderId::Antigravity {
                        card.quotas.clear();
                        card.credits = None;
                    }
                }
            }
            let mut command_config = self.state.config.clone();
            command_config.copy_extensions_from(&AppConfig::default());
            host.push_snapshot(&d, &command_config).map_err(err)?;
        }
        Ok(())
    }
    fn push_update_status(&self) {
        if let Some(host) = self.detail.as_ref().filter(|_| self.ready) {
            let _ = host.push_update_status(&self.update_status);
        }
    }
    fn push_detail_toast(&self, msg: &str) {
        if let Some(host) = self.detail.as_ref().filter(|_| self.ready) {
            let _ = host.push_toast(msg);
        }
    }
    fn start_manual_update_check(&mut self, from_tray: bool) {
        if self.bench {
            return;
        }
        if self
            .update_in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            let msg = if self.state.config.language == Language::ZhCn {
                "正在检查或下载更新，请稍候..."
            } else {
                "An update check or download is already in progress..."
            };
            self.push_detail_toast(msg);
            if from_tray && !self.ready {
                unsafe {
                    MessageBoxW(
                        None,
                        &HSTRING::from(msg),
                        w!("TokenPulse"),
                        MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
                    );
                }
            }
            return;
        }
        self.update_status = UpdateUiStatus {
            state: "checking",
            current_version: crate::updater::APP_VERSION,
            latest_tag: None,
            error: None,
        };
        self.push_update_status();
        let ui = self.ui.clone();
        let flag = self.update_in_flight.clone();
        let spawn = thread::Builder::new()
            .name("TokenPulse update check".into())
            .spawn(move || {
                let _guard = FlagGuard(flag);
                let result = crate::updater::check_for_update();
                drop(_guard);
                ui.post(Event::ManualUpdateChecked { from_tray, result });
            });
        if let Err(e) = spawn {
            self.update_in_flight.store(false, Ordering::Release);
            let err_msg = e.to_string();
            self.update_status = UpdateUiStatus {
                state: "error",
                current_version: crate::updater::APP_VERSION,
                latest_tag: None,
                error: Some(err_msg),
            };
            self.push_update_status();
        }
    }
    fn start_manual_update_apply(&mut self, from_tray: bool) {
        if self.bench {
            return;
        }
        if self
            .update_in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            let msg = if self.state.config.language == Language::ZhCn {
                "正在下载或检查更新，请稍候..."
            } else {
                "An update operation is already in progress..."
            };
            self.push_detail_toast(msg);
            return;
        }
        let candidate = self.available_update.clone();
        self.update_status = UpdateUiStatus {
            state: "downloading",
            current_version: crate::updater::APP_VERSION,
            latest_tag: candidate.as_ref().map(|c| c.tag.clone()),
            error: None,
        };
        self.push_update_status();
        let ui = self.ui.clone();
        let flag = self.update_in_flight.clone();
        let spawn = thread::Builder::new()
            .name("TokenPulse update apply".into())
            .spawn(move || {
                let _guard = FlagGuard(flag);
                let result = match candidate {
                    Some(rel) => crate::updater::stage_release(&rel),
                    None => crate::updater::check_and_stage_update()
                        .and_then(|opt| opt.ok_or_else(|| "already up to date".into())),
                };
                drop(_guard);
                ui.post(Event::ManualUpdateStaged { from_tray, result });
            });
        if let Err(e) = spawn {
            self.update_in_flight.store(false, Ordering::Release);
            let err_msg = e.to_string();
            self.update_status = UpdateUiStatus {
                state: "error",
                current_version: crate::updater::APP_VERSION,
                latest_tag: self.available_update.as_ref().map(|c| c.tag.clone()),
                error: Some(err_msg),
            };
            self.push_update_status();
        }
    }
    fn reap(&mut self) -> AppResult<()> {
        if self.detail.as_ref().is_some_and(|host| host.is_closed()) {
            let closed = self.detail.take().unwrap();
            self.ready = false;
            self.view_revision += 1;
            if let Some(e) = closed.take_close_error() {
                return Err(err(e));
            }
        }
        Ok(())
    }
    fn open_detail(&mut self) -> AppResult<()> {
        self.reap()?;
        if self.detail.is_some() {
            let hwnd = detail_hwnd()?;
            unsafe {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
            return Ok(());
        }
        self.detail_session += 1;
        self.view_revision += 1;
        self.filter = Filter::default();
        self.ready = false;
        let id = self.detail_session;
        let ui = self.ui.clone();
        match DetailWindowHost::open(&self.paths.webview_udf_dir, move |cmd| {
            ui.post(Event::Web(id, cmd))
        }) {
            Ok(host) => self.detail = Some(host),
            Err(DetailHostError::AlreadyClosed) => {}
            Err(DetailHostError::RuntimeMissing(_)) => {
                let text = if self.state.config.language == Language::ZhCn {
                    "详情面板需要 Microsoft Edge WebView2 Runtime。请从微软官方网站安装运行时，然后重新打开详情。托盘和任务栏状态栏仍可使用。"
                } else {
                    "Install the Microsoft Edge WebView2 Runtime from Microsoft's official website, then reopen Details. The tray and taskbar widget remain available."
                };
                unsafe {
                    MessageBoxW(
                        self.hwnd,
                        &HSTRING::from(text),
                        w!("TokenPulse"),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
            }
            Err(e) => return Err(err(e)),
        }
        Ok(())
    }
    fn command(&mut self, command: TrayCommand) -> AppResult<bool> {
        let mut next = self.state.clone();
        match command {
            TrayCommand::Exit => return Ok(false),
            TrayCommand::OpenDetail => {
                self.open_detail()?;
                return Ok(true);
            }
            TrayCommand::RefreshNow => {
                if let Some(work) = self.workers.gate.manual_refresh() {
                    self.workers.tx.send(work).map_err(err)?;
                } else {
                    self.push_detail_toast(if self.state.config.language == Language::ZhCn {
                        "采集已暂停，请先恢复监控后再刷新"
                    } else {
                        "Tracking is paused. Resume monitoring before refreshing."
                    });
                }
                return Ok(true);
            }
            TrayCommand::TogglePause => {
                self.paused = !self.paused;
                if self.paused {
                    self.workers.gate.interrupt(|c| {
                        c.pause(PauseReason::UserPaused);
                    });
                } else if self.workers.gate.ctl.resume(PauseReason::UserPaused)
                    == ResumeAction::FullReconcile
                {
                    self.workers
                        .tx
                        .send(Work::Refresh { full: true })
                        .map_err(err)?;
                }
                self.tray_status()?;
                return Ok(true);
            }
            TrayCommand::ToggleOverlay => next.overlay_visible = !next.overlay_visible,
            TrayCommand::SetTaskbarPosition(position) => {
                next.config.taskbar_position = position;
                next.taskbar_offset_x = None;
                next.overlay_visible = true;
            }
            TrayCommand::ToggleAutostart => {
                next.config.start_on_login = !next.config.start_on_login
            }
            TrayCommand::CheckUpdate => {
                self.start_manual_update_check(true);
                return Ok(true);
            }
            TrayCommand::ToggleTheme => {
                next.config.theme = match next.config.theme {
                    Theme::Dark => Theme::Light,
                    Theme::Light => Theme::Dark,
                }
            }
            TrayCommand::ToggleLanguage => {
                next.config.language = match next.config.language {
                    Language::ZhCn => Language::EnUs,
                    Language::EnUs => Language::ZhCn,
                }
            }
        }
        self.apply(next)?;
        Ok(true)
    }
    fn menu_flags(&self) -> TrayMenuState {
        TrayMenuState {
            overlay_visible: self.state.overlay_visible,
            taskbar_position: self.state.config.taskbar_position,
            paused: self.paused,
            autostart: self.state.config.start_on_login,
        }
    }
    fn tray_click(&mut self, lp: isize) -> AppResult<bool> {
        if (lp >> 16) as u16 != TRAY_ID {
            return Ok(true);
        }
        let flags = self.menu_flags();
        let cmd = match lp as u16 as u32 {
            // NOTIFYICON_VERSION_4 delivers NIN_SELECT and NIN_KEYSELECT.
            NIN_SELECT | 0x401 | WM_LBUTTONUP | WM_LBUTTONDBLCLK => Some(TrayCommand::OpenDetail),
            WM_CONTEXTMENU => match &self.tray {
                Some(tray) => tray.handle_callback(LPARAM(lp), flags).map_err(err)?,
                None => None,
            },
            WM_RBUTTONUP => {
                let mut point = POINT::default();
                unsafe {
                    GetCursorPos(&mut point).map_err(err)?;
                }
                match &self.tray {
                    Some(tray) => tray.popup(point, flags).map_err(err)?,
                    None => None,
                }
            }
            _ => None,
        };
        if let Some(cmd) = cmd {
            return self.command(cmd);
        }
        Ok(true)
    }
    fn overlay_action(&mut self, action: usize) -> AppResult<bool> {
        match action {
            OVERLAY_ACTION_OPEN_DETAIL => {
                self.open_detail()?;
            }
            OVERLAY_ACTION_CONTEXT_MENU => {
                let mut point = POINT::default();
                unsafe {
                    GetCursorPos(&mut point).map_err(err)?;
                }
                let flags = self.menu_flags();
                let cmd = match &self.tray {
                    Some(tray) => tray.popup(point, flags).map_err(err)?,
                    None => None,
                };
                if let Some(cmd) = cmd {
                    return self.command(cmd);
                }
            }
            OVERLAY_ACTION_MOVED => {
                self.persist()?;
            }
            _ => {}
        }
        Ok(true)
    }
    fn web(&mut self, cmd: HostCommand) -> AppResult<()> {
        match cmd {
            HostCommand::Ready => {
                self.ready = true;
                self.push_update_status();
                self.read_detail(None)?;
            }
            HostCommand::Refresh => {
                self.command(TrayCommand::RefreshNow)?;
            }
            HostCommand::Filter {
                provider,
                range,
                device_id,
                account_id,
            } => {
                self.filter = Filter::new(&provider, &range, device_id, account_id)?;
                self.view_revision += 1;
                self.read_detail(None)?;
            }
            HostCommand::UpdateConfig(mut config) => {
                config.copy_extensions_from(&self.state.config);
                // A WebView message must not select an upload source or grant on its own.
                config.folder_sync.sync_dir.clone_from(&self.state.config.folder_sync.sync_dir);
                config.folder_sync.webdav_connection.clone_from(&self.state.config.folder_sync.webdav_connection);
                let mut next = self.state.clone();
                let taskbar_position_changed =
                    config.taskbar_position != next.config.taskbar_position;
                next.config = config;
                if taskbar_position_changed {
                    next.taskbar_offset_x = None;
                }
                self.apply(next)?;
            }
            HostCommand::ConnectDrive => {
                if !self.drive_connecting {
                    let cfg=&self.state.config.folder_sync;
                    let existing=cfg.sync_dir.as_deref().map(Path::new).filter(|p| p.is_dir() && (cfg.webdav_connection.is_some() || p.file_name().is_some_and(|n| n=="sync-cache")));
                    let dir=if let Some(p)=existing {p.to_owned()} else {
                        let Some(p)=pick_sync_folder(detail_hwnd()?, "选择本机 TokenPulse 快照缓存目录（不要选网盘同步目录）")? else {return Ok(());};
                        PathBuf::from(p)
                    };
                    let cache=validate_sync_root(&dir,&forbidden_sync_roots(&self.paths.data_dir))?.to_string_lossy().into_owned();
                    self.drive_connecting=true;
                    let ui=self.ui.clone();
                    thread::spawn(move||ui.post(Event::DriveSetup(crate::drive::connect().map(|id|id.map(|id|(cache,id)))) ));
                }
            }
            HostCommand::PickSyncFolder => {
                let title = if self.state.config.language == Language::ZhCn {
                    "选择坚果云 / 本地同步目录"
                } else {
                    "Select Nutstore / Local Sync Folder"
                };
                if let Some(dir) = pick_sync_folder(detail_hwnd()?, title)? {
                    let forbidden = forbidden_sync_roots(&self.paths.data_dir);
                    match validate_sync_root(Path::new(&dir), &forbidden) {
                        Ok(valid) => {
                            let mut next = self.state.clone();
                            next.config.folder_sync.webdav_connection=None;
                            next.config.folder_sync.sync_dir =
                                Some(valid.to_string_lossy().into_owned());
                            next.config.folder_sync.enabled = true;
                            self.apply(next)?;
                            if let Some(host) = &self.detail {
                                let msg = if self.state.config.language == Language::ZhCn {
                                    "已设置同步目录并开始同步"
                                } else {
                                    "Sync folder saved — syncing now"
                                };
                                let _ = host.push_toast(msg);
                            }
                        }
                        Err(_) => {
                            if let Some(host) = &self.detail {
                                let msg = if self.state.config.language == Language::ZhCn {
                                    "目录无效：请选择本地坚果云/网盘文件夹，避免网络共享、符号链接或客户端日志目录"
                                } else {
                                    "Invalid folder: choose a local Nutstore/sync folder (not UNC, symlink, or app data directory)"
                                };
                                let _ = host.push_toast(msg);
                            }
                        }
                    }
                }
            }
            HostCommand::SyncNow => {
                self.workers.tx.send(Work::SyncNow).map_err(err)?;
                if let Some(host) = &self.detail {
                    let msg = if self.state.config.language == Language::ZhCn {
                        "正在触发目录同步..."
                    } else {
                        "Syncing folder..."
                    };
                    let _ = host.push_toast(msg);
                }
            }
            HostCommand::AccountAction(action, target) => {
                if matches!(&action, AccountAction::Delete) {
                    let prompt = if self.state.config.language == Language::ZhCn {
                        "删除此账号的档案和本机额度快照？历史用量将保留。"
                    } else {
                        "Delete this account's profile and local quota snapshots? Usage history is retained."
                    };
                    let answer = unsafe {
                        MessageBoxW(self.hwnd, &HSTRING::from(prompt), w!("TokenPulse"),
                            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND)
                    };
                    if answer != IDYES {
                        return Ok(());
                    }
                }
                self.workers.tx.send(Work::Account { session: self.detail_session, action, target }).map_err(err)?;
            }
            HostCommand::DeviceAction(action, target) => {
                let work = Work::Device {
                    session: self.detail_session,
                    action,
                    target: target.clone(),
                    state: Box::new(self.state.clone()),
                };
                if self.workers.tx.send(work).is_err() {
                    if let Some(host) = &self.detail {
                        host.push_device_result(action, &target, &Err("Sync worker unavailable".into()))
                            .map_err(err)?;
                    }
                }
            }
            HostCommand::ToggleOverlay => {
                self.command(TrayCommand::ToggleOverlay)?;
            }
            HostCommand::OpenRepository => {
                crate::updater::open_github_repository()?;
            }
            HostCommand::CheckUpdate => {
                self.start_manual_update_check(false);
            }
            HostCommand::ApplyUpdate => {
                self.start_manual_update_apply(false);
            }
            HostCommand::ExportJson | HostCommand::ExportCsv => {
                let format = if matches!(cmd, HostCommand::ExportJson) {
                    ExportFormat::Json
                } else {
                    ExportFormat::Csv
                };
                self.read_detail(Some(format))?;
            }
        }
        Ok(())
    }
    fn event(&mut self, event: Event) -> AppResult<bool> {
        match event {
            Event::Cached(frame) => {
                self.frame = Some(*frame);
                self.setup_overlay()?;
                self.tray_status()?;
                self.workers
                    .tx
                    .send(Work::Refresh { full: false })
                    .map_err(err)?;
            }
            Event::Synced(token, frame, mut feedback) if !token.is_cancelled() => {
                let mut display_error = frame.is_err();
                match frame {
                    Ok(frame) => self.frame = Some(*frame),
                    Err(error) => eprintln!("TokenPulse: reading dashboard: {error}"),
                }
                for result in [self.paint_overlay(), self.tray_status(), self.read_detail(None)] {
                    if let Err(error) = result {
                        display_error = true;
                        eprintln!("TokenPulse: {error}");
                    }
                }
                if let Feedback::Manual(summary) = &mut feedback {
                    summary.display_error = display_error;
                }
                let zh = self.state.config.language == Language::ZhCn;
                match feedback {
                    Feedback::Manual(summary) => self.push_detail_toast(&summary.message(zh)),
                    Feedback::QuotaFailure(status) => {
                        if let Some(message) = status.message(zh) { self.push_detail_toast(message); }
                    }
                    Feedback::Background => {}
                }
            }
            Event::SyncSeqAdvanced => {
                self.workers.sync_shared.lock().unwrap().copy_identity_to(&mut self.state);
                let _ = self.persist();
            }
            Event::DriveStatus => {self.tray_status()?;self.read_detail(None)?;}
            Event::DriveSetup(result) => {
                self.drive_connecting=false;
                match result {
                    Ok(Some((path,binding)))=>{
                        let mut next=self.state.clone();
                        next.config.folder_sync.webdav_connection=Some(binding);
                        next.config.folder_sync.sync_dir=Some(path);
                        next.config.folder_sync.enabled=true;
                        self.apply(next)?;
                        if let Some(host)=&self.detail {host.push_toast("坚果云 WebDAV 已连接，正在同步").map_err(err)?;}
                    }
                    Ok(None)=>{}
                    Err(e)=>{if let Some(host)=&self.detail {host.push_toast(&e).map_err(err)?;}}
                }
            }
            Event::AccountFinished { session, deleted, result } => {
                if session == self.detail_session {
                    let zh = self.state.config.language == Language::ZhCn;
                    match result {
                        Ok(()) => {
                            if deleted.is_some() && deleted == self.filter.account_id {
                                self.filter.account_id = None;
                            }
                            self.view_revision += 1;
                            self.read_detail(None)?;
                            self.push_detail_toast(if zh { "账号已更新" } else { "Account updated" });
                        }
                        Err(_) => self.push_detail_toast(if zh { "无法更新账号" } else { "Could not update account" }),
                    }
                }
            }
            Event::DeviceFinished { session, action, target, result } => {
                self.workers.sync_shared.lock().unwrap().copy_identity_to(&mut self.state);
                self.view_revision += 1;
                if session == self.detail_session {
                    if let Some(host) = self.detail.as_ref().filter(|_| self.ready) {
                        host.push_device_result(action, &target, &result).map_err(err)?;
                    }
                }
                self.read_detail(None)?;
            }
            Event::AutoUpdateStaged(staged) if !self.bench => {
                if self.state.config.auto_update {
                    self.pending_update = Some(staged);
                    return Ok(false);
                }
            }
            Event::ManualUpdateChecked { from_tray, result } if !self.bench => {
                let zh = self.state.config.language == Language::ZhCn;
                match result {
                    Ok(crate::updater::UpdateCheckOutcome::UpToDate { latest_tag, .. }) => {
                        self.available_update = None;
                        self.update_status = UpdateUiStatus {
                            state: "up_to_date",
                            current_version: crate::updater::APP_VERSION,
                            latest_tag,
                            error: None,
                        };
                        self.push_update_status();
                        let msg = if zh {
                            format!("当前已是最新版本 (v{})", crate::updater::APP_VERSION)
                        } else {
                            format!("Already up to date (v{})", crate::updater::APP_VERSION)
                        };
                        self.push_detail_toast(&msg);
                        if from_tray && !self.ready {
                            unsafe {
                                MessageBoxW(
                                    None,
                                    &HSTRING::from(&msg),
                                    w!("TokenPulse"),
                                    MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
                                );
                            }
                        }
                    }
                    Ok(crate::updater::UpdateCheckOutcome::UpdateAvailable(candidate)) => {
                        let tag = candidate.tag.clone();
                        self.available_update = Some(candidate);
                        self.update_status = UpdateUiStatus {
                            state: "available",
                            current_version: crate::updater::APP_VERSION,
                            latest_tag: Some(tag.clone()),
                            error: None,
                        };
                        self.push_update_status();
                        let toast = if zh {
                            format!("发现新版本 {tag}（当前 v{}）", crate::updater::APP_VERSION)
                        } else {
                            format!(
                                "Update available: {tag} (current v{})",
                                crate::updater::APP_VERSION
                            )
                        };
                        self.push_detail_toast(&toast);
                        if from_tray && !self.ready {
                            let prompt = if zh {
                                format!(
                                    "发现新版本 {tag}（当前 v{}）。\n是否立即下载并更新重启？",
                                    crate::updater::APP_VERSION
                                )
                            } else {
                                format!(
                                    "A new version {tag} is available (current v{}).\nDownload, verify, and restart now?",
                                    crate::updater::APP_VERSION
                                )
                            };
                            let answer = unsafe {
                                MessageBoxW(
                                    None,
                                    &HSTRING::from(&prompt),
                                    w!("TokenPulse"),
                                    MB_YESNO | MB_ICONINFORMATION | MB_SETFOREGROUND,
                                )
                            };
                            if answer == IDYES {
                                self.start_manual_update_apply(true);
                            }
                        }
                    }
                    Err(err_msg) => {
                        self.update_status = UpdateUiStatus {
                            state: "error",
                            current_version: crate::updater::APP_VERSION,
                            latest_tag: None,
                            error: Some(err_msg.clone()),
                        };
                        self.push_update_status();
                        let toast = if zh {
                            "检查更新失败，请在设置中查看详情".to_owned()
                        } else {
                            "Update check failed — see Settings for details".to_owned()
                        };
                        self.push_detail_toast(&toast);
                        if from_tray && !self.ready {
                            let prompt = if zh {
                                format!("检查更新失败：\n{err_msg}")
                            } else {
                                format!("Update check failed:\n{err_msg}")
                            };
                            unsafe {
                                MessageBoxW(
                                    None,
                                    &HSTRING::from(&prompt),
                                    w!("TokenPulse"),
                                    MB_OK | MB_ICONWARNING | MB_SETFOREGROUND,
                                );
                            }
                        }
                    }
                }
            }
            Event::ManualUpdateStaged { from_tray, result } if !self.bench => {
                let zh = self.state.config.language == Language::ZhCn;
                match result {
                    Ok(staged) => {
                        let tag = staged.tag.clone();
                        self.update_status = UpdateUiStatus {
                            state: "restarting",
                            current_version: crate::updater::APP_VERSION,
                            latest_tag: Some(tag.clone()),
                            error: None,
                        };
                        self.push_update_status();
                        let msg = if zh {
                            format!("更新 {tag} 校验通过，正在重启...")
                        } else {
                            format!("Update {tag} verified — restarting...")
                        };
                        self.push_detail_toast(&msg);
                        self.pending_update = Some(staged);
                        return Ok(false);
                    }
                    Err(err_msg) => {
                        self.update_status = UpdateUiStatus {
                            state: "error",
                            current_version: crate::updater::APP_VERSION,
                            latest_tag: self.available_update.as_ref().map(|c| c.tag.clone()),
                            error: Some(err_msg.clone()),
                        };
                        self.push_update_status();
                        let toast = if zh {
                            "下载或安装更新失败，请重试".to_owned()
                        } else {
                            "Update download or install failed — please retry".to_owned()
                        };
                        self.push_detail_toast(&toast);
                        if from_tray && !self.ready {
                            let prompt = if zh {
                                format!("更新失败：\n{err_msg}")
                            } else {
                                format!("Update failed:\n{err_msg}")
                            };
                            unsafe {
                                MessageBoxW(
                                    None,
                                    &HSTRING::from(&prompt),
                                    w!("TokenPulse"),
                                    MB_OK | MB_ICONWARNING | MB_SETFOREGROUND,
                                );
                            }
                        }
                    }
                }
            }
            Event::Detail(id, flag, d)
                if id == self.view_revision && !flag.load(Ordering::Acquire) =>
            {
                let selection_gone = self.filter.device_id.as_deref().is_some_and(|id| {
                    id != "local" && !d.devices.iter().any(|dev| dev.device_id == id && !dev.retired)
                });
                if selection_gone {
                    self.filter.device_id = None;
                    self.view_revision += 1;
                    self.read_detail(None)?;
                } else {
                    self.push(*d)?;
                }
            }
            Event::Export(id, flag, format, range)
                if id == self.view_revision && self.ready && !flag.load(Ordering::Acquire) =>
            {
                if let Some(name) = save_export(detail_hwnd()?, &range, format)? {
                    self.reap()?;
                    if let Some(host) = &self.detail {
                        host.push_toast(&name).map_err(err)?;
                    }
                }
            }
            Event::Web(id, cmd) if id == self.detail_session && self.detail.is_some() => {
                self.web(cmd)?
            }
            Event::Tray(lp) if !self.bench => return self.tray_click(lp),
            Event::OverlayAction(action) if !self.bench => return self.overlay_action(action),
            Event::Open if !self.bench => self.open_detail()?,
            Event::Power => self.tray_status()?,
            Event::Exit => return Ok(false),
            Event::Error(e) | Event::Fatal(e) => return Err(e),
            _ => {}
        }
        Ok(true)
    }
    fn report_error(&self, e: &str) {
        eprintln!("TokenPulse: {e}");
        if let Some(detail) = self.detail.as_ref().filter(|_| self.ready) {
            let message = if self.state.config.language == Language::ZhCn {
                "操作未完成，请重试。"
            } else {
                "Operation failed. Please retry."
            };
            let _ = detail.push_toast(message);
        }
    }
}

fn bench_sample(
    app: &Desktop,
    startup: Duration,
    elapsed: Duration,
) -> AppResult<serde_json::Value> {
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = std::mem::size_of_val(&memory) as u32;
    memory.cb = size;
    unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&mut memory as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
            size,
        )
        .map_err(err)?;
    }
    let tray_id = NOTIFYICONIDENTIFIER {
        cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: app.hwnd,
        uID: u32::from(TRAY_ID),
        ..Default::default()
    };
    let tray_active = unsafe { Shell_NotifyIconGetRect(&tray_id) }.is_ok();
    Ok(serde_json::json!({
        "startup_ms": startup.as_secs_f64() * 1000.0,
        "duration_ms": elapsed.as_millis() as u64,
        "private_bytes_mb": memory.PrivateUsage as f64 / 1_048_576.0,
        "working_set_mb": memory.WorkingSetSize as f64 / 1_048_576.0,
        "overlay_present_commits": app.overlay.as_ref().map_or(0, OverlayWindow::present_commit_count),
        "tray_active": tray_active,
        "overlay_active": app.overlay.as_ref().is_some_and(OverlayWindow::is_visible),
    }))
}

fn pump(
    app: &mut Desktop,
    events: Receiver<Event>,
    started: Instant,
    duration: Option<Duration>,
) -> AppResult<Option<serde_json::Value>> {
    let mut first_frame = None;
    let mut timer_armed = false;
    loop {
        if let Err(e) = app.reap() {
            app.report_error(&e);
        }
        if let Some(e) = app
            .overlay
            .as_ref()
            .and_then(OverlayWindow::take_event_error)
        {
            return Err(err(e));
        }
        for event in events.try_iter() {
            let initial = matches!(&event, Event::Cached(_));
            let fatal = initial || matches!(&event, Event::Fatal(_)) || app.bench;
            match app.event(event) {
                Ok(true) => {}
                Ok(false) => {
                    return if app.bench {
                        Err("Benchmark interrupted".into())
                    } else {
                        Ok(None)
                    }
                }
                Err(e) if fatal => return Err(e),
                Err(e) => app.report_error(&e),
            }
            if initial {
                first_frame = Some(Instant::now());
            }
        }
        if let (Some(first), Some(target)) = (first_frame, duration) {
            let elapsed = first.elapsed();
            if elapsed >= target {
                return bench_sample(app, first.duration_since(started), elapsed).map(Some);
            }
            if !timer_armed {
                let tick = (target - elapsed).as_millis().clamp(1, 0x7fff_ffff) as u32;
                if unsafe { SetTimer(app.hwnd, BENCH_TIMER, tick, None) } == 0 {
                    return Err(err(Error::from_win32()));
                }
                timer_armed = true;
            }
        }
        let mut msg = MSG::default();
        unsafe {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(err(Error::from_win32())),
                0 if app.bench => return Err("Benchmark interrupted".into()),
                0 => return Ok(None),
                _ if msg.hwnd == app.hwnd
                    && msg.message == WM_TIMER
                    && msg.wParam.0 == BENCH_TIMER =>
                {
                    let _ = KillTimer(app.hwnd, BENCH_TIMER);
                    timer_armed = false;
                }
                _ => {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

fn run(bench: Option<(bool, Duration)>) -> AppResult<()> {
    let started = Instant::now();
    native::enable_per_monitor_dpi_v2().map_err(err)?;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(err)?;
    }
    let _apartment = Apartment;
    let _guard = if bench.is_none() {
        match InstanceGuard::acquire()? {
            InstanceGuard::AlreadyRunning => return Ok(()),
            primary => Some(primary),
        }
    } else {
        None
    };
    let host = HostWindow::create()?;
    let (sender, events) = mpsc::channel();
    let ui = Mailbox {
        hwnd: host.hwnd.0 as usize,
        sender,
    };
    let gate = Arc::new(Gate::default());
    let (tx, rx) = mpsc::channel();
    ROUTE.with(|r| {
        r.replace(Some(Route {
            ui: ui.clone(),
            gate: gate.clone(),
            work: tx.clone(),
            activate: if bench.is_none() {
                activate_message_id()
            } else {
                0
            },
        }))
    });
    let paths = AppPaths::discover()?;
    let mut state = load_state(&paths.config_path);
    if let Some((tray_only, _)) = bench {
        state.overlay_visible = !tray_only;
    } else {
        state.config.start_on_login = native::autostart::is_enabled()?;
    }
    let tray = TrayHost::new(
        host.hwnd,
        TRAY_ID,
        TrayIconState::Offline,
        state.config.language,
    )
    .ok();
    let sync_shared = SyncShared {
        identity_path: paths.config_path.with_file_name("device-identity.json"),
        publish_paused: state.publish_paused,
        recovery_notice: state.recovery_notice.clone(),
        ag_cache_key: None,
        ag_quota_scope: None,
        ag_cache_readable: false,
        desktop_readable: false,
        codex_rpc_readable: false,
        device_id: state.device_id.clone(),
        device_name: if state.config.folder_sync.device_name.trim().is_empty() {
            default_device_name()
        } else {
            state.config.folder_sync.device_name.clone()
        },
        generation: state.sync_generation,
        seq: state.sync_seq,
        last_published_at_ms: None,
        drive_pending: state.config.folder_sync.enabled && state.config.folder_sync.webdav_connection.is_some(),
        last_error: None,
        sync_enabled: state.config.folder_sync.enabled
            && state.config.folder_sync.sync_dir.is_some(),
    };
    let cached_catalog = if bench.is_none() {
        crate::updater::cleanup_stale_update_artifacts();
        let cat = crate::pricing_sync::load_cached_catalog(&paths.data_dir);
        if let Some(c) = &cat {
            tokenpulse_core_domain::pricing::set_active_catalog(Some(Arc::new(c.clone())));
        }
        cat
    } else {
        None
    };
    let workers = Workers::start(
        bench.is_none(),
        paths.db_path.clone(),
        paths.data_dir.clone(),
        state.config.clone(),
        sync_shared,
        ui.clone(),
        gate,
        tx,
        rx,
    )?;
    let update_in_flight = if bench.is_none() {
        if cached_catalog.is_some() {
            let _ = workers.tx.send(Work::Reprice);
        }
        let needs_pricing_fetch = cached_catalog
            .as_ref()
            .is_none_or(|c| !crate::pricing_sync::is_cache_fresh(c, now_ms()));
        if state.config.refresh_pricing_on_startup && needs_pricing_fetch {
            let data_dir = paths.data_dir.clone();
            let work_tx = workers.tx.clone();
            let _ = thread::Builder::new()
                .name("TokenPulse pricing".into())
                .spawn(move || {
                    if let Ok(fresh) =
                        crate::pricing_sync::fetch_and_cache_pricing(&data_dir, now_ms())
                    {
                        tokenpulse_core_domain::pricing::set_active_catalog(Some(Arc::new(fresh)));
                        let _ = work_tx.send(Work::Reprice);
                    }
                });
        }
        let update_in_flight = Arc::new(AtomicBool::new(false));
        if state.config.auto_update
            && update_in_flight
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            let update_ui = ui.clone();
            let flag = update_in_flight.clone();
            let spawn = thread::Builder::new()
                .name("TokenPulse updater".into())
                .spawn(move || {
                    let _guard = FlagGuard(flag);
                    if let Ok(Some(staged)) = crate::updater::check_and_stage_update() {
                        drop(_guard);
                        update_ui.post(Event::AutoUpdateStaged(staged));
                    }
                });
            if spawn.is_err() {
                update_in_flight.store(false, Ordering::Release);
            }
        }
        update_in_flight
    } else {
        Arc::new(AtomicBool::new(false))
    };
    let mut app = Desktop {
        hwnd: host.hwnd,
        paths,
        state,
        tray,
        overlay: None,
        detail: None,
        detail_session: 0,
        view_revision: 0,
        ready: false,
        filter: Filter::default(),
        frame: None,
        paused: false,
        bench: bench.is_some(),
        update_in_flight,
        drive_connecting:false,
        update_status: UpdateUiStatus::default(),
        available_update: None,
        pending_update: None,
        ui,
        workers,
    };
    let result = pump(
        &mut app,
        events,
        started,
        bench.map(|(_, duration)| duration),
    );
    if bench.is_some() {
        unsafe {
            let _ = KillTimer(host.hwnd, BENCH_TIMER);
        }
    }
    let staged_update = app.pending_update.take();
    // Always join before destroying the HWND that receives cross-thread wakeups.
    let stopped = app.workers.stop();
    app.workers.sync_shared.lock().unwrap().copy_identity_to(&mut app.state);
    let closed = app
        .detail
        .take()
        .map(|d| d.close().map_err(err))
        .transpose();
    let saved = if result.is_ok() {
        app.persist()
    } else {
        Ok(())
    };
    drop(app);
    drop(host);
    let sample = result?;
    stopped?;
    closed?;
    saved?;
    if let Some(staged) = staged_update {
        let _ = crate::updater::spawn_apply_and_restart(&staged);
    }
    if let Some(sample) = sample {
        println!("{sample}");
    }
    Ok(())
}


#[cfg(test)]
mod refresh_tests {
    use super::*;

    #[test]
    fn cold_start_displays_last_local_desktop_reading_without_a_live_window() {
        use crate::desktop_quota::SCOPE;
        use tokenpulse_provider_antigravity::statusline::StatusLineSnapshot;
        use tokenpulse_core_domain::quota::QuotaSourceKind;

        let dir = std::env::temp_dir().join(format!("tokenpulse-desktop-restart-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("usage.db");
        let store = StoreHandle::open(&path).unwrap();
        let observation = QuotaObservation {
            provider: ProviderId::Antigravity, scope_id: SCOPE.into(), account_confirmed: false,
            target_id: "gemini".into(), target_label: "Gemini Models".into(), period_kind: QuotaPeriodKind::Weekly,
            used_pct: Some(100.), resets_at_ms: Some(9000), event_time_ms: Some(1000),
            event_time_trusted: true, ingested_at_ms: 1000, source_kind: QuotaSourceKind::CachedSnapshot,
        };
        let snapshot = |quotas| StatusLineSnapshot { quotas, credit: None, context: None, scope_tag: None };
        crate::pipeline::commit_quota_snapshot(&store, snapshot(vec![observation]), "old-window".into(), 1000, SCOPE).unwrap();
        drop(store);

        let store = StoreHandle::open(&path).unwrap();
        let sync = SyncShared::default();
        assert!(!crate::pipeline::commit_quota_snapshot(&store, snapshot(vec![]), "new-window".into(), 2000, SCOPE).unwrap());
        let frame = cached_frame(&store, &sync, 2000).unwrap().overlay;
        assert!(frame.antigravity_cached);
        assert_eq!(frame.antigravity.len(), 1);
        let bar = &frame.antigravity[0];
        assert_eq!(bar.observed_at_ms, Some(1000));
        assert!(matches!(bar.state, QuotaWindowState::Active { remaining_pct: 0., resets_in_ms: Some(7000), .. }));
        let (bars, status, _) = antigravity_bars(&store, &sync, 9100, DeviceScope::LocalOnly, None).unwrap();
        assert_eq!(status, ProviderAvailability::CachedOnly);
        assert!(matches!(bars[0].state, QuotaWindowState::AwaitingNewActivity { last_used_pct: Some(100.), expired_at_ms: 9000 }));
        let (remote, _, _) = antigravity_bars(&store, &sync, 2000, DeviceScope::Remote("peer".into()), None).unwrap();
        assert!(remote.iter().all(|bar| bar.target_label != "Gemini Models"));
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ag_poll_discovers_all_only_without_watcher_paths() {
        let mut batch = PendingScan { ag_poll: true, ..Default::default() };
        assert!(batch.ag_scope(&|| false).paths.is_none());
        batch.ag.paths.insert(PathBuf::from("changed"));
        assert_eq!(batch.ag_scope(&|| false).paths, Some(&batch.ag.paths));
        batch.ag.all = true;
        assert!(batch.ag_scope(&|| false).paths.is_none());
    }

    #[test]
    fn manual_result_distinguishes_partial_reads_from_no_new_records() {
        let mut result = RefreshResult::default();
        assert_eq!(result.message(false), "Checked. No new records.");
        result.record_scan(&SyncSummary { file_errors: 1, ..Default::default() }, ProviderId::Codex);
        assert_eq!(result.message(false), "Some Codex logs could not be read.");
        result.record_scan(&SyncSummary { committed_entries: 1, ..Default::default() }, ProviderId::Antigravity);
        result.quota = QuotaStatus::Waiting;
        let message = result.message(true);
        assert!(message.contains("数据已更新") && message.contains("Codex") && message.contains("切回 Antigravity"));
    }

    #[test]
    fn pause_blocks_manual_refresh_and_invalidates_a_queued_click() {
        let gate = Gate::default();
        let Some(Work::ManualRefresh(queued)) = gate.manual_refresh() else { panic!("expected refresh") };
        gate.interrupt(|controller| { controller.pause(PauseReason::UserPaused); });
        assert!(gate.manual_refresh().is_none());
        assert!(queued.is_cancelled());
        assert!(gate.ctl.resume(PauseReason::UserPaused) == ResumeAction::FullReconcile);
        assert!(matches!(gate.manual_refresh(), Some(Work::ManualRefresh(_))));
        assert!(queued.is_cancelled());
    }
}

pub fn run_desktop() -> Result<(), String> {
    run(None)
}
pub fn run_bench(tray_only: bool, duration_ms: u64) -> Result<(), String> {
    run(Some((tray_only, Duration::from_millis(duration_ms))))
}
