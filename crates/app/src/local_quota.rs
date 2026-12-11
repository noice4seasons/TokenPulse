// The desktop daemon advertises its loopback endpoint in a per-port descriptor.
// Only read the descriptor for a verified official listener. Never log its contents.
use crate::desktop_quota::{Change, Monitor, SCOPE};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Read,
    os::windows::fs::MetadataExt,
    path::PathBuf,
    time::{Duration, Instant},
};
use tokenpulse_core_domain::{
    accounts::{derive_ag_account_id, mask_email},
    models::ProviderId,
    quota::{QuotaObservation, QuotaPeriodKind, QuotaSourceKind},
};
use windows::{
    core::PWSTR,
    Win32::{Foundation::CloseHandle, NetworkManagement::IpHelper::*, System::Threading::*},
};

const PERIOD: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hub {
    pid: u32,
    http_port: u16,
    csrf_token: String,
}

fn official(pid: u32) -> bool {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let ok =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return false;
        }
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    [("LOCALAPPDATA", "Programs"), ("ProgramFiles", "")]
        .iter()
        .any(|(base, sub)| {
            env::var_os(base).is_some_and(|root| {
                PathBuf::from(root)
                    .join(sub)
                    .join(r"Antigravity\resources\bin\language_server.exe")
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&path)
            })
        })
}

