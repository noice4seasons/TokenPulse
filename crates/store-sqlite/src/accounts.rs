use crate::{parse_provider, provider, Result, StoreError, StoreHandle};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};
use std::collections::BTreeMap;
use tokenpulse_core_domain::{
    accounts::{account_scope, is_valid_account_id, is_valid_alias, AccountProfile},
    models::ProviderId,
};

const COLUMNS: &str = "account_id,provider,short_id,masked_identity,alias,plan_type,first_seen_ms,last_seen_ms,is_active,archived,alias_updated_at_ms,archived_updated_at_ms,deleted_at_ms";

fn read_profile(row: &Row<'_>) -> rusqlite::Result<AccountProfile> {
    Ok(AccountProfile {
        account_id: row.get(0)?,
        provider: parse_provider(&row.get::<_, String>(1)?)?,
        short_id: row.get(2)?,
        masked_identity: row.get(3)?,
        alias: row.get(4)?,
        plan_type: row.get(5)?,
        first_seen_ms: row.get(6)?,
        last_seen_ms: row.get(7)?,
        is_active: row.get(8)?,
        archived: row.get(9)?,
        alias_updated_at_ms: row.get(10)?,
        archived_updated_at_ms: row.get(11)?,
        deleted_at_ms: row.get(12)?,
    })
}

pub(crate) fn local_profiles(db: &Connection) -> Result<Vec<AccountProfile>> {
    let sql = format!("SELECT {COLUMNS} FROM ai_account ORDER BY account_id");
    let mut stmt = db.prepare_cached(&sql)?;
    let profiles = stmt.query_map([], read_profile)?.collect::<rusqlite::Result<_>>()?;
    Ok(profiles)
}

pub(crate) fn upsert_active(db: &Connection, profile: &AccountProfile) -> Result<()> {
    profile.validate().map_err(StoreError::Invalid)?;
    let active = db.query_row(
        "SELECT account_id,active_since_ms FROM ai_account WHERE provider=? AND is_active=1",
        [provider(profile.provider)], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
    ).optional()?;
    if active.as_ref().is_some_and(|(id, since)| id != &profile.account_id && *since > profile.last_seen_ms) {
        return Ok(());
    }
    db.execute(
        "UPDATE ai_account SET is_active=0 WHERE provider=?1 AND is_active=1 AND account_id<>?2",
        params![provider(profile.provider), profile.account_id],
    )?;
    db.execute(
        "INSERT INTO ai_account(account_id,provider,short_id,masked_identity,alias,plan_type,
            first_seen_ms,last_seen_ms,is_active,archived,alias_updated_at_ms,active_since_ms)
         VALUES(?1,?2,?3,?4,NULL,?5,?6,?7,1,0,0,?7)
         ON CONFLICT(account_id) DO UPDATE SET
            masked_identity=CASE WHEN excluded.last_seen_ms>=ai_account.last_seen_ms
                THEN coalesce(excluded.masked_identity,ai_account.masked_identity) ELSE ai_account.masked_identity END,
            plan_type=CASE WHEN excluded.last_seen_ms>=ai_account.last_seen_ms
                THEN coalesce(excluded.plan_type,ai_account.plan_type) ELSE ai_account.plan_type END,
            first_seen_ms=min(ai_account.first_seen_ms,excluded.first_seen_ms),
            last_seen_ms=max(ai_account.last_seen_ms,excluded.last_seen_ms),
            active_since_ms=CASE WHEN ai_account.is_active THEN ai_account.active_since_ms ELSE excluded.active_since_ms END,
            is_active=1,deleted_at_ms=0",
        params![profile.account_id, provider(profile.provider), profile.short_id, profile.masked_identity,
            profile.plan_type, profile.first_seen_ms, profile.last_seen_ms],
    )?;
    Ok(())
}

