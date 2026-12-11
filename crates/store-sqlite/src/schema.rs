use crate::{Result, StoreError};
use rusqlite::Connection;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS schema_meta(key TEXT PRIMARY KEY,value TEXT NOT NULL) STRICT;
INSERT OR IGNORE INTO schema_meta VALUES ('schema_version','1'),('detail_retained_from_ms','-9223372036854775808');
CREATE TABLE IF NOT EXISTS usage_source(
 source_id TEXT PRIMARY KEY, provider TEXT NOT NULL, current_path_hash TEXT NOT NULL,
 volume_serial TEXT NOT NULL, file_index TEXT NOT NULL, creation_time_100ns INTEGER,
 generation INTEGER NOT NULL, committed_offset INTEGER NOT NULL, version_token TEXT NOT NULL,
 checkpoint_json TEXT NOT NULL, resume_state_json TEXT NOT NULL, sealed_before_ms INTEGER,
 updated_at_ms INTEGER NOT NULL,
 scan_incomplete INTEGER NOT NULL DEFAULT 0 CHECK(scan_incomplete IN (0,1))
) STRICT;
CREATE TABLE IF NOT EXISTS usage_entry(
 source_id TEXT NOT NULL REFERENCES usage_source, request_id TEXT NOT NULL,
 identity_key TEXT NOT NULL, identity_origin TEXT NOT NULL, timestamp_ms INTEGER NOT NULL,
 provider TEXT NOT NULL, raw_model TEXT NOT NULL, display_model TEXT NOT NULL,
 input_tokens INTEGER NOT NULL, non_cached_input_tokens INTEGER NOT NULL,
 cache_read_tokens INTEGER NOT NULL, cache_creation_tokens INTEGER NOT NULL,
 output_tokens INTEGER NOT NULL, reasoning_output_tokens INTEGER NOT NULL,
 cost_micro_usd INTEGER, cache_savings_micro_usd INTEGER, price_rule_id TEXT,
 pricing_precision_json TEXT NOT NULL, single_request_evidence INTEGER NOT NULL,
 PRIMARY KEY(source_id,request_id)
) STRICT;
CREATE INDEX IF NOT EXISTS entry_time ON usage_entry(timestamp_ms,provider);
CREATE TABLE IF NOT EXISTS usage_identity(
 provider TEXT NOT NULL,identity_key TEXT NOT NULL,source_id TEXT NOT NULL REFERENCES usage_source,
 request_id TEXT NOT NULL,origin_id TEXT NOT NULL,timestamp_ms INTEGER NOT NULL,
 PRIMARY KEY(provider,identity_key)
) STRICT;
CREATE INDEX IF NOT EXISTS identity_owner ON usage_identity(provider,source_id,request_id);
CREATE TABLE IF NOT EXISTS usage_bucket(
 source_id TEXT NOT NULL REFERENCES usage_source,provider TEXT NOT NULL,display_model TEXT NOT NULL,
 bucket_kind TEXT NOT NULL CHECK(bucket_kind IN ('hour','day','month')),bucket_start_ms INTEGER NOT NULL,
 request_count INTEGER NOT NULL CHECK(request_count>=0),
 input_tokens INTEGER NOT NULL CHECK(input_tokens>=0),
 non_cached_input_tokens INTEGER NOT NULL CHECK(non_cached_input_tokens>=0),
 cache_read_tokens INTEGER NOT NULL CHECK(cache_read_tokens>=0),
 cache_creation_tokens INTEGER NOT NULL CHECK(cache_creation_tokens>=0),
 output_tokens INTEGER NOT NULL CHECK(output_tokens>=0),
 reasoning_output_tokens INTEGER NOT NULL CHECK(reasoning_output_tokens>=0),
 total_tokens INTEGER NOT NULL CHECK(total_tokens>=0),
 priced_request_count INTEGER NOT NULL CHECK(priced_request_count>=0),
 unpriced_request_count INTEGER NOT NULL CHECK(unpriced_request_count>=0),
 priced_tokens INTEGER NOT NULL CHECK(priced_tokens>=0),
 cost_micro_usd INTEGER NOT NULL CHECK(cost_micro_usd>=0),
 cache_savings_micro_usd INTEGER NOT NULL CHECK(cache_savings_micro_usd>=0),
 PRIMARY KEY(source_id,provider,display_model,bucket_kind,bucket_start_ms)
) STRICT;
CREATE INDEX IF NOT EXISTS bucket_time ON usage_bucket(bucket_kind,bucket_start_ms,provider);
CREATE VIEW IF NOT EXISTS entry_metrics AS
 SELECT source_id,request_id,timestamp_ms,provider,display_model,1 AS request_count,
 input_tokens,non_cached_input_tokens,cache_read_tokens,cache_creation_tokens,
 output_tokens,reasoning_output_tokens,
 non_cached_input_tokens+cache_read_tokens+cache_creation_tokens+output_tokens AS total_tokens,
 cost_micro_usd IS NOT NULL AS priced_request_count,cost_micro_usd IS NULL AS unpriced_request_count,
 CASE WHEN cost_micro_usd IS NULL THEN 0 ELSE non_cached_input_tokens+cache_read_tokens+cache_creation_tokens+output_tokens END AS priced_tokens,
 coalesce(cost_micro_usd,0) AS cost_micro_usd, coalesce(cache_savings_micro_usd,0) AS cache_savings_micro_usd FROM usage_entry;
