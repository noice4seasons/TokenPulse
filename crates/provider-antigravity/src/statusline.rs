use serde::Deserialize;
use serde_json::Value;
use std::{collections::{BTreeMap, BTreeSet}, env, io::{self, Read}, path::{Path, PathBuf}};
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
    pub scope_tag: Option<String>,
    pub quotas: Vec<QuotaObservation>,
    pub credit: Option<CreditObservation>,
    pub context: Option<AntigravityContextSnapshot>,
}

#[derive(Deserialize)]
struct RawSnapshot {
    scope_tag: Option<String>,
    timestamp_ms: Option<i64>,
    plan_tier: Option<String>,
    model: Option<Model>,
    quota: Option<BTreeMap<String, Value>>,
    #[serde(default, rename = "quotaSummary")]
    quota_summary: Value,
    #[serde(default)]
    models: Value,
    context_window: Option<RawContextWindow>,
}
#[derive(Deserialize)]
struct Model {
    id: Option<String>,
    display_name: Option<String>,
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

fn remaining_used(fraction: Option<f64>) -> Option<f64> {
    fraction.filter(|v| (0.0..=1.0).contains(v)).map(|v| 100.0 - (v * 100.0).round())
}

fn group_label(raw: &str) -> Option<String> {
    let s = raw.trim();
    (!s.is_empty() && s.chars().count() <= 96 &&
        s.chars().all(|c| c.is_alphanumeric() || " ._()+&-".contains(c))).then(|| s.to_owned())
}

fn group_field(group: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| group.get(k)?.as_str().and_then(group_label))
}

fn unique(base: &str, taken: &mut BTreeSet<String>, index: usize) -> String {
    if taken.insert(base.to_owned()) { return base.to_owned(); }
    (index..).map(|i| format!("{base} ({i})"))
        .find(|candidate| taken.insert(candidate.clone())).expect("finite input")
}

// CLI statusLine has no window field. Only accept bucket IDs with examples:
// https://antigravity.google/docs/cli/statusline/ and https://agy-powerline.com/docs/payload/
// Underscored forms are from this adapter's original statusLine fixtures.
fn legacy_window(key: &str) -> Option<(&'static str, QuotaPeriodKind)> {
    use QuotaPeriodKind::{FiveHour, Weekly};
    Some(match key {
        "gemini-5h" | "gemini_5hr" | "gemini_5h" => ("gemini", FiveHour),
        "gemini-weekly" => ("gemini", Weekly),
        // quota-ui.js in antigravity-weekly-quota (3a1e4c9) checks this ID and window together.
        "gemini-argon-wtu-weekly" => ("gemini-argon", Weekly),
        "3p-5h" => ("3p", FiveHour),
        "3p-weekly" => ("3p", Weekly),
        "claude_week" => ("claude", Weekly),
        _ => return None,
    })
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

fn validated_tag(tag: Option<String>) -> Option<String> {
    tag.filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|s| s.to_ascii_lowercase())
}