pub(crate) fn merged_profiles(
    db: &Connection,
    local_device_name: Option<&str>,
    scope: &crate::DeviceScope,
) -> Result<Vec<(AccountProfile, Option<String>)>> {
    let mut accounts = BTreeMap::new();
    if !matches!(scope, crate::DeviceScope::Remote(_)) {
        for profile in local_profiles(db)? {
            accounts.insert(profile.account_id.clone(), (profile, local_device_name.map(str::to_owned)));
        }
    }
    if *scope != crate::DeviceScope::LocalOnly {
        let remote_id = match scope {
            crate::DeviceScope::Remote(id) => Some(id.as_str()),
            _ => None,
        };
        let mut stmt = db.prepare_cached(
            "SELECT a.profile_json,p.device_name FROM remote_ai_account a JOIN active_sync_peer p
             ON a.device_id=p.device_id WHERE (?1 IS NULL OR a.device_id=?1) ORDER BY a.device_id,a.account_id",
        )?;
        let mut rows = stmt.query([remote_id])?;
        while let Some(row) = rows.next()? {
            let profile: AccountProfile = serde_json::from_str(&row.get::<_, String>(0)?)?;
            let device: String = row.get(1)?;
            let key = profile.account_id.clone();
            if let Some((current, source)) = accounts.get_mut(&key) {
                if (profile.alias_updated_at_ms, &profile.alias) > (current.alias_updated_at_ms, &current.alias) {
                    current.alias = profile.alias;
                    current.alias_updated_at_ms = profile.alias_updated_at_ms;
                }
                if (profile.archived_updated_at_ms, profile.archived) > (current.archived_updated_at_ms, current.archived) {
                    current.archived = profile.archived;
                    current.archived_updated_at_ms = profile.archived_updated_at_ms;
                }
                current.first_seen_ms = current.first_seen_ms.min(profile.first_seen_ms);
                current.deleted_at_ms = current.deleted_at_ms.max(profile.deleted_at_ms);
                if profile.last_seen_ms > current.last_seen_ms {
                    current.last_seen_ms = profile.last_seen_ms;
                    current.plan_type = profile.plan_type.or(current.plan_type.take());
                    current.masked_identity = profile.masked_identity.or(current.masked_identity.take());
                    *source = Some(device);
                } else {
                    current.plan_type = current.plan_type.take().or(profile.plan_type);
                    current.masked_identity = current.masked_identity.take().or(profile.masked_identity);
                }
                if remote_id.is_some() {
                    current.is_active |= profile.is_active;
                }
            } else {
                accounts.insert(key, (AccountProfile {
                    is_active: remote_id.is_some() && profile.is_active,
                    ..profile
                }, Some(device)));
            }
        }
    }
    Ok(accounts.into_values().collect())
}

fn editable_account(db: &Connection, id: &str) -> Result<AccountProfile> {
    let (profile, _) = merged_profiles(db, None, &crate::DeviceScope::All)?
        .into_iter()
        .find(|(p, _)| p.account_id == id && (p.deleted_at_ms == 0 || p.deleted_at_ms < p.last_seen_ms))
        .ok_or(StoreError::Invalid("unknown account"))?;
    db.execute(
        "INSERT INTO ai_account(account_id,provider,short_id,masked_identity,alias,plan_type,
            first_seen_ms,last_seen_ms,is_active,archived,alias_updated_at_ms,archived_updated_at_ms)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,0,?9,?10,?11)
         ON CONFLICT(account_id) DO NOTHING",
        params![profile.account_id,provider(profile.provider),profile.short_id,profile.masked_identity,
            profile.alias,profile.plan_type,profile.first_seen_ms,profile.last_seen_ms,profile.archived,
            profile.alias_updated_at_ms,profile.archived_updated_at_ms],
    )?;
    Ok(profile)
}