CREATE TABLE IF NOT EXISTS quota_observation(
 provider TEXT NOT NULL, scope_id TEXT NOT NULL,target_id TEXT NOT NULL,period_kind TEXT NOT NULL,
 effective_ms INTEGER NOT NULL,event_time_ms INTEGER,ingested_at_ms INTEGER NOT NULL,observation_json TEXT NOT NULL,
 PRIMARY KEY(provider,scope_id,target_id,period_kind,effective_ms)
) STRICT;
CREATE TABLE IF NOT EXISTS credit_observation(
 provider TEXT NOT NULL,scope_id TEXT NOT NULL,effective_ms INTEGER NOT NULL,event_time_ms INTEGER,
 ingested_at_ms INTEGER NOT NULL,plan_type TEXT,service_tier TEXT,state_json TEXT NOT NULL,
 account_confirmed INTEGER NOT NULL,PRIMARY KEY(provider,scope_id,effective_ms)
) STRICT;
CREATE TABLE IF NOT EXISTS sync_peer(
 device_id TEXT PRIMARY KEY,group_id TEXT NOT NULL,device_name TEXT NOT NULL,
 generation INTEGER NOT NULL,seq INTEGER NOT NULL,exported_at_ms INTEGER NOT NULL,
 imported_at_ms INTEGER NOT NULL,window_from_ms INTEGER NOT NULL,window_to_ms INTEGER NOT NULL,
 payload_sha256 TEXT NOT NULL,status TEXT NOT NULL,error_text TEXT
) STRICT;
CREATE TABLE IF NOT EXISTS sync_retired_device(
 group_id TEXT NOT NULL, device_id TEXT NOT NULL, retired INTEGER NOT NULL CHECK(retired IN (0,1)),
 updated_at_ms INTEGER NOT NULL, updated_by_device_id TEXT NOT NULL, reason TEXT NOT NULL,
 PRIMARY KEY(group_id,device_id)
) STRICT;
CREATE TABLE IF NOT EXISTS sync_peer_scan(
 device_id TEXT PRIMARY KEY REFERENCES sync_peer(device_id) ON DELETE CASCADE,
 same_machine INTEGER NOT NULL, orphan INTEGER NOT NULL
) STRICT;
CREATE VIEW IF NOT EXISTS active_sync_peer AS
 SELECT p.* FROM sync_peer p WHERE NOT EXISTS (
    SELECT 1 FROM sync_retired_device r WHERE r.group_id=p.group_id AND r.device_id=p.device_id AND r.retired=1
 );
