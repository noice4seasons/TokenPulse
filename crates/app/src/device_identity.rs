use crate::config_store::{atomic_write, is_valid_device_id, PersistedState};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

// The desktop has one process per data directory. Serialize identity transitions
// with sequence reservations and config mirrors from its UI and sync threads.
pub(crate) fn identity_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poison| poison.into_inner())
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingClaim {
    #[serde(default)]
    pub first_sequence_reserved: bool,
    pub updated_at_ms: i64,
    pub group_id: String,
    pub previous_device_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeviceIdentity {
    pub device_id: String,
    pub sync_generation: u64,
    pub sync_seq: u64,
    pub updated_at_ms: i64,
    // A committed switch may still need its config mirror and retirement manifest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_claim: Option<PendingClaim>,
}

impl DeviceIdentity {
    pub fn load(path: &Path) -> Result<Option<Self>, String> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("Read {}: {e}", path.display())),
        };
        let id: Self =
            serde_json::from_slice(&bytes).map_err(|e| format!("Invalid device identity: {e}"))?;
        if !is_valid_device_id(&id.device_id) || id.sync_generation == 0 {
            return Err("Invalid device-identity.json ID or generation".into());
        }
        Ok(Some(id))
    }

    pub fn from_state(state: &PersistedState) -> Self {
        Self {
            device_id: state.device_id.clone(),
            sync_generation: state.sync_generation,
            sync_seq: state.sync_seq,
            updated_at_ms: now_ms(),
            pending_claim: None,
        }
    }

    pub fn apply(&self, state: &mut PersistedState) {
        state.device_id.clone_from(&self.device_id);
        state.sync_generation = self.sync_generation;
        state.sync_seq = self.sync_seq;
    }

    pub fn save(&mut self, path: &Path) -> Result<(), String> {
        self.updated_at_ms = now_ms();
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        atomic_write(path, &bytes).map_err(|e| format!("Write {}: {e}", path.display()))
    }
}

// RFC 2104 HMAC with SHA-256's 64-byte compression block.
pub(crate) fn machine_hint(group: &str, guid: &str) -> Option<String> {
    let normalized = guid
        .trim()
        .trim_matches(|c| c == '{' || c == '}')
        .to_ascii_lowercase();
    if normalized.len() != 36
        || !normalized.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
    {
        return None;
    }
    let key = format!("tokenpulse-machine-claim-v1:{group}");
    let mut block = [0u8; 64];
    if key.len() > block.len() {
        block[..32].copy_from_slice(&Sha256::digest(key.as_bytes()));
    } else {
        block[..key.len()].copy_from_slice(key.as_bytes());
    }
    let inner = Sha256::new()
        .chain_update(block.map(|b| b ^ 0x36))
        .chain_update(normalized.as_bytes())
        .finalize();
    Some(hex::encode(
        Sha256::new()
            .chain_update(block.map(|b| b ^ 0x5c))
            .chain_update(inner)
            .finalize(),
    ))
}

#[cfg(windows)]
pub fn local_machine_hint(group: &str) -> Option<String> {
    use windows::{
        core::w,
        Win32::System::Registry::{
            RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY,
        },
    };
    let mut buf = [0u16; 128];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // RegGetValueW writes at most size bytes to the aligned UTF-16 buffer.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Cryptography"),
            w!("MachineGuid"),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
        .ok()
        .ok()?;
    }
    let end = buf.iter().position(|&ch| ch == 0)?;
    machine_hint(group, &String::from_utf16(&buf[..end]).ok()?)
}

#[cfg(not(windows))]
pub fn local_machine_hint(_: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hint_uses_normalized_guid_and_group_scoped_hmac() {
        let guid = " {12345678-1234-5678-9ABC-123456789ABC} ";
        assert_eq!(
            machine_hint("group", guid).as_deref(),
            Some("cef2c487c8fa9086c70764e8baefe156f79beff7d027dfc7d3dec7af9c50e527")
        );
        assert_eq!(
            machine_hint(&"g".repeat(48), guid).as_deref(),
            Some("4a71ee80fcf047ec758ae8d8a7b394055da286d96897ea6cc879db2d2c2bcced")
        );
        assert!(machine_hint("group", "").is_none());
    }
}