fn project(raw: RawSnapshot, mtime: i64, now: i64) -> StatusLineSnapshot {
    let at = raw.timestamp_ms.unwrap_or(mtime);
    let scope_tag = validated_tag(raw.scope_tag);
    let account_confirmed = scope_tag.is_some();
    let mut quotas = Vec::new();
    let observation = |target_id, target_label, period_kind, used_pct, resets_at_ms| QuotaObservation {
        provider: ProviderId::Antigravity, scope_id: SCOPE.into(), account_confirmed,
        target_id, target_label, period_kind, used_pct, resets_at_ms,
        event_time_ms: Some(at), event_time_trusted: raw.timestamp_ms.is_some(),
        ingested_at_ms: now, source_kind: QuotaSourceKind::CachedSnapshot,
    };
    let groups: Vec<_> = raw.quota_summary["groups"].as_array().into_iter().flatten().enumerate()
        .filter_map(|(i, group)| {
            let buckets = group["buckets"].as_array()?;
            let fallback = format!("Group {}", i + 1);
            let id = group_field(group, &["groupId", "id"]);
            let name = group_field(group, &["displayName", "groupName"])
                .or_else(|| id.clone()).unwrap_or(fallback);
            Some((id.unwrap_or_else(|| format!("group-{}", i + 1)), name, buckets, group["disabled"] == true))
        }).collect();
    let mut name_counts = BTreeMap::new();
    for (_, name, _, _) in &groups { *name_counts.entry(name).or_insert(0) += 1; }
    let (mut ids, mut names) = (BTreeSet::new(), BTreeSet::new());
    for (i, (id, name, buckets, disabled)) in groups.iter().enumerate() {
        let id = unique(id, &mut ids, i + 1);
        let name = if name_counts[name] > 1 {
            format!("{name} ({id})")
        } else { name.clone() };
        let name = unique(&name, &mut names, i + 1);
        for (window, period) in [("weekly", QuotaPeriodKind::Weekly), ("5h", QuotaPeriodKind::FiveHour)] {
            let mut matching = buckets.iter().filter(|b| b["window"].as_str() == Some(window));
            let Some(bucket) = matching.next() else { continue };
            // Multiple buckets of the same kind offer no unique group balance.
            let valid = !disabled && bucket["disabled"] != true && matching.next().is_none();
            let used = valid.then(|| remaining_used(bucket["remainingFraction"].as_f64())).flatten();
            let reset = valid.then(|| bucket["resetTime"].as_str().and_then(crate::scanner::timestamp)).flatten();
            quotas.push(observation(id.clone(), name.clone(), period, used, reset));
        }
    }
    let has_summary = !quotas.is_empty();
    for (key, q) in raw.quota.into_iter().flatten() {
        if !q.is_object() { continue; }
        let Some(key) = label(&key) else { continue };
        let (id, name, period) = if let Some((id, period)) = legacy_window(&key) {
            if has_summary { continue; }
            if let Some(duplicate) = quotas.iter_mut().find(|q| q.target_id == id && q.period_kind == period) {
                duplicate.used_pct = None;
                duplicate.resets_at_ms = None;
                continue;
            }
            let name = match id {
                "gemini" => "Gemini Models", "gemini-argon" => "Gemini 4 Argon",
                "claude" => "Claude and GPT models", _ => id,
            };
            (id, name, period)
        } else { (key.as_str(), key.as_str(), QuotaPeriodKind::Unknown(None)) };
        let fraction = q["remaining_fraction"].as_f64();
        let legacy_used = || percent(q["used_percentage"].as_f64())
            .or_else(|| percent(q["remaining_percentage"].as_f64()).map(|p| 100.0 - p));
        let disabled = q["disabled"] == true;
        let used = if disabled { None } else if matches!(period, QuotaPeriodKind::Unknown(_)) {
            legacy_used().or_else(|| fraction.filter(|v| (0.0..=1.0).contains(v)).map(|v| 100.0 - v * 100.0))
        } else { remaining_used(fraction).or_else(legacy_used) };
        if used.is_none() && matches!(period, QuotaPeriodKind::Unknown(_)) { continue; }
        let resets_at_ms = (!disabled).then(|| q["reset_time"].as_str().and_then(crate::scanner::timestamp)
            .or_else(|| at.checked_add(i64::try_from(q["reset_in_seconds"].as_u64()?).ok()?.checked_mul(1000)?)))
            .flatten();
        quotas.push(observation(id.into(), name.into(), period, used, resets_at_ms));
    }
    for (id, model) in raw.models.as_object().into_iter().flatten() {
        let Some(id) = label(id) else { continue };
        let Some(info) = model["quotaInfo"].as_object() else { continue };
        let name = model["displayName"].as_str().and_then(group_label).unwrap_or_else(|| id.clone());
        let used = remaining_used(info.get("remainingFraction").and_then(Value::as_f64));
        let reset = info.get("resetTime").and_then(Value::as_str).and_then(crate::scanner::timestamp);
        quotas.push(observation(id, name, QuotaPeriodKind::Unknown(None), used, reset));
    }
    let model = raw.model.and_then(|m| m.display_name.as_deref().and_then(label)
        .or_else(|| m.id.as_deref().and_then(label)));
    StatusLineSnapshot {
        scope_tag,
        quotas,
        credit: raw.plan_tier.as_deref().and_then(label).map(|plan| CreditObservation {
            provider: ProviderId::Antigravity, scope_id: SCOPE.into(), account_confirmed,
            event_time_ms: Some(at), ingested_at_ms: now, plan_type: Some(plan),
            state: CreditState::Unknown, service_tier: None,
        }),
        context: raw.context_window.and_then(|c| c.snapshot(at, model)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotStamp {
    identity: crate::checkpoint::FileIdentity,
    modified: std::time::SystemTime,
    size: u64,
}

// Even a malformed quota section may arrive with a valid account switch.
// Do not attach raw JSON, account values, or parser excerpts to an I/O error.
#[derive(Debug)]
pub struct InvalidSnapshot {
    pub stamp: SnapshotStamp,
    pub scope_tag: Option<String>,
}
impl std::fmt::Display for InvalidSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("invalid statusLine") }
}
impl std::error::Error for InvalidSnapshot {}

pub fn read_changed(path: &Path, now: i64, previous: Option<&SnapshotStamp>)
    -> io::Result<(SnapshotStamp, Option<StatusLineSnapshot>)> {
    let (file, info) = crate::paths::open_statusline(path)?;
    let stamp = SnapshotStamp {
        identity: info.identity, size: info.size, modified: file.metadata()?.modified()?,
    };
    if previous == Some(&stamp) { return Ok((stamp, None)); }
    let mut bytes = Vec::new();
    file.take(65537).read_to_end(&mut bytes)?;
    if bytes.len() > 65536 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "oversized statusLine"));
    }
    let raw = serde_json::from_slice(&bytes).map_err(|_| {
        #[derive(Deserialize)]
        struct Scope { scope_tag: Option<String> }
        let scope_tag = serde_json::from_slice::<Scope>(&bytes).ok().and_then(|s| validated_tag(s.scope_tag));
        io::Error::new(io::ErrorKind::InvalidData, InvalidSnapshot { stamp: stamp.clone(), scope_tag })
    })?;
    Ok((stamp, Some(project(raw, info.mtime_ms, now))))
}