CREATE TABLE IF NOT EXISTS remote_usage_bucket(
 device_id TEXT NOT NULL REFERENCES sync_peer(device_id) ON DELETE CASCADE,
 provider TEXT NOT NULL,display_model TEXT NOT NULL,bucket_start_ms INTEGER NOT NULL,
 request_count INTEGER NOT NULL CHECK(request_count>=0),
 input_tokens INTEGER NOT NULL CHECK(input_tokens>=0),
 non_cached_input_tokens INTEGER NOT NULL CHECK(non_cached_input_tokens>=0),
 cache_read_tokens INTEGER NOT NULL CHECK(cache_read_tokens>=0),
 cache_creation_tokens INTEGER NOT NULL CHECK(cache_creation_tokens>=0),
 output_tokens INTEGER NOT NULL CHECK(output_tokens>=0),
 reasoning_output_tokens INTEGER NOT NULL CHECK(reasoning_output_tokens>=0),
 total_tokens INTEGER NOT NULL CHECK(total_tokens>=0),
 priced_request_count INTEGER NOT NULL CHECK(priced_request_count>=0),
 unpriced_request_count INTEGER NOT NULL CHECK(unpriced_request_count>=0),
 priced_tokens INTEGER NOT NULL CHECK(priced_tokens>=0),
 cost_micro_usd INTEGER NOT NULL CHECK(cost_micro_usd>=0),
 cache_savings_micro_usd INTEGER NOT NULL CHECK(cache_savings_micro_usd>=0),
 PRIMARY KEY(device_id,provider,display_model,bucket_start_ms)
) STRICT;
CREATE INDEX IF NOT EXISTS remote_bucket_time ON remote_usage_bucket(bucket_start_ms,provider);
CREATE TABLE IF NOT EXISTS remote_quota_observation(
 device_id TEXT NOT NULL REFERENCES sync_peer(device_id) ON DELETE CASCADE,
 provider TEXT NOT NULL,target_id TEXT NOT NULL,period_kind TEXT NOT NULL,
 effective_ms INTEGER NOT NULL,event_time_ms INTEGER,resets_at_ms INTEGER,
 ingested_at_ms INTEGER NOT NULL,observation_json TEXT NOT NULL,
 PRIMARY KEY(device_id,provider,target_id,period_kind)
) STRICT;
CREATE TABLE IF NOT EXISTS remote_credit_observation(
 device_id TEXT NOT NULL REFERENCES sync_peer(device_id) ON DELETE CASCADE,
 provider TEXT NOT NULL,effective_ms INTEGER NOT NULL,event_time_ms INTEGER,
 ingested_at_ms INTEGER NOT NULL,plan_type TEXT,service_tier TEXT,state_json TEXT NOT NULL,
 account_confirmed INTEGER NOT NULL,
 PRIMARY KEY(device_id,provider)
) STRICT;
CREATE TABLE IF NOT EXISTS remote_cache_candidate(
 device_id TEXT NOT NULL REFERENCES sync_peer(device_id) ON DELETE CASCADE,
 provider TEXT NOT NULL,timestamp_ms INTEGER NOT NULL,
 non_cached_input_tokens INTEGER NOT NULL CHECK(non_cached_input_tokens>=0),
 cache_read_tokens INTEGER NOT NULL CHECK(cache_read_tokens>=0),
 PRIMARY KEY(device_id,provider)
) STRICT;
"#;

const MIGRATE_V3: &str = r#"
ALTER TABLE usage_source ADD COLUMN account_id TEXT NOT NULL DEFAULT '';
ALTER TABLE usage_source ADD COLUMN account_bound_from_ms INTEGER;
ALTER TABLE usage_entry ADD COLUMN account_id TEXT NOT NULL DEFAULT '';
ALTER TABLE quota_observation ADD COLUMN account_id TEXT NOT NULL DEFAULT '';
ALTER TABLE credit_observation ADD COLUMN account_id TEXT NOT NULL DEFAULT '';
DROP VIEW entry_metrics;
CREATE VIEW entry_metrics AS
 SELECT account_id,source_id,request_id,timestamp_ms,provider,display_model,1 AS request_count,
 input_tokens,non_cached_input_tokens,cache_read_tokens,cache_creation_tokens,
 output_tokens,reasoning_output_tokens,
 non_cached_input_tokens+cache_read_tokens+cache_creation_tokens+output_tokens AS total_tokens,
 cost_micro_usd IS NOT NULL AS priced_request_count,cost_micro_usd IS NULL AS unpriced_request_count,
 CASE WHEN cost_micro_usd IS NULL THEN 0 ELSE non_cached_input_tokens+cache_read_tokens+cache_creation_tokens+output_tokens END AS priced_tokens,
 coalesce(cost_micro_usd,0) AS cost_micro_usd, coalesce(cache_savings_micro_usd,0) AS cache_savings_micro_usd FROM usage_entry;
