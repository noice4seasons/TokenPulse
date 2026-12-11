use std::{
    collections::VecDeque,
    env,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use tokenpulse_core_domain::{
    models::ProviderId,
    quota::{QuotaObservation, QuotaPeriodKind, QuotaSourceKind},
};
use windows::{
    core::{Interface, PWSTR, VARIANT},
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, WPARAM},
        System::{Com::*, SystemInformation::GetTickCount, Threading::*},
        UI::{
            Accessibility::*,
            Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO, VK_RIGHT},
            WindowsAndMessaging::*,
        },
    },
};

pub const SCOPE: &str = "antigravity:desktop-usage";
const REFRESH_INTERVAL: Duration = Duration::from_secs(120);
type El = IUIAutomationElement;

fn reset_delta(text: &str) -> Option<i64> {
    let value = text.strip_prefix("Resets in ")?;
    let mut total: i64 = 0;
    let mut last = i64::MAX;
    for part in value.split_ascii_whitespace() {
        let (n, unit) = part.split_at_checked(part.len().checked_sub(1)?)?;
        let scale = match unit {
            "d" => 86400,
            "h" => 3600,
            "m" => 60,
            "s" => 1,
            _ => return None,
        };
        if scale >= last || n.is_empty() || !n.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        last = scale;
        total = total.checked_add(n.parse::<i64>().ok()?.checked_mul(scale)?)?;
    }
    (last != i64::MAX).then_some(total)?.checked_mul(1000)
}