impl StoreHandle {
    pub fn upsert_active_account(&self, profile: AccountProfile) -> Result<()> {
        self.queued(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            upsert_active(&tx, &profile)?;
            tx.commit()?;
            Ok(())
        })
    }

    pub fn clear_active_account(&self, p: ProviderId) -> Result<()> {
        self.queued(move |db| {
            db.execute("UPDATE ai_account SET is_active=0 WHERE provider=? AND is_active=1", [provider(p)])?;
            Ok(())
        })
    }

    pub fn active_account(&self, p: ProviderId) -> Result<Option<(String, i64)>> {
        self.read(move |db| {
            Ok(db.query_row(
                "SELECT account_id,active_since_ms FROM ai_account WHERE provider=? AND is_active=1",
                [provider(p)], |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?)
        })
    }

    pub fn current_account_profile(
        &self, provider: ProviderId, scope: crate::DeviceScope,
    ) -> Result<Option<AccountProfile>> {
        self.read(move |db| {
            Ok(merged_profiles(db, None, &scope)?.into_iter().map(|(p, _)| p)
                .find(|p| p.provider == provider && p.is_active
                    && (p.deleted_at_ms == 0 || p.deleted_at_ms < p.last_seen_ms)))
        })
    }

    pub fn enrich_active_account_identity(&self, id: String, masked: String) -> Result<bool> {
        self.queued(move |db| {
            let profile = AccountProfile::observed(id, Some(masked), None, 0)
                .ok_or(StoreError::Invalid("invalid masked identity"))?;
            Ok(db.execute("UPDATE ai_account SET masked_identity=?2
                WHERE account_id=?1 AND is_active=1 AND masked_identity IS NOT ?2",
                params![profile.account_id,profile.masked_identity])? > 0)
        })
    }

    pub fn set_account_alias(&self, id: String, alias: Option<String>, now: i64) -> Result<()> {
        if !is_valid_account_id(&id) || alias.as_deref().is_some_and(|a| !is_valid_alias(a)) {
            return Err(StoreError::Invalid("invalid account alias"));
        }
        self.queued(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let p = editable_account(&tx, &id)?;
            tx.execute("UPDATE ai_account SET alias=?2,alias_updated_at_ms=?3 WHERE account_id=?1",
                params![id, alias, now.max(p.alias_updated_at_ms.saturating_add(1))])?;
            tx.commit()?;
            Ok(())
        })
    }

    pub fn set_account_archived(&self, id: String, archived: bool, now: i64) -> Result<()> {
        if !is_valid_account_id(&id) {
            return Err(StoreError::Invalid("invalid account ID"));
        }
        self.queued(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let p = editable_account(&tx, &id)?;
            tx.execute("UPDATE ai_account SET archived=?2,archived_updated_at_ms=?3 WHERE account_id=?1",
                params![id, archived, now.max(p.archived_updated_at_ms.saturating_add(1))])?;
            tx.commit()?;
            Ok(())
        })
    }

    pub fn delete_account(&self, id: String, now: i64) -> Result<()> {
        let scope = account_scope(&id).ok_or(StoreError::Invalid("invalid account ID"))?;
        self.queued(move |db| {
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let p = editable_account(&tx, &id)?;
            if p.is_active {
                return Err(StoreError::Invalid("switch away from the active account before deleting it"));
            }
            tx.execute(
                "UPDATE ai_account SET deleted_at_ms=?2,masked_identity=NULL,alias=NULL,plan_type=NULL,
                    alias_updated_at_ms=?3,is_active=0 WHERE account_id=?1",
                params![id,now.max(p.last_seen_ms).max(1),now.max(p.alias_updated_at_ms.saturating_add(1))],
            )?;
            tx.execute("DELETE FROM quota_observation WHERE account_id=?1", [&id])?;
            tx.execute("DELETE FROM credit_observation WHERE account_id=?1", [&id])?;
            tx.execute("DELETE FROM usage_source WHERE source_id IN (?1,?2)",
                params![scope, format!("{scope}/desktop")])?;
            tx.commit()?;
            Ok(())
        })
    }
}
