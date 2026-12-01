//! Windows portable updater. Dispatch the helper before regular startup/cleanup.
//! The network module supplies https_get(url, &policy) returning response bytes.
use crate::net::{https_get, FetchPolicy};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    path::{Component, Path, PathBuf, Prefix},
    process::{self, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::Duration,
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
};

pub const GITHUB_REPO_URL: &str = "https://github.com/noice4seasons/TokenPulse";
pub const GITHUB_LATEST_RELEASE_API: &str = "https://api.github.com/repos/noice4seasons/TokenPulse/releases/latest";
pub const PORTABLE_ZIP_NAME: &str = "TokenPulse-win11-x64-portable.zip";
pub const PORTABLE_SHA256_NAME: &str = "TokenPulse-win11-x64-portable.zip.sha256";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

const RELEASE_PREFIX: &str = "https://github.com/noice4seasons/TokenPulse/releases/download/";
const DOWNLOAD_HOSTS: &[&str] = &[
    "github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com",
];
const EXE_NAME: &str = "tokenpulse.exe";
const STAGE_NAME: &str = "tokenpulse.exe.new";
const MAX_EXE_BYTES: usize = 10 * 1024 * 1024;
const CREATE_NO_WINDOW: u32 = 0x08000000;
// File flags for OpenOptionsExt, to avoid requiring additional windows features.
const REPARSE_POINT: u32 = 0x400;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const DELETE_ON_CLOSE: u32 = 0x0400_0000;
const SHARE_READ_WRITE: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

pub fn parse_stable_semver(tag: &str) -> Option<SemVer> {
    fn number(s: &str) -> Option<u64> {
        if s.is_empty() || (s.len() > 1 && s.starts_with('0'))
            || !s.bytes().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        s.parse().ok()
    }
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let version = SemVer {
        major: number(parts.next()?)?,
        minor: number(parts.next()?)?,
        patch: number(parts.next()?)?,
    };
    parts.next().is_none().then_some(version)
}

pub fn parse_sha256_sidecar(text: &str, expected_filename: &str) -> Option<String> {
    let record = text.strip_suffix("\r\n").or_else(|| text.strip_suffix('\n')).unwrap_or(text);
    let (hash, name) = record.split_once([' ', '\t'])?;
    let name = name.trim_start_matches([' ', '\t']);
    let name = name.strip_prefix('*').unwrap_or(name);
    (hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit())
        && !expected_filename.is_empty() && !record.contains(['\r', '\n'])
        && name == expected_filename).then(|| hash.to_ascii_lowercase())
}

pub fn verify_pe64_header(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 64 || !bytes.starts_with(b"MZ") {
        return Err("missing DOS header".into());
    }
    let offset = u32::from_le_bytes(bytes[60..64].try_into().unwrap()) as usize;
    let header = bytes.get(offset..).filter(|h| offset >= 64 && h.len() >= 24)
        .ok_or("invalid PE header offset")?;
    let word = |pos| u16::from_le_bytes([header[pos], header[pos + 1]]);
    if !header.starts_with(b"PE\0\0") || word(4) != 0x8664 {
        return Err("expected an AMD64 PE image".into());
    }
    let sections = usize::from(word(6));
    let optional = usize::from(word(20));
    let flags = word(22);
    if !(1..=96).contains(&sections) || flags & 2 == 0 || flags & 0x2000 != 0
        || optional < 112 || header.len() < 24 + optional + sections * 40
        || word(24) != 0x020b
    {
        return Err("invalid PE32+ executable or truncated headers".into());
    }
    Ok(())
}

pub fn open_github_repository() -> Result<(), String> {
    let url: Vec<_> = OsStr::new(GITHUB_REPO_URL).encode_wide().chain(Some(0)).collect();
    let result = unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(url.as_ptr()), None, None, SW_SHOWNORMAL)
    };
    let code = result.0 as isize;
    if code <= 32 {
        return Err(format!("opening GitHub failed (ShellExecuteW {code})"));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct StagedUpdate {
    #[allow(dead_code)]
    pub version: SemVer,
    #[allow(dead_code)]
    pub tag: String,
    pub staged_exe: PathBuf,
    pub target_exe: PathBuf,
}

#[derive(Deserialize)]
struct Release {
    draft: bool,
    prerelease: bool,
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Clone)]
pub struct UpdateCandidate {
    #[allow(dead_code)]
    pub version: SemVer,
    pub tag: String,
    zip_url: String,
    sha_url: String,
}

