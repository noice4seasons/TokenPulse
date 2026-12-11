use crate::assets::APP_ORIGIN;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use tokenpulse_core_domain::{
    accounts::{account_matches_provider, is_valid_account_id, is_valid_alias},
    config::AppConfig, dto::PROTOCOL_VERSION, models::ProviderId,
};
use tokenpulse_core_domain::sync::is_valid_device_id;

pub fn is_allowed_top_level_navigation(url: &str) -> bool {
    matches!(url.strip_prefix(APP_ORIGIN), Some("/" | "/index.html"))
}

#[derive(Debug, PartialEq, Eq)]
pub enum HostCommand {
    Ready,
    Refresh,
    Filter {
        provider: String,
        range: String,
        device_id: Option<String>,
        account_id: Option<String>,
    },
    UpdateConfig(AppConfig),
    ExportJson,
    ExportCsv,
    ToggleOverlay,
    PickSyncFolder,
    ConnectDrive,
    SyncNow,
    DeviceAction(DeviceAction, String),
    AccountAction(AccountAction, String),
    OpenRepository,
    CheckUpdate,
    ApplyUpdate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceAction {
    RetireDevice,
    RestoreDevice,
    ClaimDevice,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AccountAction {
    Rename(Option<String>),
    Archive,
    Restore,
    Delete,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountTarget {
    account_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountRename {
    account_id: String,
    alias: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeviceTarget {
    device_id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecurityRejectReason {
    UntrustedSource,
    PayloadTooLarge,
    RateLimited,
    InvalidEnvelope,
    UnsupportedVersion,
    UnknownCommand,
    InvalidPayload,
    InvalidProvider,
    InvalidRange,
}

#[derive(Default, Debug)]
pub struct MessageRateLimiter {
    arrivals: VecDeque<Instant>,
}

impl MessageRateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    fn admit(&mut self, now: Instant) -> bool {
        while self
            .arrivals
            .front()
            .is_some_and(|first| now.saturating_duration_since(*first) >= Duration::from_secs(1))
        {
            self.arrivals.pop_front();
        }
        if self.arrivals.len() >= 30 {
            return false;
        }
        self.arrivals.push_back(now);
        true
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<T> {
    protocol_version: u32,
    command: String,
    payload: Option<T>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    provider: String,
    range: String,
    #[serde(default)]
    device_id: Option<String>,
    #[serde(default)]
    account_id: Option<String>,
}

pub fn validate_incoming_message(
    source_uri: &str,
    raw_json: &str,
    limiter: &mut MessageRateLimiter,
    now: Instant,
) -> Result<HostCommand, SecurityRejectReason> {
    use SecurityRejectReason::*;
    if !is_allowed_top_level_navigation(source_uri) {
        return Err(UntrustedSource);
    }
    if raw_json.len() > 16 * 1024 {
        return Err(PayloadTooLarge);
    }
    // Charge malformed attempts too, before allocating or decoding their payload.
    if !limiter.admit(now) {
        return Err(RateLimited);
    }
    if !raw_json.trim_start().starts_with('{') {
        return Err(InvalidEnvelope);
    }
    let msg: Envelope<Value> = serde_json::from_str(raw_json).map_err(|_| InvalidEnvelope)?;
    if msg.protocol_version != PROTOCOL_VERSION {
        return Err(UnsupportedVersion);
    }

    // Deserialize typed payloads directly from the original bytes. Going through
    // a JSON map would silently overwrite duplicate config and filter fields.
    match msg.command.as_str() {
        "filter" => {
            let Filter {
                provider,
                range,
                device_id,
                account_id,
            } = payload::<Filter>(raw_json, msg.payload.as_ref())?;
            if !matches!(provider.as_str(), "all" | "codex" | "antigravity") {
                return Err(InvalidProvider);
            }
            if !matches!(range.as_str(), "today" | "7d" | "30d") {
                return Err(InvalidRange);
            }
            let device_id = match device_id.as_deref() {
                None | Some("") | Some("all") => None,
                Some("local") => Some("local".to_owned()),
                Some(id) if is_valid_device_id(id) => Some(id.to_owned()),
                _ => return Err(InvalidPayload),
            };
            if account_id.as_deref().is_some_and(|id| {
                !is_valid_account_id(id) || match provider.as_str() {
                    "codex" => !account_matches_provider(id, ProviderId::Codex),
                    "antigravity" => !account_matches_provider(id, ProviderId::Antigravity),
                    _ => false,
                }
            }) {
                return Err(InvalidPayload);
            }
            Ok(HostCommand::Filter { provider, range, device_id, account_id })
        }
        "update_config" => Ok(HostCommand::UpdateConfig(
            payload::<AppConfig>(raw_json, msg.payload.as_ref())?.sanitized(),
        )),
        "retire_device" => device_command(DeviceAction::RetireDevice, raw_json, &msg),
        "restore_device" => device_command(DeviceAction::RestoreDevice, raw_json, &msg),
        "claim_device" => device_command(DeviceAction::ClaimDevice, raw_json, &msg),
        "rename_account" => {
            let AccountRename { account_id, alias } = payload(raw_json, msg.payload.as_ref())?;
            if !is_valid_account_id(&account_id) || (!alias.is_empty() && !is_valid_alias(&alias)) {
                return Err(InvalidPayload);
            }
            Ok(HostCommand::AccountAction(AccountAction::Rename((!alias.is_empty()).then_some(alias)), account_id))
        }
        "archive_account" | "restore_account" | "delete_account" => {
            let AccountTarget { account_id } = payload(raw_json, msg.payload.as_ref())?;
            if !is_valid_account_id(&account_id) {
                return Err(InvalidPayload);
            }
            let action = match msg.command.as_str() {
                "archive_account" => AccountAction::Archive,
                "restore_account" => AccountAction::Restore,
                _ => AccountAction::Delete,
            };
            Ok(HostCommand::AccountAction(action, account_id))
        }
        name => {
            let command = match name {
                "ready" => HostCommand::Ready,
                "refresh" => HostCommand::Refresh,
                "export_json" => HostCommand::ExportJson,
                "export_csv" => HostCommand::ExportCsv,
                "toggle_overlay" => HostCommand::ToggleOverlay,
                "pick_sync_folder" => HostCommand::PickSyncFolder,
                "connect_drive" => HostCommand::ConnectDrive,
                "sync_now" => HostCommand::SyncNow,
                "open_repository" => HostCommand::OpenRepository,
                "check_update" => HostCommand::CheckUpdate,
                "apply_update" => HostCommand::ApplyUpdate,
                _ => return Err(UnknownCommand),
            };
            if msg.payload.is_some() {
                return Err(InvalidPayload);
            }
            Ok(command)
        }
    }
}

fn device_command(
    action: DeviceAction,
    raw: &str,
    msg: &Envelope<Value>,
) -> Result<HostCommand, SecurityRejectReason> {
    let target = payload::<DeviceTarget>(raw, msg.payload.as_ref())?;
    if !is_valid_device_id(&target.device_id) {
        return Err(SecurityRejectReason::InvalidPayload);
    }
    Ok(HostCommand::DeviceAction(action, target.device_id))
}

fn payload<T: serde::de::DeserializeOwned>(
    raw: &str,
    value: Option<&Value>,
) -> Result<T, SecurityRejectReason> {
    // Serde structs can also accept positional arrays. The JS contract uses
    // named properties, including both nested provider configurations.
    let fields = value
        .and_then(Value::as_object)
        .ok_or(SecurityRejectReason::InvalidPayload)?;
    if fields.values().any(Value::is_array) {
        return Err(SecurityRejectReason::InvalidPayload);
    }
    serde_json::from_str::<Envelope<T>>(raw)
        .ok()
        .and_then(|m| m.payload)
        .ok_or(SecurityRejectReason::InvalidPayload)
}