fn listeners() -> Option<Vec<(u32, u16)>> {
    // IPv4 TCP_TABLE_OWNER_PID_LISTENER returns a DWORD count followed by
    // MIB_TCPROW_OWNER_PID records (six DWORDs, address and port in network order).
    let mut size = 0;
    unsafe { GetExtendedTcpTable(None, &mut size, false, 2, TCP_TABLE_OWNER_PID_LISTENER, 0) };
    if !(4..=4_194_304).contains(&size) {
        return None;
    }
    let mut words = vec![0u32; (size as usize).div_ceil(4)];
    if unsafe {
        GetExtendedTcpTable(
            Some(words.as_mut_ptr().cast()),
            &mut size,
            false,
            2,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    } != 0
    {
        return None;
    }
    Some(
        words[1..]
            .chunks_exact(6)
            .take(words[0] as usize)
            .filter(|r| r[1].to_ne_bytes() == [127, 0, 0, 1])
            .map(|r| (r[5], u16::from_be(r[2] as u16)))
            .collect(),
    )
}

fn descriptor(pid: u32, port: u16) -> Option<Hub> {
    let mut path = PathBuf::from(env::var_os("USERPROFILE")?);
    for part in [
        ".gemini",
        "antigravity",
        "daemon",
        &format!("hub_{port}.json"),
    ] {
        path.push(part);
        if fs::symlink_metadata(&path).ok()?.file_attributes() & 0x400 != 0 {
            return None;
        }
    }
    if !path.is_file() || !official(pid) {
        return None;
    }
    let mut data = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(8193)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() > 8192 {
        return None;
    }
    let hub: Hub = serde_json::from_slice(&data).ok()?;
    (hub.pid == pid && hub.http_port == port).then_some(hub)
}

#[cfg(test)]
fn parse(bytes: &[u8], at: i64) -> Option<Vec<QuotaObservation>> {
    let root: Value = serde_json::from_slice(bytes).ok()?;
    parse_rows(&root["response"], at)
}

fn parse_rows(response: &Value, at: i64) -> Option<Vec<QuotaObservation>> {
    let mut groups = response["groups"]
        .as_array()?
        .iter()
        .filter(|g| g["displayName"] == "Gemini Models");
    let g = groups.next()?;
    if groups.next().is_some() || g["disabled"] == true {
        return None;
    }
    let buckets = g["buckets"].as_array()?;
    let mut rows = Vec::new();
    for (name, period_kind) in [
        ("weekly", QuotaPeriodKind::Weekly),
        ("5h", QuotaPeriodKind::FiveHour),
    ] {
        let mut matches = buckets.iter().filter(|b| b["window"] == name);
        let Some(b) = matches.next() else { continue };
        if matches.next().is_some() || b["disabled"] == true {
            continue;
        }
        let Some(f) = b["remainingFraction"]
            .as_f64()
            .filter(|f| (0.0..=1.0).contains(f))
        else {
            continue;
        };
        rows.push(QuotaObservation {
            provider: ProviderId::Antigravity,
            scope_id: SCOPE.into(),
            account_confirmed: false,
            target_id: "gemini".into(),
            target_label: "Gemini Models".into(),
            period_kind,
            used_pct: Some(100.0 - f * 100.0),
            resets_at_ms: b["resetTime"]
                .as_str()
                .and_then(tokenpulse_provider_antigravity::scanner::timestamp),
            event_time_ms: Some(at),
            event_time_trusted: true,
            ingested_at_ms: at,
            source_kind: QuotaSourceKind::CachedSnapshot,
        });
    }
    (!rows.is_empty()).then_some(rows)
}

struct ProjectedIdentity {
    account_id: Option<String>,
    masked_email: Option<String>,
    digest: Option<[u8; 32]>,
}

fn project_identity(response: &Value) -> ProjectedIdentity {
    let user = response.get("user").unwrap_or(&response["userInfo"]);
    let account_id = response.get("scopeTag").or_else(|| response.get("scope_tag"))
        .or_else(|| user.get("scopeTag")).or_else(|| user.get("scope_tag"))
        .and_then(Value::as_str).and_then(derive_ag_account_id);
    let email = response.get("email").or_else(|| response.get("userEmail"))
        .or_else(|| user.get("email")).or_else(|| response.get("user"))
        .and_then(Value::as_str);
    let masked_email = email.and_then(mask_email);
    let identity = email.filter(|_| masked_email.is_some()).map(|s| s.trim().to_ascii_lowercase())
        .or_else(|| user.get("id").or_else(|| response.get("userId")).or_else(|| response.get("user_id"))
            .unwrap_or(user).as_str().map(|s| s.trim().to_owned()));
    let digest = identity.filter(|id| !id.is_empty()).map(|id| Sha256::digest(id.as_bytes()).into());
    ProjectedIdentity { account_id, masked_email, digest }
}

fn read(at: i64) -> Option<Change> {
    let mut hubs = listeners()?
        .into_iter()
        .filter_map(|(pid, port)| descriptor(pid, port));
    let hub = hubs.next()?;
    if hubs.next().is_some() {
        return None;
    } // Ambiguous account. Let the foreground window decide.
    let bytes = crate::net::local_quota(hub.http_port, &hub.csrf_token)?;
    let root: Value = serde_json::from_slice(&bytes).ok()?;
    let response = &root["response"];
    let rows = parse_rows(response, at)?;
    let identity = project_identity(response);
    let mut key = Sha256::new();
    key.update(format!("local:{}:{}", hub.pid, hub.http_port));
    if let Some(digest) = identity.digest {
        // Invalidate partial-window inheritance when the loopback identity changes.
        key.update(digest);
    }
    let key = hex::encode(key.finalize());
    match identity.account_id {
        Some(account_id) => Some(Change::AccountSnapshot {
            key, rows, account_id, masked_identity: identity.masked_email,
        }),
        None => Some(Change::Snapshot(key, rows)),
    }
}

#[derive(Default)]
pub struct Collector {
    fallback: Monitor,
    due: Option<Instant>,
    immediate: bool,
    healthy: bool,
    replies: std::collections::VecDeque<(String, i64)>,
}
impl Collector {
    pub fn clear(&mut self) -> Change {
        *self = Self::default();
        Change::Clear
    }
    pub fn request_usage(&mut self) {
        self.immediate = true;
        self.fallback.request_usage();
    }
    pub fn reply(&mut self, id: String, at: i64) -> bool {
        if self.replies.iter().any(|(c, t)| *c == id && *t >= at) {
            return false;
        }
        self.replies.retain(|(c, _)| *c != id);
        if self.replies.len() >= 64 {
            self.replies.pop_front();
        }
        self.replies.push_back((id.clone(), at));
        self.fallback.reply(id, at);
        self.immediate = true;
        true
    }
    pub fn wake(&self, now: Instant) -> Instant {
        if self.immediate {
            return now;
        }
        let due = self.due.unwrap_or(now);
        if self.healthy {
            due
        } else {
            due.min(now + Duration::from_secs(5))
        }
    }
    pub fn tick(&mut self, at: i64) -> Change {
        self.poll(Instant::now(), at, read, Monitor::tick)
    }
    fn poll(
        &mut self,
        now: Instant,
        at: i64,
        read: impl FnOnce(i64) -> Option<Change>,
        fallback: impl FnOnce(&mut Monitor, i64) -> Change,
    ) -> Change {
        // Extra reads must not postpone the regular one-minute deadline.
        let periodic = self.due.is_none_or(|t| now >= t);
        if std::mem::take(&mut self.immediate) || periodic {
            if periodic {
                self.due = Some(now + PERIOD);
            }
            if let Some(snapshot) = read(at) {
                self.healthy = true;
                self.fallback.clear();
                return snapshot;
            }
            let lost = std::mem::take(&mut self.healthy);
            let change = fallback(&mut self.fallback, at);
            return if lost && matches!(change, Change::None) {
                Change::CachedOnly
            } else {
                change
            };
        }
        if self.healthy {
            Change::None
        } else {
            fallback(&mut self.fallback, at)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_only_unambiguous_gemini_balances() {
        let data=br#"{"response":{"groups":[{"displayName":"Claude and GPT models","buckets":[]},{"displayName":"Gemini Models","buckets":[{"window":"weekly","remainingFraction":0.953,"resetTime":"2026-12-14T00:27:37Z"},{"window":"5h","remainingFraction":0}]}]}}"#;
        let rows = parse(data, 123).unwrap();
        assert_eq!(rows.len(), 2);
        assert!((rows[0].used_pct.unwrap() - 4.7).abs() < 1e-6);
        assert!(rows[0].resets_at_ms.is_some());
        assert_eq!(rows[1].used_pct, Some(100.0));
        assert_eq!(rows[1].resets_at_ms, None);
        assert!(parse(br#"{"response":{"groups":[{"displayName":"Gemini Models","buckets":[{"window":"weekly","remainingFraction":2},{"window":"5h"}]}]}}"#,0).is_none());
    }
    #[test]
    fn projects_only_masked_identity_and_valid_scope() {
        let raw = serde_json::json!({"user":{"email":"alice@example.com","scopeTag":"a".repeat(64)}});
        let identity = project_identity(&raw);
        assert_eq!(identity.account_id.as_deref(), Some("ag:aaaaaaaaaaaaaaaa"));
        assert_eq!(identity.masked_email.as_deref(), Some("a***@example.com"));
        assert!(identity.digest.is_some());
        let raw = serde_json::json!({"email":"alice@example.com","scopeTag":"unverified"});
        assert!(project_identity(&raw).account_id.is_none());
    }

    #[test]
    fn silent_until_due_except_for_new_replies_and_manual_refresh() {
        let mut c = Collector::default();
        let t = Instant::now();
        let ok = |_| Some(Change::Snapshot(String::new(), vec![]));
        let no_ui = |_: &mut Monitor, _| panic!("unexpected UI access");
        assert!(matches!(c.poll(t, 0, ok, no_ui), Change::Snapshot(..)));
        assert_eq!(c.wake(t), t + PERIOD);
        assert!(matches!(
            c.poll(t + Duration::from_secs(59), 0, |_| panic!(), no_ui),
            Change::None
        ));
        assert!(matches!(
            c.poll(t + PERIOD, 0, ok, no_ui),
            Change::Snapshot(..)
        ));
        assert!(c.reply("chat".into(), 1));
        assert!(matches!(
            c.poll(t + PERIOD, 0, ok, no_ui),
            Change::Snapshot(..)
        ));
        assert!(!c.reply("chat".into(), 1));
        assert!(c.reply("chat".into(), 2));
        let extra = t + PERIOD + Duration::from_secs(20);
        assert!(matches!(c.poll(extra, 0, ok, no_ui), Change::Snapshot(..)));
        assert_eq!(c.wake(extra), t + PERIOD + PERIOD);
        c.request_usage();
        assert!(matches!(
            c.poll(extra, 0, |_| None, |_, _| Change::None),
            Change::CachedOnly
        ));
        assert!(matches!(
            c.poll(extra, 0, |_| panic!(), |_, _| Change::Failed),
            Change::Failed
        ));
    }
    #[test]
    #[ignore = "requires a running official Antigravity desktop daemon"]
    fn live_loopback() {
        assert!(matches!(read(1), Some(Change::Snapshot(_, rows) | Change::AccountSnapshot { rows, .. }) if !rows.is_empty()));
    }
}
