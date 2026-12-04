use serde::Deserialize;
use std::{collections::BTreeMap, env, io::{self, Read}, path::{Path, PathBuf}};
use tokenpulse_core_domain::{models::ProviderId, quota::*};

pub const SCOPE: &str = "antigravity:statusline";

#[derive(Debug, Clone, PartialEq)]
pub struct AntigravityContextSnapshot {
    pub observed_at_ms: i64,
    pub used_tokens: u64,
    pub capacity_tokens: u64,
    pub cached_tokens: u64,
    pub active_tokens: u64,
    pub estimated: bool,
    pub model_label: Option<String>,
}

#[derive(Debug)]
pub struct StatusLineSnapshot {
    pub quotas: Vec<QuotaObservation>,
    pub credit: Option<CreditObservation>,
    pub context: Option<AntigravityContextSnapshot>,
}

#[derive(Deserialize)]
struct RawSnapshot {
    timestamp_ms: Option<i64>,
    plan_tier: Option<String>,
    model: Option<Model>,
    quota: Option<BTreeMap<String, RawStatusLineQuota>>,
    context_window: Option<RawContextWindow>,
}
#[derive(Deserialize)]
struct Model {
    id: Option<String>,
    display_name: Option<String>,
}
#[derive(Deserialize)]
struct RawStatusLineQuota {
    remaining_fraction: Option<f64>,
    remaining_percentage: Option<f64>,
    used_percentage: Option<f64>,
    reset_time: Option<String>,
    reset_in_seconds: Option<u64>,
}
#[derive(Deserialize)]
struct RawContextWindow {
    context_window_size: Option<u64>,
    used_percentage: Option<f64>,
    remaining_percentage: Option<f64>,
    total_input_tokens: Option<u64>,
    total_output_tokens: Option<u64>,
    current_usage: Option<Usage>,
}
#[derive(Deserialize)]
struct Usage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
}

pub(crate) fn label(raw: &str) -> Option<String> {
    let s = raw.trim();
    (!s.is_empty() && s.len() <= 96 && s.bytes().all(|b|
        b.is_ascii_alphanumeric() || b" ._()-".contains(&b))).then(|| s.to_owned())
}

fn percent(n: Option<f64>) -> Option<f64> {
    n.filter(|v| (0.0..=100.0).contains(v))
}

impl RawContextWindow {
    fn snapshot(self, observed_at_ms: i64, model_label: Option<String>) -> Option<AntigravityContextSnapshot> {
        let capacity_tokens = self.context_window_size.filter(|n| *n > 0)?;
        let (used_tokens, cached_tokens) = if let Some(u) = self.current_usage.filter(|u|
            [u.input_tokens, u.output_tokens, u.cache_creation_input_tokens, u.cache_read_input_tokens].iter().any(Option::is_some)) {
            let cached = u.cache_read_input_tokens.unwrap_or(0);
            let used = cached.checked_add(u.input_tokens.unwrap_or(0))?
                .checked_add(u.output_tokens.unwrap_or(0))?
                .checked_add(u.cache_creation_input_tokens.unwrap_or(0))?;
            (used, cached)
        } else if let Some(p) = percent(self.used_percentage)
            .or_else(|| percent(self.remaining_percentage).map(|p| 100.0 - p)) {
            ((capacity_tokens as f64 * p / 100.0).round() as u64, 0)
        } else {
            self.total_input_tokens.or(self.total_output_tokens)?;
            (self.total_input_tokens.unwrap_or(0).checked_add(self.total_output_tokens.unwrap_or(0))?, 0)
        };
        Some(AntigravityContextSnapshot { observed_at_ms, model_label, estimated: false,
            used_tokens, capacity_tokens, cached_tokens, active_tokens: used_tokens - cached_tokens })
    }
}

fn project(raw: RawSnapshot, mtime: i64, now: i64) -> StatusLineSnapshot {
    let at = raw.timestamp_ms.unwrap_or(mtime);
    let mut quotas = Vec::new();
    for (key, q) in raw.quota.into_iter().flatten() {
        let Some(target_id) = label(&key) else { continue };
        let key = target_id.to_ascii_lowercase();
        let period_kind = if ["5h", "5_hour", "five_hour"].iter().any(|s| key.contains(s)) {
            QuotaPeriodKind::FiveHour
        } else if key.contains("week") || key.contains("7d") {
            QuotaPeriodKind::Weekly
        } else {
            QuotaPeriodKind::Unknown(None)
        };
        let target_label = if key.contains("gemini") { "Gemini Models" }
            else if key.contains("claude") || key.contains("gpt") { "Claude and GPT models" }
            else { &target_id }.to_owned();
        let Some(used) = percent(q.used_percentage)
            .or_else(|| percent(q.remaining_percentage).map(|p| 100.0 - p))
            .or_else(|| q.remaining_fraction.filter(|v| (0.0..=1.0).contains(v)).map(|p| 100.0 - p * 100.0))
        else { continue };
        let resets_at_ms = q.reset_time.as_deref().and_then(crate::scanner::timestamp)
            .or_else(|| at.checked_add(i64::try_from(q.reset_in_seconds?).ok()?.checked_mul(1000)?));
        quotas.push(QuotaObservation {
            provider: ProviderId::Antigravity, scope_id: SCOPE.into(), account_confirmed: false,
            target_id, target_label, period_kind, used_pct: Some(used), resets_at_ms,
            event_time_ms: Some(at), event_time_trusted: raw.timestamp_ms.is_some(),
            ingested_at_ms: now, source_kind: QuotaSourceKind::CachedSnapshot,
        });
    }
    let model = raw.model.and_then(|m| m.display_name.as_deref().and_then(label)
        .or_else(|| m.id.as_deref().and_then(label)));
    StatusLineSnapshot {
        quotas,
        credit: raw.plan_tier.as_deref().and_then(label).map(|plan| CreditObservation {
            provider: ProviderId::Antigravity, scope_id: SCOPE.into(), account_confirmed: false,
            event_time_ms: Some(at), ingested_at_ms: now, plan_type: Some(plan),
            state: CreditState::Unknown, service_tier: None,
        }),
        context: raw.context_window.and_then(|c| c.snapshot(at, model)),
    }
}