#[derive(Debug, Clone)]
pub enum UpdateCheckOutcome {
    UpToDate {
        #[allow(dead_code)]
        current_version: String,
        latest_tag: Option<String>,
    },
    UpdateAvailable(UpdateCandidate),
}

fn select_release(bytes: &[u8], current: &SemVer) -> Result<Option<UpdateCandidate>, String> {
    let release: Release = serde_json::from_slice(bytes).map_err(|e| format!("release JSON: {e}"))?;
    let Some(version) = parse_stable_semver(&release.tag_name) else { return Ok(None) };
    if release.draft || release.prerelease || &version <= current {
        return Ok(None);
    }
    let url = |name| {
        let mut matches = release.assets.iter().filter(|a| a.name == name);
        let asset = matches.next().ok_or_else(|| format!("missing release asset {name}"))?;
        if matches.next().is_some() {
            return Err(format!("duplicate release asset {name}"));
        }
        if !asset.browser_download_url.starts_with(RELEASE_PREFIX) {
            return Err(format!("unexpected release URL for {name}"));
        }
        Ok(asset.browser_download_url.clone())
    };
    Ok(Some(UpdateCandidate {
        zip_url: url(PORTABLE_ZIP_NAME)?,
        sha_url: url(PORTABLE_SHA256_NAME)?,
        tag: release.tag_name,
        version,
    }))
}

fn io_error(e: io::Error) -> String { e.to_string() }

fn retry<T>(mut action: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for attempt in 1..=10 {
        match action() {
            Err(e) if attempt < 10 && matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                thread::sleep(Duration::from_millis(200));
            }
            result => return result,
        }
    }
    unreachable!()
}

// Retain directory handles without FILE_SHARE_DELETE while the updater uses the path.
// Windows can grant traversal and metadata lookup without granting a handle to an ancestor.
fn pin_directory(dir: &Path) -> Result<Vec<File>, String> {
    if !dir.is_absolute() {
        return Err("expected an absolute installation path".into());
    }
    let mut path = PathBuf::new();
    let mut pins = Vec::new();
    for component in dir.components() {
        match component {
            Component::Prefix(p) => {
                match p.kind() {
                    Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(_, _)
                    | Prefix::VerbatimUNC(_, _) => (),
                    _ => return Err("unsupported device namespace".into()),
                }
                path.push(component);
                continue;
            }
            Component::RootDir => path.push(component),
            Component::Normal(name) if safe_name(name) => path.push(component),
            _ => return Err("unexpected installation path component".into()),
        }
        let opened = OpenOptions::new().access_mode(0x80) // FILE_READ_ATTRIBUTES
            .share_mode(SHARE_READ_WRITE).custom_flags(OPEN_REPARSE_POINT | BACKUP_SEMANTICS)
            .open(&path);
        let meta = match opened {
            Ok(handle) => {
                let meta = handle.metadata().map_err(io_error)?;
                pins.push(handle);
                meta
            }
            Err(e) if path != dir && e.kind() == io::ErrorKind::PermissionDenied => {
                fs::symlink_metadata(&path)
                    .map_err(|e| format!("checking ancestor {}: {e}", path.display()))?
            }
            Err(e) => return Err(format!("opening installation directory {}: {e}", path.display())),
        };
        if !meta.is_dir() || meta.file_attributes() & REPARSE_POINT != 0 {
            return Err(format!("unexpected directory or reparse point: {}", path.display()));
        }
    }
    Ok(pins)
}

fn safe_name(name: &OsStr) -> bool {
    let mut last = 0;
    for c in name.encode_wide() {
        if c < 32 || matches!(c, 34 | 42 | 47 | 58 | 60 | 62 | 63 | 92 | 124) {
            return false;
        }
        last = c;
    }
    !matches!(last, 0 | 32 | 46)
}

fn regular_file(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(io_error)?;
    if !meta.is_file() || meta.file_attributes() & REPARSE_POINT != 0 {
        return Err(format!("expected an ordinary file: {}", path.display()));
    }
    Ok(())
}