pub fn read_path(path: &Path, now: i64) -> io::Result<StatusLineSnapshot> {
    Ok(read_changed(path, now, None)?.1.expect("no previous snapshot"))
}

pub fn snapshot_path() -> io::Result<PathBuf> {
    env::var_os("TOKENPULSE_AG_STATUSLINE_PATH").map(PathBuf::from)
        .or_else(|| env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("TokenPulse/antigravity-statusline-quota.json")))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing statusLine path"))
}

pub fn read(now: i64) -> io::Result<StatusLineSnapshot> {
    read_path(&snapshot_path()?, now)
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn quotas(input: Value) -> Vec<QuotaObservation> {
        project(serde_json::from_value(input).unwrap(), 0, 0).quotas
    }

    #[test]
    fn summary_preserves_groups_windows_and_resets() {
        use QuotaPeriodKind::*;
        let rows = quotas(serde_json::json!({"quotaSummary":{"groups":[
            {"groupId":"g1","displayName":"Gemini","buckets":[
                {"window":"5h","remainingFraction":0.4,"resetTime":"1970-01-01T04:00:00Z"},
                {"window":"weekly","remainingFraction":0.716,"resetTime":"1970-01-01T01:00:00Z"}]},
            {"id":"g2","groupName":"Future Group","buckets":[
                {"window":"weekly","remainingFraction":0,"resetTime":"1970-01-01T00:01:00Z"},
                {"bucketId":"looks-like-5h","resetTime":"1970-01-01T00:01:02Z","remainingFraction":1}]}
        ]}, "quota":{"gemini_5hr":{"remaining_fraction":1},"gemini-flash":{"remaining_fraction":0.75}}}));
        let projected: Vec<_> = rows.iter().map(|q| (q.target_id.as_str(), q.target_label.as_str(),
            q.period_kind, q.used_pct.map(|v| 100. - v), q.resets_at_ms)).collect();
        assert_eq!(projected, [
            ("g1", "Gemini", Weekly, Some(72.), Some(3_600_000)),
            ("g1", "Gemini", FiveHour, Some(40.), Some(14_400_000)),
            ("g2", "Future Group", Weekly, Some(0.), Some(60_000)),
            ("gemini-flash", "gemini-flash", Unknown(None), Some(75.), None),
        ]);
    }

    #[test]
    fn unknown_fraction_is_not_zero_and_groups_keep_their_identity() {
        use serde_json::json;
        for invalid in [Value::Null, json!("0.5"), json!(-0.1), json!(1.1), json!(false)] {
            let rows = quotas(json!({"quotaSummary":{"groups":[
                {"displayName":"New Group","groupId":"a","buckets":[
                    {"window":"weekly","remainingFraction":0},
                    {"window":"5h","resetTime":"1970-01-01T00:01:00Z"}]},
                {"displayName":"New Group","groupId":"b","buckets":[
                    {"window":"weekly","remainingFraction":invalid,"resetTime":"invalid"}]},
                {"buckets":[{"window":"weekly","remainingFraction":1}]}
            ]}}));
            assert_eq!(rows.len(), 4);
            assert_eq!((rows[0].target_label.as_str(), rows[0].used_pct), ("New Group (a)", Some(100.)));
            assert_eq!((rows[1].used_pct, rows[1].resets_at_ms), (None, Some(60_000)));
            assert_eq!((rows[2].target_label.as_str(),rows[2].used_pct,rows[2].resets_at_ms),
                       ("New Group (b)", None, None));
            assert_eq!(rows[3].target_label, "Group 3");
        }
    }

    #[test]
    fn model_info_and_legacy_models_stay_individual() {
        let rows = quotas(serde_json::json!({
            "models":{"gemini-preview":{"displayName":"Gemini Preview","quotaInfo":{
                "remainingFraction":0.75,"resetTime":"1970-01-01T01:00:00Z"}}},
            "quota":{"gemini-weekend":{"remaining_fraction":0.9}}
        }));
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|q| q.period_kind == QuotaPeriodKind::Unknown(None)));
        assert_eq!(rows[0].target_label, "gemini-weekend");
        assert_eq!((rows[1].target_label.as_str(), rows[1].used_pct, rows[1].resets_at_ms),
                   ("Gemini Preview", Some(25.), Some(3_600_000)));
    }

    #[test]
    fn flat_cli_only_classifies_documented_or_previously_observed_ids() {
        use QuotaPeriodKind::{FiveHour, Weekly, Unknown};
        let rows = quotas(serde_json::json!({"quota":{
            "gemini-weekly":{"remaining_fraction":0.72}, "gemini-5h":{"remaining_fraction":0.4},
            "gemini-argon-wtu-weekly":{"remaining_fraction":0.1},
            "3p-weekly":{"remaining_fraction":0.2}, "3p-5h":{"remaining_fraction":0},
            "preview-5h":{"remaining_fraction":0.9}, "unmapped-weekly":{"remaining_fraction":0.8}
        }}));
        let values: Vec<_> = rows.iter().map(|r| (r.target_id.as_str(), r.period_kind, r.used_pct.unwrap().round())).collect();
        assert_eq!(values, [("3p", FiveHour, 100.), ("3p", Weekly, 80.), ("gemini", FiveHour, 60.),
            ("gemini-argon", Weekly, 90.), ("gemini", Weekly, 28.),
            ("preview-5h", Unknown(None), 10.), ("unmapped-weekly", Unknown(None), 20.)]);
        let duplicate = quotas(serde_json::json!({"quota":{
            "gemini-5h":{"remaining_fraction":0}, "gemini_5hr":{"remaining_fraction":0.8}}}));
        assert_eq!(duplicate.len(), 1);
        assert!(duplicate[0].used_pct.is_none());
    }

    #[test]
    fn summary_without_any_recognized_window_does_not_create_a_balance() {
        assert!(quotas(serde_json::json!({"quotaSummary":{"groups":[{
            "displayName":"New Plan","buckets":[{"bucketId":"weekly","window":"monthly","remainingFraction":0.5,
            "resetTime":"1970-01-01T01:00:00Z"}]}]}})).is_empty());
    }

    #[test]
    fn colliding_summary_labels_and_ids_cannot_join_groups() {
        use serde_json::json;
        let group = |id, name| json!({"id":id,"displayName":name,"buckets":[{"window":"weekly","remainingFraction":0.5}]});
        let rows = quotas(json!({"quotaSummary":{"groups":[
            group("alpha", "Pool"),group("beta", "Pool"),group("beta", "Pool (alpha)")
        ]}}));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows.iter().map(|q| &q.target_id).collect::<BTreeSet<_>>().len(), 3);
        assert_eq!(rows.iter().map(|q| &q.target_label).collect::<BTreeSet<_>>().len(), 3);
    }

    #[cfg(windows)]
    fn bridge(dir: &Path, input: Value) -> StatusLineSnapshot {
        use std::{io::Write, process::{Command, Stdio}};
        let bridge = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/antigravity-statusline-bridge.ps1");
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(bridge)
            .env("LOCALAPPDATA", dir).stdin(Stdio::piped()).stdout(Stdio::piped())
            .spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.to_string().as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        assert!(!String::from_utf8_lossy(&output.stdout).contains("PRIVATE"));
        let path = dir.join("TokenPulse/antigravity-statusline-quota.json");
        assert!(!fs::read_to_string(&path).unwrap().contains("PRIVATE"));
        read_path(&path, 0).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn bridge_projects_only_quota_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let input = serde_json::json!({"email":"PRIVATE","quotaSummary":{"groups":[{
            "displayName":"实验 + Gemini & GPT","groupId":"sample","unused":"PRIVATE","buckets":[
                {"window":"weekly","remainingFraction":0,"resetTime":"1970-01-01T09:00:00+08:00","note":"PRIVATE"},
                {"bucketId":"PRIVATE","remainingFraction":0.82},{"window":"5h","remainingFraction":"broken"}]}]},
            "models":{"test-model":{"displayName":"Test Model","unused":"PRIVATE","quotaInfo":{"remainingFraction":0.75}}}});
        let rows = bridge(dir.path(), input).quotas;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].target_label, "实验 + Gemini & GPT");
        assert_eq!((rows[0].used_pct, rows[0].resets_at_ms), (Some(100.), Some(3_600_000)));
        assert_eq!(rows[1].used_pct, None);
        assert_eq!((rows[2].period_kind, rows[2].used_pct), (QuotaPeriodKind::Unknown(None), Some(25.)));
    }

    #[cfg(windows)]
    #[test]
    fn bridge_tags_account_and_project_and_clears_authentication_transitions() {
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let mut input = json!({"email":"PRIVATE-A@example.invalid","cloudaicompanionProject":"PRIVATE-1",
            "plan_tier":"Pro","quota":{"gemini-weekly":{"remaining_fraction":0.9378,
            "reset_time":"2026-07-06T07:50:32Z","reset_in_seconds":560580}}});
        let a = bridge(dir.path(), input.clone());
        assert_eq!(a.quotas.len(), 1);
        assert!(a.quotas[0].account_confirmed);
        assert_eq!((a.quotas[0].period_kind, a.quotas[0].used_pct), (QuotaPeriodKind::Weekly, Some(6.)));
        let a = a.scope_tag.unwrap();
        input["quota"]["gemini-weekly"]["disabled"] = json!(true);
        let disabled = bridge(dir.path(), input.clone()).quotas;
        assert_eq!(disabled.len(), 1);
        assert_eq!((disabled[0].used_pct, disabled[0].resets_at_ms), (None, None));
        input["email"] = json!(" private-a@EXAMPLE.invalid ");
        assert_eq!(a, bridge(dir.path(), input.clone()).scope_tag.unwrap());
        input["email"] = json!("PRIVATE-B@example.invalid");
        let b = bridge(dir.path(), input.clone()).scope_tag.unwrap();
        assert_ne!(a, b);
        input["cloudaicompanionProject"] = json!("PRIVATE-2");
        assert_ne!(b, bridge(dir.path(), input.clone()).scope_tag.unwrap());
        input["agent_state"] = json!("authenticating");
        let signed_out = bridge(dir.path(), input);
        assert!(signed_out.scope_tag.is_none() && signed_out.quotas.is_empty() && signed_out.credit.is_none());
        for invalid in ["PRIVATE", &"g".repeat(64)] {
            let raw = serde_json::from_value(json!({"scope_tag":invalid})).unwrap();
            assert!(project(raw, 0, 0).scope_tag.is_none());
        }
    }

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

    #[test]
    fn unchanged_snapshot_is_skipped_and_same_size_replacement_is_read() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("quota.json");
        fs::write(&path, br#"{"quota":{"m":{"remaining_fraction":0}}}"#).unwrap();
        let (stamp, first) = read_changed(&path, 0, None).unwrap();
        assert_eq!(first.unwrap().quotas[0].used_pct, Some(100.));
        assert!(read_changed(&path, 1, Some(&stamp)).unwrap().1.is_none());
        let replacement = dir.path().join("new.json");
        let file = fs::File::create(&replacement).unwrap();
        (&file).write_all(br#"{"quota":{"m":{"remaining_fraction":1}}}"#).unwrap();
        file.set_modified(stamp.modified).unwrap();
        drop(file);
        fs::rename(replacement, &path).unwrap();
        let (stamp2, second) = read_changed(&path, 2, Some(&stamp)).unwrap();
        assert_ne!(stamp2, stamp);
        assert_eq!(second.unwrap().quotas[0].used_pct, Some(0.));
    }
}