// Only direct descendants of the named Gemini group in the actual popup reach this parser.
fn parse_group(lines: &[String], at: i64) -> Vec<QuotaObservation> {
    let period = |s: &str| match s {
        "Weekly limit" => Some(QuotaPeriodKind::Weekly),
        "5h limit" => Some(QuotaPeriodKind::FiveHour),
        _ => None,
    };
    let mut rows = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(kind) = period(line) else { continue };
        if lines.iter().filter(|s| period(s) == Some(kind)).count() != 1 {
            continue;
        }
        let parts: Vec<_> = lines[i + 1..]
            .iter()
            .take_while(|s| period(s).is_none())
            .map(String::as_str)
            .collect();
        let mut values = parts.iter().enumerate().filter_map(|(j, s)| {
            let n = s
                .strip_suffix("% left")
                .or_else(|| (parts.get(j + 1) == Some(&"% left")).then_some(*s))?;
            let n = n.trim();
            (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                .then(|| n.parse::<u8>().ok())
                .flatten()
                .filter(|n| *n <= 100)
        });
        let value = values.next().filter(|_| values.next().is_none());
        rows.push(QuotaObservation {
            provider: ProviderId::Antigravity,
            scope_id: SCOPE.into(),
            account_confirmed: false,
            target_id: "gemini".into(),
            target_label: "Gemini Models".into(),
            period_kind: kind,
            used_pct: value.map(|v| f64::from(100 - v)),
            resets_at_ms: parts
                .iter()
                .find_map(|s| reset_delta(s))
                .and_then(|d| at.checked_add(d)),
            event_time_ms: Some(at),
            event_time_trusted: true,
            ingested_at_ms: at,
            source_kind: QuotaSourceKind::CachedSnapshot,
        });
    }
    // The popup can mount period labels before it has loaded any balances.
    // An empty result keeps that intermediate state out of ReplaceQuotaSnapshot.
    if rows.iter().any(|q| q.used_pct.is_some()) {
        rows
    } else {
        Vec::new()
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Route {
    origin: String,
    project: String,
    chat: Option<String>,
}
fn hub_route(url: &str) -> Option<Route> {
    let s = url.strip_prefix("https://127.0.0.1:")?;
    let (port, rest) = s.split_once('/')?;
    if port.parse::<u16>().ok()? == 0 {
        return None;
    }
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let uuid = |s: &str| {
        s.len() == 36
            && s.bytes().enumerate().all(|(i, b)| {
                if [8, 13, 18, 23].contains(&i) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
    };
    let mut project = None;
    for part in query.split('&') {
        if part == "login=true"
            || part.starts_with("settingsOpen=true")
            || part.starts_with("settingsScreen=")
        {
            return None;
        }
        if let Some(v) = part
            .strip_prefix("project=")
            .or_else(|| part.strip_prefix("section="))
        {
            // The hub uses this literal for standalone chats. The home route
            // can omit the parameter entirely for the same workspace.
            let v = if v == "outside-of-project" {
                ""
            } else if uuid(v) {
                v
            } else {
                return None;
            };
            if project.replace(v).is_some_and(|old| old != v) {
                return None;
            }
        }
    }
    let chat = if path.is_empty() {
        None
    } else {
        let id = path.strip_prefix("c/")?;
        if !uuid(id) {
            return None;
        }
        Some(id.into())
    };
    Some(Route {
        origin: port.into(),
        project: project.unwrap_or_default().into(),
        chat,
    })
}

unsafe fn condition(
    a: &IUIAutomation,
    ty: UIA_CONTROLTYPE_ID,
    name: Option<(&str, bool)>,
) -> Option<IUIAutomationCondition> {
    let typ = a
        .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(ty.0))
        .ok()?;
    if let Some((s, partial)) = name {
        let label = a
            .CreatePropertyConditionEx(
                UIA_NamePropertyId,
                &VARIANT::from(s),
                if partial {
                    PropertyConditionFlags_MatchSubstring
                } else {
                    PropertyConditionFlags_None
                },
            )
            .ok()?;
        a.CreateAndCondition(&typ, &label).ok()
    } else {
        Some(typ)
    }
}
unsafe fn only(
    a: &IUIAutomation,
    root: &El,
    ty: UIA_CONTROLTYPE_ID,
    name: Option<(&str, bool)>,
) -> Option<El> {
    let all = root
        .FindAll(TreeScope_Descendants, &condition(a, ty, name)?)
        .ok()?;
    (all.Length().ok()? == 1)
        .then(|| all.GetElement(0).ok())
        .flatten()
}
#[derive(Clone, Copy)]
enum DocumentError {
    Unreadable,
    OutsideHub,
}

// Electron exposes the hub's empty background and input catcher as UIA
// documents, even when the conversation document is momentarily absent.
// Recognise only the inert markup shipped by Antigravity. Other data: pages
// (including login surfaces) cannot justify retaining the window's quota.
fn hub_placeholder(url: &str) -> bool {
    const CATCHER: &str = "data:text/html,<!doctype html><html style=\"margin:0;width:100%;height:100%;overflow:hidden;background:transparent;user-select:none\"><body style=\"margin:0;width:100%;height:100%;overflow:hidden;background:transparent;user-select:none\"></body></html>";
    if matches!(url, "" | "about:blank" | CATCHER) {
        return true;
    }
    let Some(colors) = url
        .strip_prefix(
            "data:text/html,<!doctype html><html style=\"margin:0;height:100%;background:%23",
        )
        .and_then(|rest| rest.strip_suffix("\"></body></html>"))
    else {
        return false;
    };
    colors
        .split_once("\"><body style=\"margin:0;height:100%;background:%23")
        .is_some_and(|(a, b)| a == b && a.len() == 6 && a.bytes().all(|v| v.is_ascii_hexdigit()))
}
fn document_route(url: &str) -> Result<Route, DocumentError> {
    if hub_placeholder(url) {
        return Err(DocumentError::Unreadable);
    }
    hub_route(url).ok_or(DocumentError::OutsideHub)
}
unsafe fn route_of(d: &El) -> Result<Route, DocumentError> {
    let url = d
        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        .and_then(|p| p.CurrentValue())
        .map_err(|_| DocumentError::Unreadable)?
        .to_string();
    document_route(&url)
}
unsafe fn document(a: &IUIAutomation, root: &El) -> Result<(El, Route), DocumentError> {
    let ds = root
        .FindAll(
            TreeScope_Descendants,
            &condition(a, UIA_DocumentControlTypeId, None).ok_or(DocumentError::Unreadable)?,
        )
        .map_err(|_| DocumentError::Unreadable)?;
    let mut found = None;
    let mut error = DocumentError::Unreadable;
    for i in 0..ds.Length().map_err(|_| DocumentError::Unreadable)?.min(8) {
        let Ok(d) = ds.GetElement(i) else { continue };
        match route_of(&d) {
            Ok(r) if found.is_none() => found = Some((d, r)),
            Ok(_) => return Err(DocumentError::OutsideHub),
            Err(DocumentError::OutsideHub) => error = DocumentError::OutsideHub,
            Err(DocumentError::Unreadable) => {}
        }
    }
    found.ok_or(error)
}
unsafe fn gemini(a: &IUIAutomation, doc: &El, at: i64) -> Option<Vec<QuotaObservation>> {
    let g = only(
        a,
        doc,
        UIA_GroupControlTypeId,
        Some(("Gemini Models", false)),
    )?;
    // A same-named group in conversation content is not a quota popup.
    let walk = a.ControlViewWalker().ok()?;
    let mut parent = g.clone();
    let mut popup = false;
    for _ in 0..5 {
        parent = walk.GetParentElement(&parent).ok()?;
        let ty = parent.CurrentControlType().ok()?;
        if ty == UIA_WindowControlTypeId || ty == UIA_MenuControlTypeId {
            popup = true;
            break;
        }
    }
    if !popup {
        return None;
    }
    let all = g
        .FindAll(
            TreeScope_Descendants,
            &condition(a, UIA_TextControlTypeId, None)?,
        )
        .ok()?;
    let count = all.Length().ok()?;
    if !(1..=32).contains(&count) {
        return None;
    }
    let lines = (0..count)
        .map(|i| {
            all.GetElement(i)
                .ok()?
                .CurrentName()
                .ok()
                .map(|s| s.to_string())
        })
        .collect::<Option<Vec<_>>>()?;
    let rows = parse_group(&lines, at);
    (!rows.is_empty()).then_some(rows)
}
fn last_input() -> Option<u32> {
    let mut i = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetLastInputInfo(&mut i) }
        .as_bool()
        .then_some(i.dwTime)
}
unsafe fn pid(h: HWND) -> u32 {
    let mut id = 0;
    GetWindowThreadProcessId(h, Some(&mut id));
    id
}
unsafe fn official(h: HWND) -> bool {
    let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid(h)) else {
        return false;
    };
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
        .is_ok();
    let _ = CloseHandle(p);
    if !ok {
        return false;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    [
        ("LOCALAPPDATA", "Programs/Antigravity/Antigravity.exe"),
        ("ProgramFiles", "Antigravity/Antigravity.exe"),
    ]
    .iter()
    .filter_map(|(base, rel)| {
        Some(
            PathBuf::from(env::var_os(base)?)
                .join(rel)
                .to_string_lossy()
                .replace('/', "\\"),
        )
    })
    .any(|allowed| allowed.eq_ignore_ascii_case(&path))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Entry {
    Usage,
    Ring,
}
struct Opened(Vec<IUIAutomationExpandCollapsePattern>, u32);
impl Drop for Opened {
    fn drop(&mut self) {
        if last_input() != Some(self.1) {
            return;
        }
        for p in self.0.iter().rev() {
            unsafe {
                let _ = p.Collapse();
            }
        }
    }
}
unsafe fn pattern(e: &El) -> Option<IUIAutomationExpandCollapsePattern> {
    e.GetCurrentPatternAs(UIA_ExpandCollapsePatternId).ok()
}
fn until<T>(mut f: impl FnMut() -> Option<T>) -> Option<T> {
    for i in 0..12 {
        if i > 0 {
            thread::sleep(Duration::from_millis(60));
        }
        if let Some(v) = f() {
            return Some(v);
        }
    }
    None
}
enum Capture {
    Observed(Vec<QuotaObservation>),
    Busy,
    Unavailable,
}
unsafe fn capture(a: &IUIAutomation, doc: &El, h: HWND, entry: Entry, at: i64) -> Capture {
    if let Some(rows) = gemini(a, doc, at) {
        return Capture::Observed(rows);
    }
    let Some(input) = last_input() else {
        return Capture::Busy;
    };
    let safe = || GetForegroundWindow() == h && last_input() == Some(input);
    if !safe() {
        return Capture::Busy;
    }
    if ["Stop generating", "Stop execution", "Stop"]
        .iter()
        .any(|name| only(a, doc, UIA_ButtonControlTypeId, Some((name, false))).is_some())
    {
        return Capture::Busy;
    }
    // Do not disturb an existing settings dialog, model picker, or other popup.
    for ty in [UIA_MenuControlTypeId, UIA_WindowControlTypeId] {
        let Some(popup) = condition(a, ty, None) else {
            return Capture::Unavailable;
        };
        if doc.FindFirst(TreeScope_Descendants, &popup).is_ok() {
            return Capture::Busy;
        }
    }
    let rows = open_quota(a, doc, h, entry, at, input);
    match rows {
        Some(r) => Capture::Observed(r),
        None if !safe() => Capture::Busy,
        None => Capture::Unavailable,
    }
}

unsafe fn open_quota(
    a: &IUIAutomation,
    doc: &El,
    h: HWND,
    entry: Entry,
    at: i64,
    input: u32,
) -> Option<Vec<QuotaObservation>> {
    let safe = || GetForegroundWindow() == h && last_input() == Some(input);
    let label = match entry {
        Entry::Usage => "Select model, current:",
        Entry::Ring => "Context window ",
    };
    let button = match only(a, doc, UIA_ButtonControlTypeId, Some((label, true))) {
        Some(b) => b,
        None if entry == Entry::Ring => return open_quota(a, doc, h, Entry::Usage, at, input),
        _ => return None,
    };
    let name = button.CurrentName().ok()?.to_string();
    if !name.starts_with(label) || (entry == Entry::Ring && !name.ends_with("% full")) {
        return None;
    }
    let p = pattern(&button)?;
    if p.CurrentExpandCollapseState().ok()? != ExpandCollapseState_Collapsed || !safe() {
        return None;
    }
    let focus = a.GetFocusedElement().ok();
    let mut opened = Opened(Vec::new(), input);
    p.Expand().ok()?;
    opened.0.push(p);
    let result = (|| {
        if entry == Entry::Usage {
            let menu = until(|| {
                only(
                    a,
                    doc,
                    UIA_MenuItemControlTypeId,
                    Some(("View Usage", false)),
                )
            })?;
            let sub = pattern(&menu)?;
            if !safe() {
                return None;
            }
            // Chromium exposes ExpandCollapse on this submenu but Expand can be a no-op.
            // Target its actual focused menu item and owning HWND. Never send global input.
            if sub.CurrentExpandCollapseState().ok()? == ExpandCollapseState_Collapsed {
                menu.SetFocus().ok()?;
                if until(|| {
                    (safe() && menu.CurrentHasKeyboardFocus().is_ok_and(|b| b.as_bool()))
                        .then_some(())
                })
                .is_none()
                {
                    return None;
                }
                PostMessageW(h, WM_KEYDOWN, WPARAM(VK_RIGHT.0 as usize), LPARAM(0)).ok()?;
                PostMessageW(h, WM_KEYUP, WPARAM(VK_RIGHT.0 as usize), LPARAM(0)).ok()?;
            }
            opened.0.push(sub);
        }
        until(|| safe().then(|| gemini(a, doc, at)).flatten())
    })();
    drop(opened);
    if safe() {
        if let Some(e) = focus {
            let _ = e.SetFocus();
        }
    }
    result
}

pub enum Change {
    None,
    CachedOnly,
    Clear,
    Failed,
    Unavailable,
    Snapshot(String, Vec<QuotaObservation>),
    AccountSnapshot {
        key: String,
        rows: Vec<QuotaObservation>,
        account_id: String,
        masked_identity: Option<String>,
    },
}
#[derive(Default)]
pub struct Monitor {
    automation: Option<IUIAutomation>,
    com: bool,
    owner: Option<(HWND, u32, Route)>,
    doc: Option<El>,
    key: String,
    startup: bool,
    attempts: u8,
    retry: Option<Instant>,
    next_refresh: Option<Instant>,
    observed: bool,
    pending: VecDeque<(String, i64)>,
    handled: VecDeque<(String, i64)>,
}
impl Drop for Monitor {
    fn drop(&mut self) {
        self.doc = None;
        self.automation = None;
        if self.com {
            unsafe { CoUninitialize() }
        }
    }
}
impl Monitor {
    /// The dashboard has focus when Refresh is clicked. Keep the request armed
    /// until the official window can be read without interrupting the user.
    pub fn request_usage(&mut self) {
        self.startup = true;
        self.attempts = 0;
        self.retry = None;
    }
    fn next_entry(&self, ready: Option<i64>) -> Option<Entry> {
        if self.startup {
            Some(Entry::Usage)
        } else if ready.is_some() || self.next_refresh.is_some_and(|due| Instant::now() >= due) {
            Some(Entry::Ring)
        } else {
            None
        }
    }
    fn finish_cycle(&mut self, chat: Option<&String>, ready: Option<i64>) {
        self.startup = false;
        self.attempts = 0;
        self.next_refresh = Some(Instant::now() + REFRESH_INTERVAL);
        self.consume(chat, ready);
    }
    pub fn reply(&mut self, id: String, at: i64) {
        if self.handled.iter().any(|(c, t)| c == &id && *t >= at) {
            return;
        }
        if let Some((_, t)) = self.pending.iter_mut().find(|(c, _)| c == &id) {
            *t = at.max(*t);
            return;
        }
        if self.pending.len() >= 32 {
            self.pending.pop_front();
        }
        self.pending.push_back((id, at));
    }
    fn consume(&mut self, chat: Option<&String>, at: Option<i64>) {
        if let (Some(id), Some(t)) = (chat, at) {
            self.pending.retain(|(c, time)| c != id || *time > t);
            self.handled.retain(|(c, _)| c != id);
            if self.handled.len() >= 32 {
                self.handled.pop_front();
            }
            self.handled.push_back((id.clone(), t));
        }
    }
    fn detach_window(&mut self) {
        self.owner = None;
        self.next_refresh = None;
        self.doc = None;
        self.startup = false;
        self.pending.clear();
        self.attempts = 0;
        self.retry = None;
    }
    fn window_closed(&mut self) -> Change {
        self.detach_window();
        // Keep the last observation until a new window/scope is seen or collection stops.
        if self.observed {
            Change::CachedOnly
        } else {
            Change::None
        }
    }
    pub fn clear(&mut self) -> Change {
        self.detach_window();
        if std::mem::take(&mut self.observed) {
            Change::Clear
        } else {
            Change::None
        }
    }
    pub fn tick(&mut self, at: i64) -> Change {
        unsafe { self.sample(at) }
    }
    fn document_error(&mut self, h: HWND, id: u32, error: DocumentError) -> Change {
        self.doc = None;
        if matches!(error, DocumentError::Unreadable)
            && self
                .owner
                .as_ref()
                .is_some_and(|(old, p, _)| *old == h && *p == id)
        {
            return if self.observed {
                Change::CachedOnly
            } else {
                Change::None
            };
        }
        self.clear()
    }
    fn visit(&mut self, h: HWND, id: u32, route: &Route, at: i64) -> Change {
        if let Some((old, p, r)) = &mut self.owner {
            if *old == h && *p == id && r.origin == route.origin && r.project == route.project {
                if r.chat != route.chat {
                    r.chat.clone_from(&route.chat);
                    if !self.observed {
                        self.request_usage();
                    }
                }
                return Change::None;
            }
        }
        let change = self.clear();
        self.startup = true;
        use sha2::{Digest, Sha256};
        self.key = hex::encode(Sha256::digest(format!(
            "{at}:{h:?}:{id}:{}:{}",
            route.origin, route.project
        )));
        self.owner = Some((h, id, route.clone()));
        change
    }
    fn unavailable(&mut self, chat: Option<&String>, ready: Option<i64>) -> Change {
        self.attempts += 1;
        self.retry = Some(Instant::now() + Duration::from_secs(5));
        if self.attempts < 3 {
            return Change::Failed;
        }
        self.finish_cycle(chat, ready);
        Change::Unavailable
    }
    unsafe fn sample(&mut self, at: i64) -> Change {
        let fg = GetForegroundWindow();
        let h = if official(fg) {
            fg
        } else if let Some((h, id, ..)) = &self.owner {
            if !IsWindow(*h).as_bool() || pid(*h) != *id {
                return self.window_closed();
            }
            *h
        } else {
            return Change::None;
        };
        if !self.com {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                return Change::None;
            }
            self.com = true
        }
        let Some(a) = self.automation.clone().or_else(|| {
            let a: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            if let Ok(timed) = a.cast::<IUIAutomation2>() {
                let _ = timed.SetConnectionTimeout(700);
                let _ = timed.SetTransactionTimeout(700);
            }
            self.automation = Some(a.clone());
            Some(a)
        }) else {
            return Change::None;
        };
        // Idle checks read just the cached document's navigation property. No transcript text.
        let id = pid(h);
        let cached = self
            .owner
            .as_ref()
            .filter(|(hw, p, _)| *hw == h && *p == id)
            .and(self.doc.as_ref())
            .map(|d| route_of(d).map(|r| (d.clone(), r)));
        let lookup = || {
            a.ElementFromHandle(h)
                .map_err(|_| DocumentError::Unreadable)
                .and_then(|root| document(&a, &root))
        };
        let result = match cached {
            Some(Ok(pair)) => Ok(pair),
            Some(Err(DocumentError::OutsideHub)) => lookup().map_err(|_| DocumentError::OutsideHub),
            _ => lookup(),
        };
        let (doc, route) = match result {
            Ok(pair) => pair,
            Err(_)
                if !IsWindow(h).as_bool()
                    && self.owner.as_ref().is_some_and(|(old, ..)| *old == h) =>
            {
                return self.window_closed()
            }
            Err(error) => return self.document_error(h, id, error),
        };
        let change = self.visit(h, id, &route, at);
        self.doc = Some(doc.clone());
        if matches!(change, Change::Clear) {
            return change;
        }
        self.pending
            .retain(|(_, t)| at.saturating_sub(*t) <= 120_000);
        if fg != h
            || !last_input().is_some_and(|i| GetTickCount().wrapping_sub(i) >= 1300)
            || self.retry.is_some_and(|t| Instant::now() < t)
        {
            return Change::None;
        }
        let ready = self
            .pending
            .iter()
            .filter(|(id, _)| Some(id) == route.chat.as_ref())
            .map(|(_, t)| *t)
            .max();
        let Some(entry) = self.next_entry(ready) else {
            return Change::None;
        };
        match capture(&a, &doc, h, entry, at) {
            Capture::Busy => Change::None,
            Capture::Observed(rows) => {
                if !IsWindow(h).as_bool() {
                    return self.window_closed();
                }
                if pid(h) != id {
                    return self.clear();
                }
                match lookup() {
                    Ok((d, r))
                        if r == route && a.CompareElements(&d, &doc).is_ok_and(|b| b.as_bool()) => {
                    }
                    // Navigation raced the read. Discard these rows and recheck the
                    // verified scope without losing a previous same-project snapshot.
                    Ok((d, r)) => {
                        let change = self.visit(h, id, &r, at);
                        self.doc = Some(d);
                        return change;
                    }
                    Err(error) => return self.document_error(h, id, error),
                }
                self.observed = true;
                self.retry = None;
                self.finish_cycle(route.chat.as_ref(), ready);
                Change::Snapshot(self.key.clone(), rows)
            }
            Capture::Unavailable => self.unavailable(route.chat.as_ref(), ready),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lines(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }
    #[test]
    fn gemini_accessibility_text_has_two_independent_windows() {
        let rows = parse_group(
            &lines(&[
                "Gemini Models",
                "Weekly limit",
                "53",
                "% left",
                "Resets in 3d 15h",
                "5h limit",
                "91",
                "% left",
                "Resets in 1h 26m",
            ]),
            1000,
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0].period_kind, rows[0].used_pct, rows[0].resets_at_ms),
            (
                QuotaPeriodKind::Weekly,
                Some(47.),
                Some(1000 + 87 * 3600_000)
            )
        );
        assert_eq!(
            (rows[1].period_kind, rows[1].used_pct, rows[1].resets_at_ms),
            (
                QuotaPeriodKind::FiveHour,
                Some(9.),
                Some(1000 + 86 * 60_000)
            )
        );
        assert!(rows
            .iter()
            .all(|r| r.target_id == "gemini" && !r.account_confirmed));
    }
    #[test]
    fn short_week_zero_missing_and_expiry() {
        let rows = parse_group(&lines(&["Weekly limit", "0% left", "Resets in 2h"]), 0);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].period_kind, QuotaPeriodKind::Weekly);
        assert!(matches!(
            rows[0].window_state(7200000),
            tokenpulse_core_domain::quota::QuotaWindowState::AwaitingNewActivity {
                last_used_pct: Some(100.),
                ..
            }
        ));
        let rows = parse_group(
            &lines(&["5h limit", "999", "% left", "Weekly limit", "0", "% left"]),
            10,
        );
        assert_eq!(rows[0].used_pct, None);
        assert_eq!(rows[1].used_pct, Some(100.));
        assert!(parse_group(
            &lines(&["Context Window", "23% used", "116.7K of 512K tokens"]),
            0
        )
        .is_empty());
        assert_eq!(reset_delta("Resets in 7h 9x"), None);
    }
    #[test]
    fn loading_popup_cannot_replace_a_snapshot_with_missing_balances() {
        assert!(parse_group(
            &lines(&["Weekly limit", "Resets in 2h", "5h limit", "—"]),
            10
        )
        .is_empty());
    }
    #[test]
    fn reply_refresh_survives_the_native_curtain_without_consuming_the_reply() {
        const CURTAIN: &str = "data:text/html,<!doctype html><html style=\"margin:0;height:100%;background:%23FFFFFF\"><body style=\"margin:0;height:100%;background:%23FFFFFF\"></body></html>";
        let id = "00000000-0000-0000-0000-000000000001";
        let route = hub_route(&format!("https://127.0.0.1:1234/c/{id}")).unwrap();
        let h = HWND::default();
        let mut m = Monitor::default();
        m.visit(h, 17, &route, 100);
        m.observed = true;
        m.startup = false;
        m.reply(id.into(), 120);
        let key = m.key.clone();
        for page in [CURTAIN.to_owned(), CURTAIN.replace("FFFFFF", "202124")] {
            let error = document_route(&page).err().unwrap();
            assert!(matches!(m.document_error(h, 17, error), Change::CachedOnly));
            assert!(m.observed && m.key == key);
        }
        assert!(matches!(m.visit(h, 17, &route, 130), Change::None));
        assert_eq!(m.pending.front(), Some(&(id.to_owned(), 120)));
        assert_eq!(m.next_entry(Some(120)), Some(Entry::Ring));
        for page in [
            "https://127.0.0.1:1234/login".into(),
            "data:text/html,sign-in".into(),
            CURTAIN.replace("</body>", "sign-in</body>"),
        ] {
            assert!(matches!(
                document_route(&page),
                Err(DocumentError::OutsideHub)
            ));
        }
    }
    #[test]
    fn scope_requires_the_local_hub_and_rejects_sign_in_and_settings() {
        let id = "00000000-0000-0000-0000-000000000001";
        let r = hub_route(&format!("https://127.0.0.1:1234/c/{id}?project={id}")).unwrap();
        assert_eq!(r.chat.as_deref(), Some(id));
        assert_eq!(r.project, id);
        for invalid in [
            "https://example.org/",
            "https://127.0.0.1:80/login",
            "https://127.0.0.1:80/?login=true",
            "https://127.0.0.1:80/?settingsOpen=true",
            "https://127.0.0.1:80/c/not-valid",
            "https://127.0.0.1:80/?project=unrecognised",
            "https://127.0.0.1:80/?section=unrecognised",
            "https://127.0.0.1:80/?project=outside-of-project&section=00000000-0000-0000-0000-000000000001",
        ] {
            assert!(hub_route(invalid).is_none())
        }
    }
    #[test]
    fn opening_an_empty_chat_preserves_the_verified_windows_quota() {
        let base = "https://127.0.0.1:1234";
        let id = "00000000-0000-0000-0000-000000000001";
        let h = HWND::default();
        for (chat_query, home_query) in [
            (String::new(), "?project=outside-of-project".into()),
            ("?project=outside-of-project".into(), String::new()),
            (format!("?project={id}"), format!("?section={id}")),
        ] {
            let mut m = Monitor::default();
            let chat = hub_route(&format!("{base}/c/{id}{chat_query}")).unwrap();
            assert!(matches!(m.visit(h, 1, &chat, 100), Change::None));
            m.startup = false;
            m.observed = true;
            let key = m.key.clone();
            assert!(matches!(
                m.document_error(h, 1, DocumentError::Unreadable),
                Change::CachedOnly
            ));
            let empty = hub_route(&format!("{base}/{home_query}")).unwrap();
            assert!(empty.chat.is_none());
            assert!(matches!(m.visit(h, 1, &empty, 200), Change::None));
            assert!(m.observed && m.key == key);
            assert_eq!(m.next_entry(None), None);
        }
    }
    #[test]
    fn other_scopes_cannot_reuse_the_current_reading() {
        let id = "00000000-0000-0000-0000-000000000001";
        let old = hub_route("https://127.0.0.1:1234/").unwrap();
        let project = hub_route(&format!("https://127.0.0.1:1234/?project={id}")).unwrap();
        let origin = hub_route("https://127.0.0.1:4321/").unwrap();
        let h = HWND::default();
        let observed = || {
            let mut m = Monitor::default();
            m.visit(h, 1, &old, 1);
            m.observed = true;
            m
        };
        for (pid, route) in [(1, project), (1, origin), (2, old.clone())] {
            let mut m = observed();
            let key = m.key.clone();
            assert!(matches!(m.visit(h, pid, &route, 2), Change::Clear));
            assert!(!m.observed && m.key != key && m.startup);
        }
        assert!(matches!(
            observed().document_error(h, 1, DocumentError::OutsideHub),
            Change::Clear
        ));
        assert!(matches!(
            observed().document_error(h, 2, DocumentError::Unreadable),
            Change::Clear
        ));
    }
    #[test]
    fn empty_chat_rearms_an_exhausted_initial_read_without_a_reply() {
        let chat =
            hub_route("https://127.0.0.1:80/c/00000000-0000-0000-0000-000000000001").unwrap();
        let empty = hub_route("https://127.0.0.1:80/?project=outside-of-project").unwrap();
        let h = HWND::default();
        let mut m = Monitor::default();
        m.visit(h, 1, &chat, 0);
        for _ in 0..3 {
            m.unavailable(None, None);
        }
        assert_eq!(m.next_entry(None), None);
        m.visit(h, 1, &empty, 1);
        assert_eq!(m.next_entry(None), Some(Entry::Usage));
        assert!(m.retry.is_none());
        m.unavailable(None, None);
        m.visit(h, 1, &empty, 2);
        assert_eq!(m.attempts, 1);
    }
    #[test]
    fn periodic_read_recovers_missed_replies_and_stops_on_detach() {
        let mut m = Monitor::default();
        m.request_usage();
        m.finish_cycle(None, None);
        assert!(m.next_refresh.is_some());
        assert_eq!(m.next_entry(None), None);
        assert_eq!(m.next_entry(Some(1)), Some(Entry::Ring));
        m.next_refresh = Some(Instant::now());
        assert_eq!(m.next_entry(None), Some(Entry::Ring));
        m.request_usage();
        assert_eq!(m.next_entry(None), Some(Entry::Usage));
        for _ in 0..3 {
            m.unavailable(None, None);
        }
        assert_eq!(m.next_entry(None), None);
        assert!(m.next_refresh.is_some());
        m.next_refresh = Some(Instant::now());
        m.detach_window();
        assert_eq!(m.next_entry(None), None);
    }
    #[test]
    fn manual_refresh_rearms_usage_after_a_previous_read_or_exhausted_retries() {
        let mut m = Monitor::default();
        m.observed = true;
        m.attempts = 2;
        m.retry = Some(Instant::now() + Duration::from_secs(5));
        assert_eq!(m.next_entry(None), None);
        assert_eq!(m.next_entry(Some(3)), Some(Entry::Ring));
        m.request_usage();
        m.request_usage();
        assert!(m.retry.is_none() && m.attempts == 0 && m.observed);
        assert_eq!(m.next_entry(None), Some(Entry::Usage));
        assert_eq!(m.next_entry(Some(3)), Some(Entry::Usage));
    }
    #[test]
    fn closing_window_retains_snapshot_until_scope_changes_or_collection_stops() {
        let mut m = Monitor::default();
        assert!(matches!(m.window_closed(), Change::None));
        m.observed = true;
        m.reply("old chat".to_owned(), 1);
        m.request_usage();
        assert!(matches!(m.window_closed(), Change::CachedOnly));
        assert!(m.observed);
        assert!(m.pending.is_empty());
        assert_eq!(m.next_entry(None), None);
        // New windows and explicit disable both invalidate the detached observation.
        assert!(matches!(m.clear(), Change::Clear));
        assert!(matches!(m.window_closed(), Change::None));
    }
    #[test]
    fn unavailable_is_terminal_only_after_the_last_retry() {
        let mut monitor = Monitor::default();
        monitor.observed = true;
        monitor.request_usage();
        assert!(matches!(monitor.unavailable(None, None), Change::Failed));
        assert!(matches!(monitor.unavailable(None, None), Change::Failed));
        assert_eq!(monitor.next_entry(None), Some(Entry::Usage));
        assert!(matches!(
            monitor.unavailable(None, None),
            Change::Unavailable
        ));
        assert_eq!(monitor.next_entry(None), None);
        assert!(monitor.observed);
    }
    #[test]
    fn repeat_events_coalesce_without_consuming_another_chat() {
        let mut m = Monitor::default();
        let a = "A".to_string();
        let b = "B".to_string();
        m.reply(a.clone(), 1);
        m.reply(a.clone(), 1);
        m.reply(b.clone(), 2);
        m.reply(a.clone(), 3);
        m.consume(Some(&a), Some(3));
        m.reply(a.clone(), 3);
        assert_eq!(m.pending, VecDeque::from([(b, 2)]));
        m.observed = true;
        assert!(matches!(m.clear(), Change::Clear));
        assert!(m.pending.is_empty());
    }

    // Explicit, attended smoke test only. Never starts a conversation or changes models.
    #[test]
    #[ignore]
    fn live_manual_quota_refresh() {
        assert_eq!(std::env::var("TOKENPULSE_LIVE_AG_TEST").as_deref(), Ok("1"));
        let mut monitor = Monitor::default();
        monitor.request_usage();
        let end = Instant::now() + Duration::from_secs(60);
        let mut seen_fg = false;
        while Instant::now() < end {
            let at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;
            seen_fg |= unsafe { official(GetForegroundWindow()) };
            if let Change::Snapshot(_, rows) = monitor.tick(at) {
                assert!(rows
                    .iter()
                    .any(|r| r.target_id == "gemini" && r.used_pct.is_some()));
                return;
            }
            thread::sleep(Duration::from_secs(1));
        }
        panic!("No live quota snapshot (official foreground seen: {seen_fg})");
    }
    #[test]
    #[ignore]
    fn live_desktop_quota_entries() {
        assert_eq!(std::env::var("TOKENPULSE_LIVE_AG_TEST").as_deref(), Ok("1"));
        unsafe {
            let h = GetForegroundWindow();
            assert!(official(h), "Antigravity must be in the foreground");
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let a: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
            let root = a.ElementFromHandle(h).unwrap();
            let (doc, route) =
                until(|| document(&a, &root).ok()).expect("open a local Antigravity conversation");
            assert!(route.chat.is_some());
            let mut monitor = Monitor::default();
            let conversation = route.chat.unwrap();
            for entry in [Entry::Usage, Entry::Ring] {
                assert!(
                    gemini(&a, &doc, 0).is_none(),
                    "close the existing popup before testing"
                );
                let at = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64;
                if entry == Entry::Ring {
                    monitor.reply(conversation.clone(), at);
                }
                let Change::Snapshot(_, rows) = monitor.tick(at) else {
                    panic!("could not read {entry:?}")
                };
                assert!(
                    rows.len() == 2
                        && rows
                            .iter()
                            .all(|q| q.used_pct.is_some() && q.target_id == "gemini")
                );
                assert!(until(|| gemini(&a, &doc, 0).is_none().then_some(())).is_some());
                if entry == Entry::Ring {
                    monitor.reply(conversation.clone(), at);
                }
                assert!(matches!(monitor.tick(at), Change::None));
            }
            drop(monitor);
            drop((doc, root, a));
            CoUninitialize();
        }
    }
}