fn install_lock(dir: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).share_mode(0)
        .custom_flags(DELETE_ON_CLOSE | OPEN_REPARSE_POINT)
        .open(dir.join("tokenpulse-update.lock"))
}

static SERIAL: AtomicU64 = AtomicU64::new(0);

struct TempFile(PathBuf);
impl Drop for TempFile {
    fn drop(&mut self) { let _ = fs::remove_file(&self.0); }
}

fn temporary(dir: &Path, suffix: &str) -> io::Result<(TempFile, File)> {
    loop {
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!("tokenpulse-update-{}-{serial}.{suffix}", process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((TempFile(path), file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

fn write_temp(dir: &Path, suffix: &str, bytes: &[u8]) -> Result<TempFile, String> {
    let (temp, mut file) = temporary(dir, suffix).map_err(io_error)?;
    file.write_all(bytes).and_then(|_| file.sync_all()).map_err(io_error)?;
    Ok(temp)
}

fn tar_stdout(mut cmd: Command, limit: usize) -> Result<Vec<u8>, String> {
    let mut child = cmd.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null())
        .stderr(Stdio::null()).stdout(Stdio::piped()).spawn().map_err(io_error)?;
    let mut bytes = Vec::new();
    let result = child.stdout.take().unwrap().take(limit as u64 + 1).read_to_end(&mut bytes);
    if result.is_err() || bytes.len() > limit {
        let _ = child.kill();
    }
    let status = child.wait().map_err(io_error)?;
    result.map_err(io_error)?;
    if !status.success() || bytes.len() > limit {
        return Err(format!("tar failed or exceeded its {limit}-byte output limit"));
    }
    Ok(bytes)
}

fn extract_exe(zip: &Path) -> Result<Vec<u8>, String> {
    let root = env::var_os("SystemRoot").ok_or("SystemRoot is missing")?;
    let tar = PathBuf::from(root).join(r"System32\tar.exe");
    if !tar.is_absolute() { return Err("SystemRoot must be absolute".into()); }
    let mut list = Command::new(&tar);
    list.arg("-tf").arg(zip);
    let listing = tar_stdout(list, 8192)?;
    let listing_str = std::str::from_utf8(&listing).map_err(|_| "ZIP listing is not UTF-8")?;
    let mut matched_exe: Option<&str> = None;
    for raw_line in listing_str.lines() {
        let entry = raw_line.trim_end_matches('\r');
        if entry.is_empty() {
            continue;
        }
        if entry.contains(['/', '\\']) || entry == "." || entry == ".." || entry.chars().any(|c| c.is_control()) {
            return Err(format!("ZIP contains unsafe or nested entry: {entry}"));
        }
        if entry.eq_ignore_ascii_case(EXE_NAME) {
            if matched_exe.replace(entry).is_some() {
                return Err("ZIP contains duplicate tokenpulse.exe entries".into());
            }
        }
    }
    let entry = matched_exe.ok_or("ZIP is missing root-level tokenpulse.exe")?;
    let mut extract = Command::new(tar);
    extract.arg("-xOf").arg(zip).arg(entry);
    let bytes = tar_stdout(extract, MAX_EXE_BYTES)?;
    if bytes.len() >= MAX_EXE_BYTES { return Err("executable reaches the size limit".into()); }
    verify_pe64_header(&bytes)?;
    Ok(bytes)
}

fn download(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    https_get(url, &FetchPolicy {
        allowed_hosts: DOWNLOAD_HOSTS, max_redirects: 5, max_bytes,
        timeout_ms: 30_000, user_agent: "TokenPulse", accept: None,
    }).map_err(|e| format!("release download failed: {e}"))
}

pub fn check_for_update() -> Result<UpdateCheckOutcome, String> {
    let json = https_get(GITHUB_LATEST_RELEASE_API, &FetchPolicy {
        allowed_hosts: &["api.github.com"], max_redirects: 0, max_bytes: 1024 * 1024,
        timeout_ms: 8_000, user_agent: "TokenPulse", accept: Some("application/vnd.github+json"),
    }).map_err(|e| format!("latest release request failed: {e}"))?;
    let current = parse_stable_semver(APP_VERSION).ok_or("application version is not stable SemVer")?;
    match select_release(&json, &current)? {
        Some(candidate) => Ok(UpdateCheckOutcome::UpdateAvailable(candidate)),
        None => {
            let latest_tag = serde_json::from_slice::<Release>(&json)
                .ok()
                .filter(|r| !r.draft && !r.prerelease && parse_stable_semver(&r.tag_name).is_some())
                .map(|r| r.tag_name);
            Ok(UpdateCheckOutcome::UpToDate {
                current_version: APP_VERSION.to_owned(),
                latest_tag,
            })
        }
    }
}

pub fn stage_release(release: &UpdateCandidate) -> Result<StagedUpdate, String> {
    let target_exe = env::current_exe().map_err(io_error)?;
    let dir = target_exe.parent().ok_or("missing installation directory")?;
    let _pins = pin_directory(dir)?;
    regular_file(&target_exe)?;
    // create_new both probes writability before downloading and serializes updater writes.
    let _lock = install_lock(dir).map_err(|e| format!("cannot create installation write probe: {e}"))?;
    let sidecar = download(&release.sha_url, 1024)?;
    let expected = std::str::from_utf8(&sidecar).ok()
        .and_then(|s| parse_sha256_sidecar(s, PORTABLE_ZIP_NAME)).ok_or("invalid SHA-256 sidecar")?;
    let zip = download(&release.zip_url, MAX_EXE_BYTES)?;
    if hex::encode(Sha256::digest(&zip)) != expected { return Err("ZIP SHA-256 mismatch".into()); }
    if !zip.starts_with(b"PK\x03\x04") { return Err("expected a ZIP local file header".into()); }
    let archive = write_temp(dir, "zip", &zip)?;
    let bytes = extract_exe(&archive.0)?;
    fs::remove_file(&archive.0).map_err(io_error)?;
    drop(archive);
    let staged_exe = dir.join(STAGE_NAME);
    let temp = write_temp(dir, "tmp", &bytes)?;
    retry(|| fs::rename(&temp.0, &staged_exe)).map_err(io_error)?;
    Ok(StagedUpdate { version: release.version.clone(), tag: release.tag.clone(), staged_exe, target_exe })
}

pub fn check_and_stage_update() -> Result<Option<StagedUpdate>, String> {
    match check_for_update()? {
        UpdateCheckOutcome::UpdateAvailable(candidate) => stage_release(&candidate).map(Some),
        UpdateCheckOutcome::UpToDate { .. } => Ok(None),
    }
}

fn update_paths(staged: &Path, target: &Path) -> Result<Vec<File>, String> {
    let dir = target.parent().ok_or("missing target directory")?;
    let pins = pin_directory(dir)?;
    let staged_dir = staged.parent().ok_or("missing staged directory")?;
    let _staged_pins = pin_directory(staged_dir)?;
    if fs::canonicalize(dir).map_err(io_error)? != fs::canonicalize(staged_dir).map_err(io_error)?
        || staged.file_name().and_then(OsStr::to_str).is_none_or(|s| !s.eq_ignore_ascii_case(STAGE_NAME))
        || !target.file_name().is_some_and(safe_name)
        || !target.extension().and_then(OsStr::to_str).is_some_and(|s| s.eq_ignore_ascii_case("exe"))
    {
        return Err("unexpected staged executable or target path".into());
    }
    regular_file(staged)?;
    regular_file(target)?;
    Ok(pins)
}

pub fn spawn_apply_and_restart(staged: &StagedUpdate) -> Result<(), String> {
    let _pins = update_paths(&staged.staged_exe, &staged.target_exe)?;
    let current = env::current_exe().and_then(fs::canonicalize).map_err(io_error)?;
    if fs::canonicalize(&staged.target_exe).map_err(io_error)? != current {
        return Err("update target differs from the running executable".into());
    }
    Command::new(&staged.staged_exe).arg("--apply-update").arg(process::id().to_string())
        .arg(&staged.target_exe).creation_flags(CREATE_NO_WINDOW).spawn().map_err(io_error)?;
    Ok(())
}

fn wait_for_exit(pid: u32) -> Result<(), String> {
    if pid == 0 || pid == process::id() { return Err("invalid old process ID".into()); }
    let handle = match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        Ok(h) => h,
        Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(()),
        Err(e) => return Err(format!("opening old process: {e}")),
    };
    let status = unsafe { WaitForSingleObject(handle, 15_000) };
    let failure = (status == WAIT_FAILED).then(io::Error::last_os_error);
    unsafe { CloseHandle(handle) }.map_err(|e| e.to_string())?;
    match status {
        WAIT_OBJECT_0 => Ok(()),
        WAIT_TIMEOUT => Err("old process did not exit within 15 seconds".into()),
        _ => Err(format!("waiting for old process failed: {status:?}, {failure:?}")),
    }
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

pub fn run_apply_update_helper(old_pid: u32, target_exe: &Path) -> Result<(), String> {
    wait_for_exit(old_pid)?;
    let self_exe = env::current_exe().map_err(io_error)?;
    let _pins = update_paths(&self_exe, target_exe)?;
    let parent = target_exe.parent().unwrap();
    let _lock = install_lock(parent).map_err(io_error)?;
    replace_and_restart(&self_exe, target_exe, parent)
}

fn replace_and_restart(self_exe: &Path, target_exe: &Path, parent: &Path) -> Result<(), String> {
    let old = target_exe.with_extension("exe.old");
    retry(|| remove_if_present(&old)).map_err(io_error)?;
    retry(|| fs::rename(target_exe, &old)).map_err(io_error)?;

    let install = || -> io::Result<()> {
        // Hold the freshly created destination against rename/deletion across copy and flush.
        let dest = retry(|| OpenOptions::new().write(true).create_new(true)
            .share_mode(SHARE_READ_WRITE).open(target_exe))?;
        retry(|| fs::copy(self_exe, target_exe))?;
        retry(|| dest.sync_all())?;
        drop(dest);
        retry(|| Command::new(target_exe).current_dir(parent).spawn())?;
        Ok(())
    };
    if let Err(error) = install() {
        // Windows rename replaces the partial destination in a single operation.
        retry(|| fs::rename(&old, target_exe)).map_err(|rollback|
            format!("install failed: {error}; rollback failed: {rollback}; backup: {}", old.display()))?;
        return Err(format!("install failed; original restored: {error}"));
    }
    Ok(())
}

pub fn cleanup_stale_update_artifacts() {
    let Ok(exe) = env::current_exe() else { return };
    let Some(dir) = exe.parent() else { return };
    let Ok(_pins) = pin_directory(dir) else { return };
    let Ok(_lock) = install_lock(dir) else { return };
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let lower = name.to_ascii_lowercase();
        if lower == "tokenpulse.exe.old" || lower == STAGE_NAME
            || (lower.starts_with("tokenpulse-update-") && lower.ends_with(".zip"))
        {
            let path = entry.path();
            if regular_file(&path).is_ok() { let _ = fs::remove_file(path); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stable_versions_are_strict_and_compare_numerically() {
        assert_eq!(parse_stable_semver("v0.10.2"), parse_stable_semver("0.10.2"));
        assert!(parse_stable_semver("0.10.2").unwrap() > parse_stable_semver("0.9.99").unwrap());
        assert_eq!(parse_stable_semver("18446744073709551615.0.1").unwrap().major, u64::MAX);
        for s in ["", "1", "1.2", "1.2.3.4", "1..3", "01.2.3", "1.02.3", "1.2.03",
                  "1.2.3-rc1", "1.2.3+build", "+1.2.3", " 1.2.3", "1.2.3\n", "V1.2.3",
                  "1.２.3", "18446744073709551616.0.1"] {
            assert_eq!(parse_stable_semver(s), None, "{s:?}");
        }
    }

    #[test]
    fn checksum_is_one_record_bound_to_the_exact_filename() {
        let h = "0123456789ABCDEF".repeat(4);
        for sep in ["  ", " *", "\t"] {
            assert_eq!(parse_sha256_sidecar(&format!("{h}{sep}{PORTABLE_ZIP_NAME}\r\n"),
                PORTABLE_ZIP_NAME), Some(h.to_ascii_lowercase()));
        }
        for record in [h.clone(), format!("{h}  other.zip"), format!("{h}  ../{PORTABLE_ZIP_NAME}"),
            format!("{h}  {PORTABLE_ZIP_NAME}\n{h}  {PORTABLE_ZIP_NAME}"),
            format!("{} {PORTABLE_ZIP_NAME}", &h[1..]),
            format!("{}X {PORTABLE_ZIP_NAME}", &h[1..])] {
            assert_eq!(parse_sha256_sidecar(&record, PORTABLE_ZIP_NAME), None);
        }
    }

    #[test]
    fn pe_header_requires_a_complete_x64_executable_header() {
        let mut pe = vec![0; 64 + 24 + 240 + 40];
        pe[..2].copy_from_slice(b"MZ");
        pe[60] = 64;
        pe[64..68].copy_from_slice(b"PE\0\0");
        pe[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
        pe[70] = 1;
        pe[84] = 240;
        pe[86] = 2;
        pe[88..90].copy_from_slice(&0x020bu16.to_le_bytes());
        assert!(verify_pe64_header(&pe).is_ok());
        for end in [0, 1, 63, 64, 87, 88, pe.len()-1] {
            assert!(verify_pe64_header(&pe[..end]).is_err());
        }
        for (pos, bad) in [(0, 0), (60, 2), (63, 255), (65, 0), (69, 1),
                           (70, 0), (84, 0), (86, 0), (87, 0x20), (89, 1)] {
            let mut broken = pe.clone();
            broken[pos] = bad;
            assert!(verify_pe64_header(&broken).is_err(), "offset {pos}");
        }
    }

    fn release() -> serde_json::Value {
        let asset = |name| json!({"name": name, "browser_download_url": format!("{RELEASE_PREFIX}v1.10.0/{name}")});
        json!({"draft":false, "prerelease":false, "tag_name":"v1.10.0",
               "assets":[asset(PORTABLE_ZIP_NAME),asset(PORTABLE_SHA256_NAME),asset("notes.txt")]})
    }

    fn select(value: &serde_json::Value) -> Result<Option<UpdateCandidate>, String> {
        select_release(&serde_json::to_vec(value).unwrap(), &parse_stable_semver("1.9.0").unwrap())
    }

    #[test]
    fn filters_releases_before_requiring_matching_assets() {
        let candidate = select(&release()).unwrap().unwrap();
        assert_eq!(candidate.tag, "v1.10.0");
        for (key, value) in [("draft", json!(true)), ("prerelease", json!(true)),
            ("tag_name", json!("1.9.0")), ("tag_name", json!("v1.8.99")),
            ("tag_name", json!("v1.10.0-rc.1"))] {
            let mut r = release();
            r[key] = value;
            r["assets"] = json!([]);
            assert!(select(&r).unwrap().is_none());
        }
        assert!(select(&json!({"draft": "false"})).is_err());
    }

    #[test]
    fn requires_unique_assets_and_repository_release_urls() {
        for index in [0, 1] {
            let mut r = release();
            r["assets"].as_array_mut().unwrap().remove(index);
            assert!(select(&r).is_err());
            let mut r = release();
            let duplicate = r["assets"][index].clone();
            r["assets"].as_array_mut().unwrap().push(duplicate);
            assert!(select(&r).is_err());
            let mut r = release();
            r["assets"][index]["browser_download_url"] = json!("https://github.com/other/repo/file");
            assert!(select(&r).is_err());
        }
    }

    #[test]
    fn copy_and_launch_failures_restore_the_original_bytes() {
        let dir = env::temp_dir().join(format!("tokenpulse-rollback-test-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        let target = dir.join(EXE_NAME);
        let staged = dir.join(STAGE_NAME);
        let old = target.with_extension("exe.old");
        fs::write(&target, b"original executable").unwrap();
        // Fail before copying, then fail CreateProcessW using a missing working directory.
        // A real PE avoids any system dialog for invalid executable formats.
        let missing_dir = dir.join("absent");
        for missing in [true, false] {
            if !missing {
                fs::copy(env::current_exe().unwrap(), &staged).unwrap();
            }
            fs::write(&old, b"stale backup").unwrap();
            let error = replace_and_restart(&staged, &target, &missing_dir).unwrap_err();
            assert!(error.contains("original restored"), "{error}");
            assert_eq!(fs::read(&target).unwrap(), b"original executable");
            assert!(!old.exists());
        }
        fs::remove_file(staged).unwrap();
        fs::remove_file(target).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}