pub fn read_path(path: &Path, now: i64) -> io::Result<StatusLineSnapshot> {
    let (file, mtime) = crate::paths::open_statusline(path)?;
    let mut bytes = Vec::new();
    file.take(65537).read_to_end(&mut bytes)?;
    if bytes.len() > 65536 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "oversized statusLine"));
    }
    let raw = serde_json::from_slice(&bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid statusLine"))?;
    Ok(project(raw, mtime, now))
}

pub fn read(now: i64) -> io::Result<StatusLineSnapshot> {
    let path = env::var_os("TOKENPULSE_AG_STATUSLINE_PATH").map(PathBuf::from)
        .or_else(|| env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("TokenPulse/antigravity-statusline-quota.json")))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing statusLine path"))?;
    read_path(&path, now)
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn projects_only_metadata_with_stable_groups_and_resets() {
        let raw = serde_json::from_str(r#"{
            "timestamp_ms":1000,"plan_tier":"Pro","email":"private@example.com",
            "workspace":{"secret":"PRIVATE"},"cwd":"PRIVATE","conversation_title":"PRIVATE",
            "transcript_path":"PRIVATE","model":{"id":"internal","display_name":"Gemini Pro"},
            "quota":{
                "other":{"used_percentage":12,"private":"PRIVATE"},
                "gemini_5hr":{"remaining_fraction":0.75,"reset_in_seconds":60},
                "claude_week":{"remaining_percentage":40,"reset_time":"1970-01-01T01:00:03+01:00"},
                "invalid":{"remaining_fraction":4}
            },
            "context_window":{"context_window_size":1000,"current_usage":{
                "input_tokens":5,"output_tokens":2,"cache_read_input_tokens":10,"cache_creation_input_tokens":3}}
        }"#).unwrap();
        let s = project(raw, 4, 2000);
        assert_eq!(s.quotas.len(), 3);
        for (q, (period, group, used, reset)) in s.quotas.iter().zip([
            (QuotaPeriodKind::Weekly, "Claude and GPT models", 60., Some(3000)),
            (QuotaPeriodKind::FiveHour, "Gemini Models", 25., Some(61000)),
            (QuotaPeriodKind::Unknown(None), "other", 12., None),
        ]) {
            assert_eq!((q.period_kind, q.target_label.as_str(), q.used_pct, q.resets_at_ms),
                (period, group, Some(used), reset));
            assert_eq!(q.scope_id, SCOPE);
            assert!(!q.account_confirmed);
        }
        assert!(!format!("{s:?}").contains("PRIVATE"));
        let c = s.context.unwrap();
        assert_eq!((c.observed_at_ms, c.used_tokens, c.cached_tokens, c.active_tokens), (1000, 20, 10, 10));
        assert_eq!(c.model_label.as_deref(), Some("Gemini Pro"));
        assert!(!c.estimated);
        assert_eq!(s.credit.unwrap().plan_type.as_deref(), Some("Pro"));
    }

    #[test]
    fn context_percentages_totals_and_missing_values() {
        for (fields, expected) in [
            (r#""used_percentage":20"#, Some(20)),
            (r#""remaining_percentage":20"#, Some(80)),
            (r#""total_input_tokens":30,"total_output_tokens":5"#, Some(35)),
            (r#""used_percentage":101"#, None),
        ] {
            let json = format!(r#"{{"context_window":{{"context_window_size":100,{fields}}}}}"#);
            let s = project(serde_json::from_str(&json).unwrap(), 17, 44);
            assert_eq!(s.context.map(|c| (c.used_tokens, c.observed_at_ms)), expected.map(|n| (n,17)));
            assert!(s.credit.is_none() && s.quotas.is_empty());
        }
    }

    #[test]
    fn guarded_file_size_names_and_hard_links() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("quota.json");
        fs::write(&path, b"{}").unwrap();
        assert!(read_path(&path, 0).is_ok());
        fs::write(&path, vec![b' '; 65537]).unwrap();
        assert_eq!(read_path(&path, 0).unwrap_err().kind(), io::ErrorKind::InvalidData);
        fs::write(&path, b"{}").unwrap();
        fs::hard_link(&path, dir.path().join("alias")).unwrap();
        assert_eq!(read_path(&path, 0).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        for name in ["AUTH.JSON", "state.vscdb", "hub_secret.json"] {
            assert_eq!(read_path(&dir.path().join(name), 0).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        }
        for path in [Path::new("relative.json"), Path::new(r"\\server\share\quota.json")] {
            assert_eq!(read_path(path, 0).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        }
    }
}
