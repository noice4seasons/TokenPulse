use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};
use tokenpulse_core_domain::{
    accounts::{derive_codex_account_id, is_valid_plan, mask_account_id, mask_email, AccountProfile},
    models::ProviderId,
    quota::{CreditObservation, CreditState, QuotaObservation, QuotaPeriodKind, QuotaSourceKind},
};
use windows::{
    core::{PCWSTR, PWSTR},
    Win32::System::Registry::*,
};

pub const SCOPE: &str = "codex:app-server";
const PERIOD: Duration = Duration::from_secs(300);
const RPC_TIMEOUT: Duration = Duration::from_secs(8);
const ACCOUNT_TIMEOUT: Duration = Duration::from_millis(400);
const MAX_LINE_BYTES: usize = 256 * 1024;
const MAX_LINES: usize = 64;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

#[derive(Debug, Clone, PartialEq)]
pub struct CodexRpcSnapshot {
    pub account: Option<AccountProfile>,
    pub cache_key: String,
    pub quotas: Vec<QuotaObservation>,
    pub credit: Option<CreditObservation>,
}

#[derive(Debug, PartialEq)]
pub enum RpcChange {
    None,
    Snapshot(CodexRpcSnapshot),
    Unavailable,
}

fn is_regular_non_reparse_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| {
        m.is_file() && (m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
    })
}

fn find_codex_exe_in_registry() -> Option<PathBuf> {
    let subkey: Vec<u16> =
        r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages"
            .encode_utf16()
            .chain(Some(0))
            .collect();
    let mut root_key = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut root_key) }.is_err() {
        return None;
    }
    struct KeyGuard(HKEY);
    impl Drop for KeyGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
    let _guard = KeyGuard(root_key);

    let apps_prefix = env::var_os("ProgramFiles").map(|pf| {
        PathBuf::from(pf)
            .join("WindowsApps")
            .join("OpenAI.Codex_")
            .to_string_lossy()
            .to_ascii_lowercase()
    })?;

    let mut matches: Vec<(String, PathBuf)> = Vec::new();
    let mut index = 0u32;
    loop {
        let mut name_buf = [0u16; 512];
        let mut name_len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                root_key,
                index,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                PWSTR::null(),
                None,
                None,
            )
        };
        index += 1;
        if status.is_err() {
            break;
        }
        let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        if !name.starts_with("OpenAI.Codex_") {
            continue;
        }
        let wide_name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let val_name: Vec<u16> = "PackageRootFolder".encode_utf16().chain(Some(0)).collect();
        let mut bytes = 0u32;
        if unsafe {
            RegGetValueW(
                root_key,
                PCWSTR(wide_name.as_ptr()),
                PCWSTR(val_name.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut bytes),
            )
        }
        .is_err()
            || bytes < 2
            || bytes > 8192
        {
            continue;
        }
        let mut val_buf = vec![0u16; (bytes as usize).div_ceil(2)];
        if unsafe {
            RegGetValueW(
                root_key,
                PCWSTR(wide_name.as_ptr()),
                PCWSTR(val_name.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(val_buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            )
        }
        .is_err()
        {
            continue;
        }
        let chars = (bytes as usize / 2).min(val_buf.len());
        let folder = String::from_utf16_lossy(&val_buf[..chars])
            .trim_end_matches('\0')
            .to_owned();
        if !folder.to_ascii_lowercase().starts_with(&apps_prefix) {
            continue;
        }
        let exe = PathBuf::from(folder)
            .join("app")
            .join("resources")
            .join("codex.exe");
        if is_regular_non_reparse_file(&exe) {
            matches.push((name, exe));
        }
    }
    matches.sort_by(|a, b| b.0.cmp(&a.0));
    matches.into_iter().next().map(|(_, path)| path)
}

