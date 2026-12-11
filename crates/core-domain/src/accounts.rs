use crate::{
    dto::{CreditCardDto, QuotaBarDto},
    models::ProviderId,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountProfile {
    pub account_id: String,
    pub provider: ProviderId,
    pub short_id: String,
    pub masked_identity: Option<String>,
    pub alias: Option<String>,
    pub plan_type: Option<String>,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
    pub is_active: bool,
    pub archived: bool,
    pub alias_updated_at_ms: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub archived_updated_at_ms: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub deleted_at_ms: i64,
}

fn is_zero(value: &i64) -> bool {
    *value == 0
}

impl AccountProfile {
    pub fn observed(
        account_id: String,
        masked_identity: Option<String>,
        plan_type: Option<String>,
        at: i64,
    ) -> Option<Self> {
        let (provider, hash) = account_parts(&account_id)?;
        let profile = Self {
            short_id: format!("#{}", &hash[..8]),
            account_id,
            provider,
            masked_identity,
            alias: None,
            plan_type: plan_type.filter(|plan| is_valid_plan(plan)),
            first_seen_ms: at,
            last_seen_ms: at,
            is_active: true,
            archived: false,
            alias_updated_at_ms: 0,
            archived_updated_at_ms: 0,
            deleted_at_ms: 0,
        };
        profile.validate().ok()?;
        Some(profile)
    }

    pub fn display_label(&self) -> &str {
        self.alias.as_deref().or(self.masked_identity.as_deref()).unwrap_or(&self.short_id)
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        let (provider, hash) = account_parts(&self.account_id).ok_or("invalid account ID")?;
        if provider != self.provider || self.short_id.strip_prefix('#') != Some(&hash[..8]) {
            return Err("invalid account fingerprint");
        }
        if self.masked_identity.as_deref().is_some_and(|s| !is_masked_identity(s))
            || self.alias.as_deref().is_some_and(|s| !is_valid_alias(s))
            || self.plan_type.as_deref().is_some_and(|s| !is_valid_plan(s))
        {
            return Err("invalid account metadata");
        }
        if self.first_seen_ms < 0 || self.last_seen_ms < self.first_seen_ms
            || self.alias_updated_at_ms < 0 || self.archived_updated_at_ms < 0
            || self.deleted_at_ms < 0 || (self.deleted_at_ms > 0 && self.is_active)
        {
            return Err("invalid account state");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccountSummaryDto {
    pub account_id: String,
    pub provider: ProviderId,
    pub short_id: String,
    pub masked_identity: Option<String>,
    pub alias: Option<String>,
    pub display_label: String,
    pub plan_type: Option<String>,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
    pub is_active: bool,
    pub archived: bool,
    pub alias_updated_at_ms: i64,
    pub quotas: Vec<QuotaBarDto>,
    pub credits: Option<CreditCardDto>,
    pub range_tokens: u64,
    pub range_requests: u64,
    pub range_cost_micro_usd: i64,
    pub source_device_name: Option<String>,
}

fn lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn account_parts(id: &str) -> Option<(ProviderId, &str)> {
    let (prefix, hash) = id.split_once(':')?;
    let provider = match prefix {
        "codex" => ProviderId::Codex,
        "ag" => ProviderId::Antigravity,
        _ => return None,
    };
    lower_hex(hash, 16).then_some((provider, hash))
}

pub fn is_valid_account_id(id: &str) -> bool {
    account_parts(id).is_some()
}

pub fn account_matches_provider(id: &str, provider: ProviderId) -> bool {
    account_parts(id).is_some_and(|(actual, _)| actual == provider)
}

pub fn account_scope(id: &str) -> Option<String> {
    let (provider, _) = account_parts(id)?;
    let prefix = match provider {
        ProviderId::Codex => "codex",
        ProviderId::Antigravity => "ag",
    };
    Some(format!("{prefix}:acct:{id}"))
}

pub fn account_from_scope(scope: &str) -> Option<&str> {
    let (prefix, value) = scope.split_once(":acct:")?;
    let id = if prefix == "ag" { value.strip_suffix("/desktop").unwrap_or(value) } else { value };
    (is_valid_account_id(id) && id.starts_with(prefix) && id.as_bytes().get(prefix.len()) == Some(&b':'))
        .then_some(id)
}

/// The collector supplies the workspace's SHA-256 implementation.
pub fn derive_codex_account_id(raw_id: &str, sha256: impl FnOnce(&[u8]) -> [u8; 32]) -> Option<String> {
    let raw_id = raw_id.trim();
    if raw_id.is_empty() {
        return None;
    }
    let digest = sha256(format!("codex-acct:{raw_id}").as_bytes());
    let mut id = String::from("codex:");
    use std::fmt::Write;
    for byte in &digest[..8] {
        write!(id, "{byte:02x}").ok()?;
    }
    Some(id)
}

pub fn derive_ag_account_id(scope_tag: &str) -> Option<String> {
    (scope_tag.len() == 64 && scope_tag.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| format!("ag:{}", scope_tag[..16].to_ascii_lowercase()))
}

fn valid_domain(domain: &str) -> bool {
    domain.len() <= 253 && domain.split('.').all(|label| {
        !label.is_empty() && label.len() <= 63 && !label.starts_with('-') && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

pub fn mask_email(email: &str) -> Option<String> {
    let (local, domain) = email.trim().split_once('@')?;
    if !valid_domain(domain) || local.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let initial = local.chars().next().filter(|c| c.is_alphanumeric())?;
    Some(format!("{initial}***@{}", domain.to_ascii_lowercase()))
}

pub fn mask_account_id(id: &str) -> Option<String> {
    let id = id.trim();
    if id.len() < 5 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        return None;
    }
    let prefix = ["acct_", "account_", "user_"].into_iter()
        .find(|p| id.starts_with(*p)).unwrap_or("acct_");
    if id.starts_with(prefix) && id.len() <= prefix.len() + 4 {
        return None;
    }
    Some(format!("{prefix}***{}", &id[id.len() - 4..]))
}

fn is_masked_identity(s: &str) -> bool {
    if let Some((initial, domain)) = s.split_once("***@") {
        return initial.chars().count() == 1 && initial.chars().all(char::is_alphanumeric)
            && valid_domain(domain);
    }
    ["acct_***", "account_***", "user_***"].into_iter().any(|prefix| {
        s.strip_prefix(prefix).is_some_and(|suffix| {
            suffix.len() == 4 && suffix.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
    })
}

pub fn is_valid_plan(plan: &str) -> bool {
    !plan.is_empty() && plan.len() <= 48 && plan.trim() == plan
        && plan.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_'))
}

pub fn is_valid_alias(alias: &str) -> bool {
    !alias.is_empty() && alias.trim() == alias && alias.chars().count() <= 48
        && !alias.contains("..")
        && alias.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '·' | '(' | ')' | '（' | '）'))
        && !alias.split_whitespace().any(|word| {
            let word = word.to_ascii_lowercase();
            ["acct_", "acct-", "account_", "account-", "user_", "user-"].iter().any(|p| word.contains(*p))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_and_derives_without_copying_private_identity() {
        assert_eq!(mask_email("alice@EXAMPLE.com").as_deref(), Some("a***@example.com"));
        assert_eq!(mask_account_id("acct_abcdef1234").as_deref(), Some("acct_***1234"));
        assert_eq!(mask_email("alice@bad@example.com"), None);
        assert_eq!(mask_account_id("1234"), None);
        let id = derive_codex_account_id("acct_private", |input| {
            assert_eq!(input, b"codex-acct:acct_private");
            [0xab; 32]
        }).unwrap();
        assert_eq!(id, "codex:abababababababab");
        assert_eq!(account_from_scope(&account_scope(&id).unwrap()), Some(id.as_str()));
        assert_eq!(derive_ag_account_id(&"A".repeat(64)).as_deref(), Some("ag:aaaaaaaaaaaaaaaa"));
        assert!(derive_ag_account_id(&"g".repeat(64)).is_none());
    }

    #[test]
    fn rejects_unmasked_and_unsafe_metadata() {
        let mut profile = AccountProfile::observed("ag:0123456789abcdef".into(), None, None, 1).unwrap();
        assert_eq!(profile.display_label(), "#01234567");
        profile.masked_identity = Some("private@example.com".into());
        assert!(profile.validate().is_err());
        assert!(is_valid_alias("主号 Pro"));
        for alias in ["a@b.com", "acct_123456", "<script>", "a\u{202e}b", &"a".repeat(49)] {
            assert!(!is_valid_alias(alias));
        }
    }
}