ALTER TABLE usage_bucket RENAME TO old_usage_bucket;
CREATE TABLE usage_bucket(
 source_id TEXT NOT NULL REFERENCES usage_source,provider TEXT NOT NULL,display_model TEXT NOT NULL,
 bucket_kind TEXT NOT NULL CHECK(bucket_kind IN ('hour','day','month')),bucket_start_ms INTEGER NOT NULL,
 request_count INTEGER NOT NULL CHECK(request_count>=0),
 input_tokens INTEGER NOT NULL CHECK(input_tokens>=0),
 non_cached_input_tokens INTEGER NOT NULL CHECK(non_cached_input_tokens>=0),
 cache_read_tokens INTEGER NOT NULL CHECK(cache_read_tokens>=0),
 cache_creation_tokens INTEGER NOT NULL CHECK(cache_creation_tokens>=0),
 output_tokens INTEGER NOT NULL CHECK(output_tokens>=0),
 reasoning_output_tokens INTEGER NOT NULL CHECK(reasoning_output_tokens>=0),
 total_tokens INTEGER NOT NULL CHECK(total_tokens>=0),
 priced_request_count INTEGER NOT NULL CHECK(priced_request_count>=0),
 unpriced_request_count INTEGER NOT NULL CHECK(unpriced_request_count>=0),
 priced_tokens INTEGER NOT NULL CHECK(priced_tokens>=0),
 cost_micro_usd INTEGER NOT NULL CHECK(cost_micro_usd>=0),
 cache_savings_micro_usd INTEGER NOT NULL CHECK(cache_savings_micro_usd>=0),
 account_id TEXT NOT NULL DEFAULT '',
 PRIMARY KEY(source_id,provider,display_model,bucket_kind,bucket_start_ms,account_id)
) STRICT;
INSERT INTO usage_bucket SELECT old_usage_bucket.*, '' FROM old_usage_bucket;
DROP TABLE old_usage_bucket;
ALTER TABLE remote_usage_bucket RENAME TO old_remote_usage_bucket;
CREATE TABLE remote_usage_bucket(
 device_id TEXT NOT NULL REFERENCES sync_peer(device_id) ON DELETE CASCADE,
 provider TEXT NOT NULL,display_model TEXT NOT NULL,bucket_start_ms INTEGER NOT NULL,
 request_count INTEGER NOT NULL CHECK(request_count>=0),
 input_tokens INTEGER NOT NULL CHECK(input_tokens>=0),
 non_cached_input_tokens INTEGER NOT NULL CHECK(non_cached_input_tokens>=0),
 cache_read_tokens INTEGER NOT NULL CHECK(cache_read_tokens>=0),
 cache_creation_tokens INTEGER NOT NULL CHECK(cache_creation_tokens>=0),
 output_tokens INTEGER NOT NULL CHECK(output_tokens>=0),
 reasoning_output_tokens INTEGER NOT NULL CHECK(reasoning_output_tokens>=0),
 total_tokens INTEGER NOT NULL CHECK(total_tokens>=0),
 priced_request_count INTEGER NOT NULL CHECK(priced_request_count>=0),
 unpriced_request_count INTEGER NOT NULL CHECK(unpriced_request_count>=0),
 priced_tokens INTEGER NOT NULL CHECK(priced_tokens>=0),
 cost_micro_usd INTEGER NOT NULL CHECK(cost_micro_usd>=0),
 cache_savings_micro_usd INTEGER NOT NULL CHECK(cache_savings_micro_usd>=0),
 account_id TEXT NOT NULL DEFAULT '',
 PRIMARY KEY(device_id,provider,display_model,bucket_start_ms,account_id)
) STRICT;
INSERT INTO remote_usage_bucket SELECT old_remote_usage_bucket.*, '' FROM old_remote_usage_bucket;
DROP TABLE old_remote_usage_bucket;
ALTER TABLE remote_quota_observation RENAME TO old_remote_quota_observation;
CREATE TABLE remote_quota_observation(
 device_id TEXT NOT NULL REFERENCES sync_peer(device_id) ON DELETE CASCADE,
 provider TEXT NOT NULL,target_id TEXT NOT NULL,period_kind TEXT NOT NULL,
 effective_ms INTEGER NOT NULL,event_time_ms INTEGER,resets_at_ms INTEGER,
 ingested_at_ms INTEGER NOT NULL,observation_json TEXT NOT NULL,
 account_id TEXT NOT NULL DEFAULT '',
 PRIMARY KEY(device_id,provider,target_id,period_kind,account_id)
) STRICT;
INSERT INTO remote_quota_observation SELECT old_remote_quota_observation.*, '' FROM old_remote_quota_observation;
DROP TABLE old_remote_quota_observation;
ALTER TABLE remote_credit_observation RENAME TO old_remote_credit_observation;
CREATE TABLE remote_credit_observation(
 device_id TEXT NOT NULL REFERENCES sync_peer(device_id) ON DELETE CASCADE,
 provider TEXT NOT NULL,effective_ms INTEGER NOT NULL,event_time_ms INTEGER,
 ingested_at_ms INTEGER NOT NULL,plan_type TEXT,service_tier TEXT,state_json TEXT NOT NULL,
 account_confirmed INTEGER NOT NULL,
 account_id TEXT NOT NULL DEFAULT '',
 PRIMARY KEY(device_id,provider,account_id)
) STRICT;
INSERT INTO remote_credit_observation SELECT old_remote_credit_observation.*, '' FROM old_remote_credit_observation;
DROP TABLE old_remote_credit_observation;
ALTER TABLE remote_cache_candidate RENAME TO old_remote_cache_candidate;
CREATE TABLE remote_cache_candidate(
 device_id TEXT NOT NULL REFERENCES sync_peer(device_id) ON DELETE CASCADE,
 provider TEXT NOT NULL,timestamp_ms INTEGER NOT NULL,
 non_cached_input_tokens INTEGER NOT NULL CHECK(non_cached_input_tokens>=0),
 cache_read_tokens INTEGER NOT NULL CHECK(cache_read_tokens>=0),
 account_id TEXT NOT NULL DEFAULT '',
 PRIMARY KEY(device_id,provider,account_id)
) STRICT;
INSERT INTO remote_cache_candidate SELECT old_remote_cache_candidate.*, '' FROM old_remote_cache_candidate;
DROP TABLE old_remote_cache_candidate;
CREATE INDEX bucket_time ON usage_bucket(bucket_kind,bucket_start_ms,provider);
CREATE INDEX remote_bucket_time ON remote_usage_bucket(bucket_start_ms,provider);
CREATE INDEX entry_account_time ON usage_entry(account_id,timestamp_ms);
CREATE INDEX bucket_account_time ON usage_bucket(account_id,bucket_kind,bucket_start_ms);
CREATE INDEX remote_bucket_account_time ON remote_usage_bucket(account_id,bucket_start_ms);
CREATE TABLE ai_account(
 account_id TEXT PRIMARY KEY,provider TEXT NOT NULL,short_id TEXT NOT NULL,masked_identity TEXT,
 alias TEXT,plan_type TEXT,first_seen_ms INTEGER NOT NULL,last_seen_ms INTEGER NOT NULL,
 is_active INTEGER NOT NULL CHECK(is_active IN (0,1)),archived INTEGER NOT NULL CHECK(archived IN (0,1)),
 alias_updated_at_ms INTEGER NOT NULL,archived_updated_at_ms INTEGER NOT NULL DEFAULT 0,
 deleted_at_ms INTEGER NOT NULL DEFAULT 0,active_since_ms INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE UNIQUE INDEX active_account_provider ON ai_account(provider) WHERE is_active=1;
CREATE TABLE remote_ai_account(
 device_id TEXT NOT NULL REFERENCES sync_peer(device_id) ON DELETE CASCADE,
 account_id TEXT NOT NULL,profile_json TEXT NOT NULL,PRIMARY KEY(device_id,account_id)
) STRICT;
UPDATE schema_meta SET value='3' WHERE key='schema_version';
"#;

pub(crate) fn initialize(db: &mut Connection, file: bool) -> Result<()> {
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;")?;
    if file {
        let mode: String = db.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(StoreError::Invalid("WAL unavailable"));
        }
        db.execute_batch("PRAGMA synchronous=NORMAL;")?;
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch(SCHEMA)?;
    let version: String = tx.query_row(
        "SELECT value FROM schema_meta WHERE key='schema_version'",
        [],
        |r| r.get(0),
    )?;
    match version.as_str() {
        "1" | "2" => tx.execute_batch(MIGRATE_V3)?,
        "3" => (),
        _ => return Err(StoreError::Invalid("unsupported schema version")),
    }
    tx.commit()?;
    Ok(())
}
pub(crate) fn retained(db: &Connection) -> Result<i64> {
    let s: String = db.query_row(
        "SELECT value FROM schema_meta WHERE key='detail_retained_from_ms'",
        [],
        |r| r.get(0),
    )?;
    s.parse()
        .map_err(|_| StoreError::Invalid("invalid retention watermark"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v2_migration_preserves_history_and_recreates_indexes_once() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.execute_batch("
            UPDATE schema_meta SET value='2' WHERE key='schema_version';
            INSERT INTO usage_source VALUES('source','codex','hash','','',NULL,0,1,'v','{}','{}',NULL,100,0);
            INSERT INTO usage_entry VALUES('source','turn','key','local',50,'codex','gpt','GPT',
                5,3,2,0,3,0,7,0,NULL,'{}',1);
            INSERT INTO usage_bucket VALUES('source','codex','GPT','hour',0,1,5,3,2,0,3,0,8,1,0,8,7,0);
            INSERT INTO sync_peer VALUES('peer','group','Peer',1,1,100,100,0,3600000,'hash','synced',NULL);
            INSERT INTO remote_usage_bucket VALUES('peer','codex','GPT',0,1,5,3,2,0,3,0,8,1,0,8,7,0);
            INSERT INTO remote_quota_observation VALUES('peer','codex','main','Weekly',50,50,100,50,'{}');
            INSERT INTO remote_credit_observation VALUES('peer','codex',50,50,50,'plus',NULL,'\"None\"',1);
            INSERT INTO remote_cache_candidate VALUES('peer','codex',50,3,2);
        ").unwrap();
        initialize(&mut db, false).unwrap();
        initialize(&mut db, false).unwrap();
        let schema: String = db.query_row("SELECT value FROM schema_meta WHERE key='schema_version'", [], |r| r.get(0)).unwrap();
        assert_eq!(schema, "3");
        for table in ["usage_source", "usage_entry", "usage_bucket", "entry_metrics",
            "remote_usage_bucket", "remote_quota_observation", "remote_credit_observation", "remote_cache_candidate"] {
            let count: i64 = db.query_row(&format!("SELECT count(*) FROM {table} WHERE account_id=''"),
                [], |r| r.get(0)).unwrap();
            assert_eq!(count, 1, "{table}");
        }
        let metrics = db.query_row("SELECT total_tokens,cost_micro_usd FROM entry_metrics", [],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))).unwrap();
        assert_eq!(metrics, (8, 7));
        let indexes: i64 = db.query_row("SELECT count(*) FROM sqlite_schema WHERE type='index'
            AND name IN ('entry_time','identity_owner','bucket_time','remote_bucket_time','entry_account_time')",
            [], |r| r.get(0)).unwrap();
        assert_eq!(indexes, 5);
        db.execute("DELETE FROM sync_peer WHERE device_id='peer'", []).unwrap();
        let remote: i64 = db.query_row("SELECT count(*) FROM remote_usage_bucket", [], |r| r.get(0)).unwrap();
        assert_eq!(remote, 0);
    }
}