fn find_codex_exe() -> Option<PathBuf> {
    if let Some(path) = find_codex_exe_in_registry() {
        return Some(path);
    }
    if let Some(pf) = env::var_os("ProgramFiles") {
        let windows_apps = PathBuf::from(pf).join("WindowsApps");
        if let Ok(entries) = fs::read_dir(windows_apps) {
            let mut candidates: Vec<(String, PathBuf)> = entries
                .filter_map(Result::ok)
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if !name.starts_with("OpenAI.Codex_") {
                        return None;
                    }
                    let exe = e.path().join("app").join("resources").join("codex.exe");
                    is_regular_non_reparse_file(&exe).then_some((name, exe))
                })
                .collect();
            candidates.sort_by(|a, b| b.0.cmp(&a.0));
            if let Some((_, path)) = candidates.into_iter().next() {
                return Some(path);
            }
        }
    }
    let mut fallbacks = Vec::new();
    if let Some(profile) = env::var_os("USERPROFILE") {
        fallbacks.push(PathBuf::from(profile).join(".cargo").join("bin").join("codex.exe"));
    }
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        fallbacks.push(
            PathBuf::from(local)
                .join("Programs")
                .join("Codex")
                .join("codex.exe"),
        );
    }
    if let Some(path_env) = env::var_os("PATH") {
        for dir in env::split_paths(&path_env) {
            let s = dir.to_string_lossy();
            if dir.is_absolute() && !s.starts_with(r"\\") && !s.starts_with("//") {
                fallbacks.push(dir.join("codex.exe"));
            }
        }
    }
    fallbacks.into_iter().find(|p| is_regular_non_reparse_file(p))
}

fn reset_ms(v: &Value) -> Option<i64> {
    let n = v.as_i64()?;
    if n <= 0 {
        return None;
    }
    if n < 100_000_000_000 {
        n.checked_mul(1000)
    } else {
        Some(n)
    }
}

#[cfg(test)]
fn parse_rate_limits_response(line: &[u8], at: i64) -> Option<CodexRpcSnapshot> {
    parse_snapshot(line, None, at)
}

