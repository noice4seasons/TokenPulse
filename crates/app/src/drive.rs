//! Jianguoyun WebDAV transport. Only validated device snapshots cross this boundary.
use crate::{
    config_store::atomic_write,
    folder_sync::{
        checked_snapshot, ensure_local_dir, snapshot_file, MAX_SNAPSHOT_BYTES, SNAPSHOT_FILENAME,
    },
};

use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tokenpulse_core_domain::sync::is_valid_device_id;
use windows::Win32::{
    Foundation::{LocalFree, HLOCAL},
    Security::Cryptography::{CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB},
};

const PERIOD: Duration = Duration::from_secs(15 * 60);
const LIMIT: usize = MAX_SNAPSHOT_BYTES as usize;
type R<T> = Result<T, String>;

fn valid_binding(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())
}
pub fn connect() -> R<Option<String>> {
    // Use the embedded, version-matched wizard. No executable or credentials in the sync folder.
    let ps = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .ok_or("Windows directory unavailable")?
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let mut child = Command::new(ps)
        .args([
            "-NoProfile",
            "-STA",
            "-Command",
            "& ([scriptblock]::Create([Console]::In.ReadToEnd()))",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x08000000)
        .spawn()
        .map_err(|_| "Cannot launch Nutstore credentials dialog")?;
    child
        .stdin
        .take()
        .ok_or("WebDAV setup pipe unavailable")?
        .write_all(include_bytes!("../../../scripts/connect-webdav.ps1"))
        .map_err(|_| "WebDAV setup failed")?;
    let out = child
        .wait_with_output()
        .map_err(|_| "WebDAV setup failed")?;
    if out.status.code() == Some(2) {
        return Ok(None);
    }
    if !out.status.success() {
        return Err("坚果云连接失败。请检查账号邮箱、第三方应用密码、网络和远端目录权限。".into());
    }
    let id = std::str::from_utf8(&out.stdout)
        .map_err(|_| "Invalid connection")?
        .trim();
    if !valid_binding(id) {
        return Err("Invalid WebDAV binding".into());
    }
    Ok(Some(id.into()))
}
fn read_grant(id: &str) -> R<String> {
    if !valid_binding(id) {
        return Err("Invalid WebDAV binding".into());
    }
    let p = crate::config_store::AppPaths::discover()?
        .data_dir
        .join(format!("webdav-{id}.bin"));
    let mut encrypted = limited_read(&p, 65536)?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: encrypted.len() as u32,
        pbData: encrypted.as_mut_ptr(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
    }
    .map_err(|_| "请重新连接坚果云 WebDAV")?;
    let bytes = unsafe { std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize) };
    let grant = std::str::from_utf8(bytes)
        .ok()
        .filter(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
        })
        .map(str::to_owned)
        .ok_or_else(|| "Invalid WebDAV authorization".to_owned());
    bytes.fill(0);
    unsafe {
        let _ = LocalFree(HLOCAL(out.pbData.cast()));
    }
    grant
}
fn limited_read(path: &Path, limit: usize) -> R<Vec<u8>> {
    let mut b = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut b))
        .map_err(|e| e.to_string())?;
    if b.len() > limit {
        return Err("File exceeds size limit".into());
    }
    Ok(b)
}
fn sha(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}
const DAV_DIR: &str = "/dav/TokenPulse-WebDAV/";
const DAV: &str = "DAV:";
type Memo = HashMap<String, (String, String)>; // Remote strong ETag and hash of verified bytes.
#[derive(Clone)]
struct Remote {
    name: String,
    etag: Option<String>,
    modified: Option<String>,
}
trait Api {
    fn list(&self, group: &str) -> R<Vec<Remote>>;
    fn get(&self, file: &Remote) -> R<Vec<u8>>;
    fn put(&self, name: &str, file: Option<&Remote>, data: &[u8]) -> R<()>;
}
struct Dav {
    auth: String,
    end: Instant,
}
impl Dav {
    fn call(
        &self,
        path: &str,
        method: &str,
        headers: &str,
        body: &[u8],
        limit: usize,
    ) -> R<Vec<u8>> {
        crate::net::webdav(
            path,
            method,
            &format!("Authorization: Basic {}\r\n{headers}", self.auth),
            body,
            limit,
            self.end,
        )
    }
}
fn safe_header(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.bytes().all(|b| (32..127).contains(&b))
}
fn parse_list(bytes: &[u8], group: &str) -> R<Vec<Remote>> {
    let doc =
        roxmltree::Document::parse(std::str::from_utf8(bytes).map_err(|_| "Invalid WebDAV XML")?)
            .map_err(|_| "Invalid WebDAV multistatus")?;
    let root = doc.root_element();
    if !root.has_tag_name((DAV, "multistatus")) {
        return Err("Invalid WebDAV listing".into());
    }
    let prefix = format!("tp1.{group}.");
    let mut list = Vec::new();
    for r in root
        .children()
        .filter(|n| n.has_tag_name((DAV, "response")))
    {
        let href = r
            .children()
            .find(|n| n.has_tag_name((DAV, "href")))
            .and_then(|n| n.text())
            .ok_or("Missing WebDAV href")?;
        let path = href
            .strip_prefix("https://dav.jianguoyun.com")
            .unwrap_or(href);
        let Some(name) = path
            .strip_prefix(DAV_DIR)
            .filter(|n| n.starts_with(&prefix))
        else {
            continue;
        };
        if !is_valid_device_id(&name[prefix.len()..]) {
            return Err("Invalid WebDAV device filename".into());
        }
        let mut etag = None;
        let mut modified = None;
        for ps in r.children().filter(|n| n.has_tag_name((DAV, "propstat"))) {
            if ps
                .children()
                .find(|n| n.has_tag_name((DAV, "status")))
                .and_then(|n| n.text())
                .and_then(|s| s.split_whitespace().nth(1))
                != Some("200")
            {
                continue;
            }
            for prop in ps
                .children()
                .filter(|n| n.has_tag_name((DAV, "prop")))
                .flat_map(|n| n.children())
            {
                if let Some(v) = prop.text().map(str::trim).filter(|v| safe_header(v)) {
                    if prop.has_tag_name((DAV, "getetag"))
                        && v.len() >= 2
                        && v.starts_with('"')
                        && v.ends_with('"')
                        && !v[1..v.len() - 1].contains('"')
                    {
                        etag = Some(v.into());
                    }
                    if prop.has_tag_name((DAV, "getlastmodified")) {
                        modified = Some(v.into());
                    }
                }
            }
        }
        list.push(Remote {
            name: name.into(),
            etag,
            modified,
        });
        if list.len() > 128 {
            return Err("Too many WebDAV device snapshots".into());
        }
    }
    Ok(list)
}
impl Api for Dav {
    fn list(&self, group: &str) -> R<Vec<Remote>> {
        let body=br#"<d:propfind xmlns:d="DAV:"><d:prop><d:getetag/><d:getlastmodified/></d:prop></d:propfind>"#;
        parse_list(
            &self.call(
                DAV_DIR,
                "PROPFIND",
                "Depth: 1\r\nContent-Type: application/xml; charset=utf-8\r\n",
                body,
                512 * 1024,
            )?,
            group,
        )
    }
    fn get(&self, f: &Remote) -> R<Vec<u8>> {
        let guard = f
            .etag
            .as_ref()
            .map(|e| format!("If-Match: {e}\r\n"))
            .unwrap_or_default();
        self.call(&format!("{DAV_DIR}{}", f.name), "GET", &guard, &[], LIMIT)
    }
    fn put(&self, name: &str, current: Option<&Remote>, bytes: &[u8]) -> R<()> {
        let guard = match current {
            None => "If-None-Match: *\r\n".into(),
            Some(f) => {
                if let Some(e) = &f.etag {
                    format!("If-Match: {e}\r\n")
                } else if let Some(t) = &f.modified {
                    format!("If-Unmodified-Since: {t}\r\n")
                } else {
                    return Err("WebDAV server omitted the file version; upload deferred".into());
                }
            }
        };
        self.call(
            &format!("{DAV_DIR}{name}"),
            "PUT",
            &format!("{guard}Content-Type: application/json\r\n"),
            bytes,
            8192,
        )
        .map(|_| ())
    }
}
fn exchange(api: &impl Api, devices: &Path, group: &str, me: &str, memo: &mut Memo) -> R<()> {
    if !is_valid_device_id(me) || !is_valid_device_id(group) || group.len() > 48 {
        return Err("Invalid sync identity".into());
    }
    let prefix = format!("tp1.{group}.");
    let list = api.list(group)?;
    let mut seen = HashSet::new();
    for f in &list {
        let id = f
            .name
            .strip_prefix(&prefix)
            .ok_or("Unexpected snapshot group")?;
        if !is_valid_device_id(id)
            || !seen.insert(id.to_ascii_lowercase())
            || (id != me && id.eq_ignore_ascii_case(me))
        {
            return Err("Conflicting device ID".into());
        }
    }
    memo.retain(|k, _| list.iter().any(|f| &f.name == k));
    let own_name = format!("{prefix}{me}");
    let own = list.iter().find(|f| f.name == own_name);
    let local_path = snapshot_file(devices, &devices.join(me).join(SNAPSHOT_FILENAME))?
        .ok_or("Local snapshot not ready")?;
    let bytes = limited_read(&local_path, LIMIT)?;
    let local = checked_snapshot(&bytes, me, group)?;
    let version = |s: &tokenpulse_core_domain::sync::DeviceSyncSnapshot| {
        (s.payload.generation, s.payload.seq)
    };
    let known = |m: &Memo, f: &Remote, hash: &str| {
        m.get(&f.name)
            .is_some_and(|(e, h)| Some(e) == f.etag.as_ref() && h == hash)
    };
    let remember = |m: &mut Memo, f: &Remote, h: String| {
        if let Some(tag) = &f.etag {
            m.insert(f.name.clone(), (tag.clone(), h));
        }
    };
    let hash = sha(&bytes);
    let mut upload = own.is_none();
    if let Some(f) = own {
        if !known(memo, f, &hash) {
            let remote = api.get(f)?;
            let old = checked_snapshot(&remote, me, group)?;
            upload = remote != bytes;
            if upload && version(&old) >= version(&local) {
                return Err("WebDAV has a newer or conflicting local-device snapshot".into());
            }
            if !upload {
                remember(memo, f, hash);
            }
        }
    }
    if upload {
        api.put(&own_name, own, &bytes)?;
        memo.remove(&own_name);
    }
    for f in list.iter().filter(|f| f.name != own_name) {
        let id = &f.name[prefix.len()..];
        let dir = ensure_local_dir(devices, &devices.join(id))?;
        let path = dir.join(SNAPSHOT_FILENAME);
        let cached = snapshot_file(devices, &path)?
            .map(|p| limited_read(&p, LIMIT))
            .transpose()?;
        if cached.as_ref().is_some_and(|b| known(memo, f, &sha(b))) {
            continue;
        }
        let data = api.get(f)?;
        let new = checked_snapshot(&data, id, group)?;
        if cached.as_deref() != Some(&data) {
            if let Some(old) = cached
                .as_deref()
                .and_then(|b| checked_snapshot(b, id, group).ok())
            {
                if version(&old) >= version(&new) {
                    return Err(
                        "WebDAV peer snapshot is older or conflicting; kept local cache".into(),
                    );
                }
            }
            atomic_write(&path, &data).map_err(|e| e.to_string())?;
        }
        remember(memo, f, sha(&data));
    }
    Ok(())
}
#[derive(Default)]
pub struct Schedule {
    pub next: Option<Instant>,
    pub retry: Option<Instant>,
    failures: u32,
}
impl Schedule {
    pub fn due(&self, now: Instant, event: bool) -> bool {
        self.retry
            .map_or_else(|| event || self.next.is_none_or(|t| now >= t), |t| now >= t)
    }
    fn finish(&mut self, now: Instant, ok: bool) {
        if ok {
            self.failures = 0;
            self.retry = None;
            self.next = Some(now + PERIOD);
        } else {
            self.failures = self.failures.saturating_add(1);
            self.retry =
                Some(now + Duration::from_secs((30u64 << self.failures.min(5) - 1).min(900)));
        }
    }
}
#[derive(Default)]
pub struct Drive {
    scope: Option<(String, PathBuf, String, String)>,
    memo: Memo,
    pub schedule: Schedule,
    pub confirmed: Option<(u64, i64)>,
    pub error: Option<String>,
}
impl Drive {
    pub fn select(&mut self, binding: &str, cache: &Path, group: &str, me: &str) {
        let scope = (
            binding.to_owned(),
            cache.to_owned(),
            group.to_owned(),
            me.to_owned(),
        );
        if self.scope.as_ref() != Some(&scope) {
            *self = Self {
                scope: Some(scope),
                ..Default::default()
            };
        }
    }
    pub fn sync(
        &mut self,
        cache: &Path,
        devices: &Path,
        group: &str,
        me: &str,
        seq: u64,
        clock: impl Fn() -> i64,
    ) {
        let end = Instant::now() + Duration::from_secs(15);
        let result = self
            .scope
            .as_ref()
            .filter(|(_, p, g, m)| p == cache && g == group && m == me)
            .ok_or_else(|| "WebDAV connection changed".to_owned())
            .and_then(|(id, ..)| read_grant(id))
            .and_then(|auth| exchange(&Dav { auth, end }, devices, group, me, &mut self.memo));
        self.schedule.finish(Instant::now(), result.is_ok());
        if result.is_ok() {
            self.confirmed = Some((seq, clock()));
        }
        self.error = result.err();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        collections::BTreeMap,
        sync::atomic::{AtomicU64, Ordering},
    };
    use tokenpulse_core_domain::sync::{DeviceSyncSnapshot, SyncSnapshotPayload};
    #[derive(Default)]
    struct Fake {
        files: RefCell<BTreeMap<String, Vec<u8>>>,
        gets: Cell<usize>,
        puts: Cell<usize>,
        fail: Cell<bool>,
        bad_ack: Cell<bool>,
    }
    impl Api for Fake {
        fn list(&self, _: &str) -> R<Vec<Remote>> {
            Ok(self
                .files
                .borrow()
                .iter()
                .map(|(n, b)| Remote {
                    modified: None,
                    name: n.clone(),
                    etag: Some(format!("\"{}\"", sha(b))),
                })
                .collect())
        }
        fn get(&self, f: &Remote) -> R<Vec<u8>> {
            self.gets.set(self.gets.get() + 1);
            Ok(self.files.borrow()[&f.name].clone())
        }
        fn put(&self, n: &str, _: Option<&Remote>, b: &[u8]) -> R<()> {
            self.puts.set(self.puts.get() + 1);
            if self.fail.get() || self.bad_ack.get() {
                return Err("not confirmed".into());
            }
            self.files.borrow_mut().insert(n.into(), b.to_vec());
            Ok(())
        }
    }
    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            static N: AtomicU64 = AtomicU64::new(0);
            let p = std::env::temp_dir().join(format!(
                "tp-drive-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
        fn stage(&self, id: &str, seq: u64) -> Vec<u8> {
            let payload = SyncSnapshotPayload {
                schema_version: 1,
                group_id: "group".into(),
                device_id: id.into(),
                device_name: id.into(),
                generation: 1,
                seq,
                exported_at_ms: 3600000,
                window_from_ms: 0,
                window_to_ms: 3600000,
                hourly_buckets: vec![],
                quotas: vec![],
                credits: vec![],
                latest_cache_candidates: vec![],
            };
            let snap = DeviceSyncSnapshot {
                payload_sha256: crate::folder_sync::payload_sha256(&payload).unwrap(),
                payload,
            };
            let bytes = serde_json::to_vec(&snap).unwrap();
            let p = self.0.join(id);
            fs::create_dir_all(&p).unwrap();
            fs::write(p.join(SNAPSHOT_FILENAME), &bytes).unwrap();
            bytes
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn nutstore_multistatus_filters_group_and_keeps_only_successful_properties() {
        let body=br#"<multistatus xmlns="DAV:">
            <response><href>/dav/TokenPulse-WebDAV/</href></response>
            <response><href>/dav/TokenPulse-WebDAV/tp1.other.home</href></response>
            <response><href>https://elsewhere.example/dav/TokenPulse-WebDAV/tp1.g.invalid</href></response>
            <response><href>https://dav.jianguoyun.com/dav/TokenPulse-WebDAV/tp1.g.home</href>
              <propstat><prop><getetag>&quot;ok&quot;</getetag></prop><status>HTTP/1.1 200 OK</status></propstat>
              <propstat><prop><getetag>&quot;invalid&quot;</getetag></prop><status>HTTP/1.1 404 Not Found</status></propstat>
            </response>
        </multistatus>"#;
        let files = parse_list(body, "g").unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "tp1.g.home");
        assert_eq!(files[0].etag.as_deref(), Some(r#""ok""#));
        for invalid in [b"<html/>".as_slice(),b"<multistatus xmlns='DAV:'><response><href>/dav/TokenPulse-WebDAV/tp1.g.bad%2Fid</href></response></multistatus>",b"truncated <xml"] {
            assert!(parse_list(invalid,"g").is_err());
        }
    }
    #[test]
    fn triggers_follow_last_success_and_back_off() {
        let t = Instant::now();
        let mut s = Schedule::default();
        assert!(s.due(t, false));
        s.finish(t, true);
        assert!(!s.due(t + PERIOD - Duration::from_secs(1), false));
        assert!(s.due(t + PERIOD, false));
        let turn = t + Duration::from_secs(20);
        assert!(s.due(turn, true));
        s.finish(turn, true);
        assert!(!s.due(t + PERIOD, false));
        s.finish(turn, false);
        assert!(!s.due(turn, true));
        assert!(s.due(turn + Duration::from_secs(30), false));
    }
    #[test]
    fn two_devices_exchange_without_reuploading_or_redownloading_unchanged_data() {
        let a = Dir::new();
        let b = Dir::new();
        let cloud = Fake::default();
        a.stage("home", 1);
        b.stage("office", 1);
        let (mut ma, mut mb) = (Memo::new(), Memo::new());
        exchange(&cloud, &a.0, "group", "home", &mut ma).unwrap();
        exchange(&cloud, &b.0, "group", "office", &mut mb).unwrap();
        exchange(&cloud, &a.0, "group", "home", &mut ma).unwrap();
        let gets = cloud.gets.get();
        exchange(&cloud, &a.0, "group", "home", &mut ma).unwrap();
        assert_eq!(gets, cloud.gets.get());
        assert_eq!(cloud.puts.get(), 2);
        a.stage("home", 2);
        exchange(&cloud, &a.0, "group", "home", &mut ma).unwrap();
        assert_eq!(cloud.puts.get(), 3);
    }
    #[test]
    fn unsuccessful_upload_remains_local() {
        let a = Dir::new();
        let cloud = Fake::default();
        let bytes = a.stage("home", 1);
        cloud.fail.set(true);
        assert!(exchange(&cloud, &a.0, "group", "home", &mut Memo::new()).is_err());
        assert_eq!(
            fs::read(a.0.join("home").join(SNAPSHOT_FILENAME)).unwrap(),
            bytes
        );
    }
    #[test]
    fn malformed_peer_cannot_replace_cached_data_or_overwrite_newer_remote() {
        let a = Dir::new();
        let cloud = Fake::default();
        a.stage("home", 2);
        exchange(&cloud, &a.0, "group", "home", &mut Memo::new()).unwrap();
        a.stage("home", 1);
        assert!(exchange(&cloud, &a.0, "group", "home", &mut Memo::new()).is_err());
        a.stage("home", 2);
        let peer = a.stage("office", 2);
        cloud
            .files
            .borrow_mut()
            .insert("tp1.group.office".into(), b"{}".to_vec());
        assert!(exchange(&cloud, &a.0, "group", "home", &mut Memo::new()).is_err());
        assert_eq!(
            fs::read(a.0.join("office").join(SNAPSHOT_FILENAME)).unwrap(),
            peer
        );
    }
    #[test]
    fn switching_scope_forgets_confirmation_and_access_token() {
        let mut d = Drive::default();
        let p = Path::new("one");
        d.select("binding", p, "g", "pc");
        d.confirmed = Some((4, 32));
        d.memo.insert("file".into(), ("etag".into(), "hash".into()));
        d.select("binding", p, "g", "pc");
        assert!(d.confirmed.is_some());
        d.select("binding", Path::new("two"), "g", "pc");
        assert!(d.confirmed.is_none() && d.memo.is_empty());
        assert!(d.schedule.due(Instant::now(), false));
    }
}