fn parse_snapshot(line: &[u8], account_line: Option<&[u8]>, at: i64) -> Option<CodexRpcSnapshot> {
    let root: Value = serde_json::from_slice(line).ok()?;
    if root.get("error").is_some_and(|e| !e.is_null()) {
        return None;
    }
    let result = root.get("result")?;
    let limits = result
        .get("rateLimits")
        .filter(|v| v.is_object())
        .or_else(|| {
            result
                .pointer("/rateLimitsByLimitId/codex")
                .filter(|v| v.is_object())
        })?;
    let account_id = result
        .get("accountId")
        .or_else(|| result.get("account_id"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let account_reply: Option<Value> = account_line.and_then(|line| serde_json::from_slice(line).ok());
    let account_data = account_reply.as_ref()
        .filter(|reply| reply.get("error").is_none_or(Value::is_null))
        .and_then(|reply| reply.get("result"))
        .and_then(|result| match result.get("account") {
            Some(account) => account.as_object().map(|_| account),
            None => result.get("email").map(|_| result),
        })
        .filter(|account| {
            let read_id = account.get("accountId").or_else(|| account.get("account_id"))
                .and_then(Value::as_str);
            !matches!((account_id, read_id), (Some(quota), Some(read)) if quota != read.trim())
        });
    let email = account_data.and_then(|account| account.get("email")).and_then(Value::as_str);
    let masked_email = email.and_then(mask_email);
    let email_key = email.filter(|_| masked_email.is_some()).map(|s| s.trim().to_ascii_lowercase());
    let id = account_id.or(email_key.as_deref())
        .and_then(|raw| derive_codex_account_id(raw, |input| Sha256::digest(input).into()));
    let plan_type = limits.get("planType").or_else(|| limits.get("plan_type"))
        .or_else(|| result.get("planType")).or_else(|| result.get("plan_type"))
        .and_then(Value::as_str).map(str::trim).filter(|s| is_valid_plan(s))
        .or_else(|| account_data.and_then(|a| a.get("planType").or_else(|| a.get("plan_type"))).and_then(Value::as_str)
            .map(str::trim).filter(|s| is_valid_plan(s)))
        .map(str::to_owned);
    let account = id.and_then(|id| AccountProfile::observed(
        id, masked_email.or_else(|| account_id.and_then(mask_account_id)), plan_type.clone(), at,
    ));
    let cache_key = hex::encode(Sha256::digest(
        account.as_ref().map_or(SCOPE, |profile| profile.account_id.as_str()).as_bytes(),
    ));
    let account_confirmed = account.is_some();

    let mut quotas = Vec::new();
    for (key, label) in [("primary", "Primary"), ("secondary", "Secondary")] {
        let w = &limits[key];
        if !w.is_object() {
            continue;
        }
        let mins = w
            .get("windowDurationMins")
            .or_else(|| w.get("window_minutes"))
            .and_then(|v| v.as_u64());
        let used_pct = w
            .get("usedPercent")
            .or_else(|| w.get("used_percent"))
            .and_then(|v| v.as_f64())
            .filter(|n| n.is_finite() && (0.0..=100.0).contains(n));
        let resets_at_ms = w
            .get("resetsAt")
            .or_else(|| w.get("resets_at"))
            .and_then(reset_ms);
        quotas.push(QuotaObservation {
            provider: ProviderId::Codex,
            scope_id: SCOPE.into(),
            account_confirmed,
            target_id: key.into(),
            target_label: label.into(),
            period_kind: QuotaPeriodKind::from(mins),
            used_pct,
            resets_at_ms,
            event_time_ms: Some(at),
            event_time_trusted: true,
            ingested_at_ms: at,
            source_kind: QuotaSourceKind::LocalRpcVerified,
        });
    }

    let c = &limits["credits"];
    let has_credits = c
        .get("hasCredits")
        .or_else(|| c.get("has_credits"))
        .and_then(|v| v.as_bool());
    let unlimited = c.get("unlimited").and_then(|v| v.as_bool());
    let state = match (has_credits, unlimited) {
        (Some(false), _) => CreditState::None,
        (Some(true), Some(true)) => CreditState::Unlimited,
        (Some(true), Some(false)) => {
            let balance_text = match &c["balance"] {
                Value::String(s) if s.len() <= 48 && s.bytes().any(|b| b.is_ascii_digit())
                    && s.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                    && s.bytes().filter(|&b| b == b'.').count() <= 1 => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            };
            CreditState::Limited { balance_text }
        }
        _ => CreditState::Unknown,
    };
    let credit = (plan_type.is_some() || state != CreditState::Unknown || c.is_object()).then_some(
        CreditObservation {
            provider: ProviderId::Codex,
            scope_id: SCOPE.into(),
            event_time_ms: Some(at),
            ingested_at_ms: at,
            plan_type,
            service_tier: None,
            state,
            account_confirmed,
        },
    );

    if quotas.is_empty() && credit.is_none() && account.is_none() {
        return None;
    }
    Some(CodexRpcSnapshot {
        account,
        cache_key,
        quotas,
        credit,
    })
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_response(rx: &mpsc::Receiver<Vec<u8>>, id: u64, deadline: Instant) -> Option<Vec<u8>> {
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        let line = rx.recv_timeout(left).ok()?;
        let Ok(v) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if v.get("id").and_then(|x| x.as_u64()) != Some(id) {
            continue;
        }
        if v.get("error").is_some_and(|e| !e.is_null()) || v.get("result").is_none() {
            return None;
        }
        return Some(line);
    }
}

fn fetch_live(at: i64) -> Option<CodexRpcSnapshot> {
    let exe = find_codex_exe()?;
    let mut child = Command::new(&exe)
        .args(["app-server", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let _guard = ChildGuard(child);

    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("codex-rpc-reader".into())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            for _ in 0..MAX_LINES {
                let mut line = Vec::new();
                match reader.by_ref().take((MAX_LINE_BYTES + 1) as u64).read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if line.len() > MAX_LINE_BYTES => break,
                    Ok(_) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                }
            }
        })
        .ok()?;

    let deadline = Instant::now() + RPC_TIMEOUT;
    let init = br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"TokenPulse","version":"1.6.0"},"capabilities":{"experimentalApi":false}}}"#;
    stdin.write_all(init).ok()?;
    stdin.write_all(b"\n").ok()?;
    stdin.flush().ok()?;
    wait_response(&rx, 1, deadline)?;

    stdin
        .write_all(br#"{"jsonrpc":"2.0","method":"initialized"}"#)
        .ok()?;
    stdin.write_all(b"\n").ok()?;
    stdin
        .write_all(br#"{"jsonrpc":"2.0","id":2,"method":"account/rateLimits/read","params":{}}"#)
        .ok()?;
    stdin.write_all(b"\n").ok()?;
    stdin.flush().ok()?;

    let resp = wait_response(&rx, 2, deadline)?;
    let account_deadline = (Instant::now() + ACCOUNT_TIMEOUT).min(deadline);
    let account = if Instant::now() < account_deadline && stdin.write_all(
        b"{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"account/read\",\"params\":{\"refreshToken\":false}}\n",
    ).and_then(|_| stdin.flush()).is_ok() {
        wait_response(&rx, 3, account_deadline)
    } else {
        None
    };
    parse_snapshot(&resp, account.as_deref(), at)
}

#[derive(Default)]
pub struct Collector {
    due: Option<Instant>,
    immediate: bool,
    healthy: bool,
}

impl Collector {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn request_now(&mut self) {
        self.immediate = true;
    }
    pub fn wake(&self, now: Instant) -> Instant {
        if self.immediate {
            return now;
        }
        self.due.unwrap_or(now)
    }
    pub fn tick(&mut self, at: i64) -> RpcChange {
        self.poll(Instant::now(), at, fetch_live)
    }
    fn poll(
        &mut self,
        now: Instant,
        at: i64,
        fetch: impl FnOnce(i64) -> Option<CodexRpcSnapshot>,
    ) -> RpcChange {
        let periodic = self.due.is_none_or(|t| now >= t);
        if std::mem::take(&mut self.immediate) || periodic {
            if periodic {
                self.due = Some(now + PERIOD);
            }
            if let Some(snapshot) = fetch(at) {
                self.healthy = true;
                return RpcChange::Snapshot(snapshot);
            }
            self.healthy = false;
            return RpcChange::Unavailable;
        }
        RpcChange::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_free_monthly_rpc_response_and_hashes_account_id() {
        let raw = br#"{"id":2,"result":{"accountId":"acct-secret-123","rateLimits":{"limitId":"codex","primary":{"usedPercent":0,"windowDurationMins":43200,"resetsAt":1799216648},"secondary":null,"credits":{"hasCredits":false,"unlimited":false,"balance":null},"planType":"free"}}}"#;
        let snap = parse_rate_limits_response(raw, 5_000).unwrap();
        assert!(!snap.cache_key.contains("acct-secret-123"));
        assert_eq!(snap.cache_key.len(), 64);
        assert_eq!(snap.quotas.len(), 1);
        assert_eq!(snap.quotas[0].period_kind, QuotaPeriodKind::Unknown(Some(43_200)));
        assert_eq!(snap.quotas[0].used_pct, Some(0.0));
        assert_eq!(snap.quotas[0].resets_at_ms, Some(1_799_216_648_000));
        assert_eq!(snap.quotas[0].source_kind, QuotaSourceKind::LocalRpcVerified);
        assert!(snap.quotas[0].account_confirmed);
        let credit = snap.credit.unwrap();
        assert_eq!(credit.plan_type.as_deref(), Some("free"));
        assert_eq!(credit.state, CreditState::None);
        assert!(credit.account_confirmed);
    }

    #[test]
    fn parses_prolite_and_plus_dual_window_rpc_responses() {
        let prolite = br#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":89,"windowDurationMins":10080,"resetsAt":1796888533},"secondary":null,"credits":{"hasCredits":false,"unlimited":false,"balance":"0"},"planType":"prolite"}}}"#;
        let snap = parse_rate_limits_response(prolite, 100).unwrap();
        assert_eq!(snap.quotas.len(), 1);
        assert_eq!(snap.quotas[0].period_kind, QuotaPeriodKind::Weekly);
        assert_eq!(snap.quotas[0].used_pct, Some(89.0));
        assert!(!snap.quotas[0].account_confirmed);
        assert_eq!(snap.credit.unwrap().plan_type.as_deref(), Some("prolite"));

        let plus = br#"{"id":2,"result":{"rateLimitsByLimitId":{"codex":{"primary":{"usedPercent":12.5,"windowDurationMins":300,"resetsAt":1700001000},"secondary":{"usedPercent":40,"windowDurationMins":10080,"resetsAt":1700500000},"credits":{"hasCredits":true,"unlimited":false,"balance":"12.34"},"planType":"plus"}}}}"#;
        let snap = parse_rate_limits_response(plus, 200).unwrap();
        assert_eq!(snap.quotas.len(), 2);
        assert_eq!(snap.quotas[0].period_kind, QuotaPeriodKind::FiveHour);
        assert_eq!(snap.quotas[1].period_kind, QuotaPeriodKind::Weekly);
        assert_eq!(
            snap.credit.unwrap().state,
            CreditState::Limited {
                balance_text: Some("12.34".into())
            }
        );
    }

    #[test]
    fn handles_null_windows_with_plan_and_rejects_errors() {
        let empty_windows = br#"{"id":2,"result":{"rateLimits":{"primary":null,"secondary":null,"credits":{"hasCredits":false,"unlimited":false},"planType":"free"}}}"#;
        let snap = parse_rate_limits_response(empty_windows, 10).unwrap();
        assert!(snap.quotas.is_empty());
        assert_eq!(snap.credit.unwrap().plan_type.as_deref(), Some("free"));

        let err_resp = br#"{"id":2,"error":{"code":-32600,"message":"unauthenticated"}}"#;
        assert!(parse_rate_limits_response(err_resp, 10).is_none());
    }

    #[test]
    fn optional_account_read_enriches_and_falls_back_without_exposing_raw_values() {
        let quota = br#"{"result":{"rateLimits":{"primary":{"usedPercent":12,"windowDurationMins":300}}}}"#;
        let account = br#"{"result":{"account":{"type":"chatgpt","email":"alice@example.com","planType":"plus"}}}"#;
        let snapshot = parse_snapshot(quota, Some(account), 7).unwrap();
        let profile = snapshot.account.unwrap();
        assert_eq!(profile.masked_identity.as_deref(), Some("a***@example.com"));
        assert_eq!(profile.plan_type.as_deref(), Some("plus"));
        let expected = hex::encode(Sha256::digest(b"codex-acct:alice@example.com"));
        assert_eq!(profile.account_id, format!("codex:{}", &expected[..16]));
        assert!(!serde_json::to_string(&profile).unwrap().contains("alice@example.com"));
        let unavailable = br#"{"error":{"code":-32601,"message":"unsupported"}}"#;
        let fallback = parse_snapshot(quota, Some(unavailable), 7).unwrap();
        assert!(fallback.account.is_none());
        assert_eq!(fallback.quotas[0].used_pct, Some(12.));
    }

    #[test]
    fn collector_respects_five_minute_period_and_manual_trigger() {
        let mut c = Collector::default();
        let t = Instant::now();
        let ok = |at: i64| {
            Some(CodexRpcSnapshot {
                account: None,
                cache_key: "k".into(),
                quotas: vec![],
                credit: Some(CreditObservation {
                    provider: ProviderId::Codex,
                    scope_id: SCOPE.into(),
                    event_time_ms: Some(at),
                    ingested_at_ms: at,
                    plan_type: Some("free".into()),
                    service_tier: None,
                    state: CreditState::None,
                    account_confirmed: true,
                }),
            })
        };
        assert!(matches!(c.poll(t, 1, ok), RpcChange::Snapshot(_)));
        assert_eq!(c.wake(t), t + PERIOD);
        assert_eq!(
            c.poll(t + Duration::from_secs(60), 2, |_| panic!("unexpected poll")),
            RpcChange::None
        );
        c.request_now();
        assert_eq!(c.wake(t + Duration::from_secs(60)), t + Duration::from_secs(60));
        assert!(matches!(
            c.poll(t + Duration::from_secs(60), 3, ok),
            RpcChange::Snapshot(_)
        ));
        assert_eq!(c.wake(t + Duration::from_secs(60)), t + PERIOD);
        assert_eq!(c.poll(t + PERIOD, 4, |_| None), RpcChange::Unavailable);
    }

    #[test]
    #[ignore = "requires local authenticated official codex.exe"]
    fn live_app_server_rate_limits() {
        let snap = fetch_live(1_700_000_000_000).expect("live codex app-server snapshot");
        assert!(snap.credit.is_some());
        println!(
            "plan={:?} quotas={:?}",
            snap.credit.as_ref().and_then(|c| c.plan_type.as_deref()),
            snap.quotas
                .iter()
                .map(|q| (q.period_kind, q.used_pct, q.resets_at_ms))
                .collect::<Vec<_>>()
        );
    }
}
