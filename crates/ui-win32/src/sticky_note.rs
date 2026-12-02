use crate::{
    clamp_to_visible_monitors, localized, render_surface::*, snap_to_work_area, Language, Theme,
    ThemePalette,
};
use std::{cell::Cell, mem::size_of};
use tokenpulse_core_domain::{
    config::{StickyNoteConfig, StickyZOrder},
    project_notes::*,
};
use windows::{
    core::{w, Error, Interface, Result, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::DXGI_PRESENT,
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

pub const MESSAGE: u32 = WM_APP + 0x44;
pub const IMPORT: usize = 1;
pub const PREV: usize = 2;
pub const NEXT: usize = 3;
pub const COLLAPSE: usize = 4;
pub const MANAGE: usize = 5;
pub const HIDE: usize = 6;
pub const BOTTOM: usize = 7;
pub const TOP: usize = 12;
pub const MOVED: usize = 8;
pub const RELAYOUT: usize = 9;
pub const MENU: usize = 10;
pub const EXPIRED: usize = 11;
pub const OPACITY: usize = 20;
pub const SELECT: usize = 200;
const CLASS: windows::core::PCWSTR = w!("TokenPulse.ProjectSticky.1");
struct Interaction {
    host: HWND,
    bottom: Cell<bool>,
    collapsed: Cell<bool>,
    drag: Cell<Option<(i32, i32, i32, i32)>>,
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Interaction;
    let Some(s) = ptr.as_ref() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    let send = |action| {
        let _ = PostMessageW(s.host, MESSAGE, WPARAM(action), LPARAM(0));
    };
    let mut r = RECT::default();
    let _ = GetWindowRect(hwnd, &mut r);
    let scale = GetDpiForWindow(hwnd).max(1) as f32 / 96.;
    let x = (lp.0 as i16 as f32) / scale;
    let y = ((lp.0 >> 16) as i16 as f32) / scale;
    match msg {
        WM_CLOSE => send(HIDE),
        WM_MOUSEACTIVATE => {
            // Hit coordinates for WM_MOUSEACTIVATE come from the cursor.
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            return LRESULT(if ((pt.y - r.top) as f32) < 40. * scale {
                MA_NOACTIVATE
            } else {
                MA_ACTIVATE
            } as isize);
        }
        WM_WINDOWPOSCHANGING if s.bottom.get() && GetFocus() != hwnd => {
            if let Some(pos) = (lp.0 as *mut WINDOWPOS).as_mut() {
                if !pos.flags.contains(SWP_NOZORDER) {
                    pos.hwndInsertAfter = HWND_BOTTOM;
                }
            }
        }
        WM_KILLFOCUS if s.bottom.get() => {
            let _ = SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
        WM_LBUTTONDBLCLK if y <= 40. => send(COLLAPSE),
        WM_LBUTTONDOWN if y <= 40. => {
            if x >= 296. {
                send(COLLAPSE);
            } else if x >= 274. {
                send(NEXT);
            } else if (208. ..231.).contains(&x) {
                send(PREV);
            } else if x < 208. {
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                s.drag.set(Some((pt.x, pt.y, r.left, r.top)));
                SetCapture(hwnd);
            }
        }
        WM_LBUTTONDOWN => {
            let _ = SetFocus(hwnd);
            if !s.collapsed.get() && x > 252. && y > (r.bottom - r.top) as f32 / scale - 32. {
                send(MANAGE);
            }
        }
        WM_MOUSEMOVE if s.drag.get().is_some() => {
            let (x, y, l, t) = s.drag.get().unwrap();
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok() {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    l + pt.x - x,
                    t + pt.y - y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        WM_LBUTTONUP if s.drag.take().is_some() => {
            let _ = ReleaseCapture();
            send(MOVED);
        }
        WM_CAPTURECHANGED => s.drag.set(None),
        WM_MOUSEWHEEL => send(if (wp.0 >> 16) as i16 > 0 { PREV } else { NEXT }),
        WM_CONTEXTMENU => send(MENU),
        WM_KEYDOWN if wp.0 == 0x56 && GetKeyState(VK_CONTROL.0 as i32) < 0 => send(IMPORT),
        WM_DPICHANGED => {
            if let Some(target) = (lp.0 as *const RECT).as_ref() {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    target.left,
                    target.top,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                );
            }
            send(RELAYOUT);
        }
        WM_DISPLAYCHANGE => send(RELAYOUT),
        WM_TIMER if wp.0 == 1 => {
            let _ = KillTimer(hwnd, 1);
            send(EXPIRED);
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}
fn monitor_info(m: HMONITOR) -> Result<(String, RECT)> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(m, &mut info.monitorInfo) }.as_bool() {
        return Err(Error::from_win32());
    }
    let n = info
        .szDevice
        .iter()
        .position(|&v| v == 0)
        .unwrap_or(info.szDevice.len());
    Ok((
        String::from_utf16_lossy(&info.szDevice[..n]),
        info.monitorInfo.rcWork,
    ))
}
unsafe extern "system" fn collect_monitor(
    m: HMONITOR,
    _: HDC,
    _: *mut RECT,
    param: LPARAM,
) -> BOOL {
    if let Ok(info) = monitor_info(m) {
        (*(param.0 as *mut Vec<(String, RECT)>)).push(info);
    }
    BOOL(1)
}
fn initial_position(cfg: &StickyNoteConfig) -> (i32, i32) {
    let fallback = (
        cfg.fallback_px_x.unwrap_or(56),
        cfg.fallback_px_y.unwrap_or(140),
    );
    let (Some(id), Some(x), Some(y)) = (&cfg.monitor_id, cfg.offset_dip_x, cfg.offset_dip_y) else {
        return fallback;
    };
    let mut monitors: Vec<(String, RECT)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM((&mut monitors as *mut _) as isize),
        );
    }
    for (name, work) in monitors {
        if &name == id {
            let m = unsafe { MonitorFromRect(&work, MONITOR_DEFAULTTONEAREST) };
            use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
            let (mut dx, mut dy) = (96, 96);
            unsafe {
                let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            }
            return (
                work.left
                    .saturating_add((x * dx as f32 / 96.).round() as i32),
                work.top
                    .saturating_add((y * dy as f32 / 96.).round() as i32),
            );
        }
    }
    fallback
}
#[derive(Clone, PartialEq, Eq)]
struct Frame {
    project: Option<ProjectNote>,
    index: usize,
    total: usize,
    config: StickyNoteConfig,
    theme: Theme,
    lang: Language,
    dpi: u32,
    toast: Option<(bool, String)>,
}

impl Frame {
    fn dirty(&self, last: Option<&Self>) -> bool {
        last != Some(self)
    }
}
pub struct StickyNoteWindow {
    hwnd: HWND,
    events: Box<Interaction>,
    renderer: Option<Renderer>,
    size: (u32, u32, u32),
    last: Option<Frame>,
    count: u64,
    toast: Option<(bool, String)>,
}
impl Drop for StickyNoteWindow {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
impl StickyNoteWindow {
    pub fn create(host: HWND, cfg: &StickyNoteConfig) -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                style: CS_DBLCLKS,
                hInstance: instance.into(),
                lpfnWndProc: Some(proc),
                lpszClassName: CLASS,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(Error::from_win32());
            }
            let (x, y) = initial_position(cfg);
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
                CLASS,
                w!("Project Sticky Note"),
                WS_POPUP,
                x,
                y,
                324,
                196,
                None,
                None,
                instance,
                None,
            )?;
            let events = Box::new(Interaction {
                host,
                bottom: Cell::new(true),
                collapsed: Cell::new(false),
                drag: Cell::new(None),
            });
            SetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
                (&*events as *const Interaction) as isize,
            );
            Ok(Self {
                hwnd,
                events,
                renderer: None,
                size: (0, 0, 0),
                last: None,
                count: 0,
                toast: None,
            })
        }
    }
    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }
    pub fn position(&self) -> Result<(i32, i32)> {
        let mut r = RECT::default();
        unsafe {
            GetWindowRect(self.hwnd, &mut r)?;
        }
        Ok((r.left, r.top))
    }
    pub fn capture_position(&self, cfg: &mut StickyNoteConfig) -> Result<()> {
        let (x, y) = self.position()?;
        let (id, work) =
            monitor_info(unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) })?;
        let scale = 96. / unsafe { GetDpiForWindow(self.hwnd) }.max(1) as f32;
        cfg.monitor_id = Some(id);
        cfg.fallback_px_x = Some(x);
        cfg.fallback_px_y = Some(y);
        cfg.offset_dip_x = Some((x - work.left) as f32 * scale);
        cfg.offset_dip_y = Some((y - work.top) as f32 * scale);
        Ok(())
    }
    pub fn present_commit_count(&self) -> u64 {
        self.count
    }
    pub fn clear_toast(&mut self) {
        self.toast = None;
    }
    pub fn toast(&mut self, ok: bool, msg: String) -> Result<()> {
        self.toast = Some((ok, msg));
        if unsafe { SetTimer(self.hwnd, 1, 3000, None) } == 0 {
            return Err(Error::from_win32());
        }
        Ok(())
    }
    pub fn popup(&self, store: &ProjectNotesStoreData) -> Result<usize> {
        unsafe {
            struct Menu(HMENU);
            impl Drop for Menu {
                fn drop(&mut self) {
                    unsafe {
                        let _ = DestroyMenu(self.0);
                    }
                }
            }
            let m = Menu(CreatePopupMenu()?);
            let sub = Menu(CreatePopupMenu()?);
            for (i, p) in store.projects.iter().enumerate() {
                AppendMenuW(
                    sub.0,
                    MF_STRING
                        | if Some(&p.id) == store.active_id.as_ref() {
                            MF_CHECKED
                        } else {
                            MF_UNCHECKED
                        },
                    SELECT + i,
                    &HSTRING::from(p.name.replace('&', "&&")),
                )?;
            }
            AppendMenuW(m.0, MF_POPUP, sub.0 .0 as usize, w!("切换项目"))?;
            std::mem::forget(sub);
            for (id, title) in [
                (IMPORT, "从剪贴板导入"),
                (COLLAPSE, "展开 / 折叠"),
                (MANAGE, "管理项目"),
                (HIDE, "隐藏桌面贴"),
            ] {
                AppendMenuW(m.0, MF_STRING, id, &HSTRING::from(title))?;
            }
            for (id, title, checked) in [
                (BOTTOM, "贴合桌面底层", self.events.bottom.get()),
                (TOP, "置顶悬浮", !self.events.bottom.get()),
            ] {
                AppendMenuW(
                    m.0,
                    MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED },
                    id,
                    &HSTRING::from(title),
                )?;
            }
            for pct in [100, 90, 75, 60, 45] {
                let checked = self
                    .last
                    .as_ref()
                    .is_some_and(|f| (f.config.opacity * 100.).round() as usize == pct);
                AppendMenuW(
                    m.0,
                    MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED },
                    OPACITY + pct,
                    &HSTRING::from(format!("不透明度 {pct}%")),
                )?;
            }
            let mut pt = POINT::default();
            GetCursorPos(&mut pt)?;
            Ok(TrackPopupMenuEx(
                m.0,
                (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
                pt.x,
                pt.y,
                self.hwnd,
                None,
            )
            .0 as usize)
        }
    }
    pub fn update(
        &mut self,
        store: &ProjectNotesStoreData,
        cfg: &StickyNoteConfig,
        theme: Theme,
        lang: Language,
        force_layout: bool,
    ) -> Result<()> {
        let index = store
            .projects
            .iter()
            .position(|p| Some(&p.id) == store.active_id.as_ref());
        let f = Frame {
            project: index.map(|i| store.projects[i].clone()),
            index: index.unwrap_or(0) + 1,
            total: store.projects.len(),
            config: cfg.clone(),
            theme,
            lang,
            dpi: unsafe { GetDpiForWindow(self.hwnd) }.max(1),
            toast: self.toast.clone(),
        };
        if !force_layout && !f.dirty(self.last.as_ref()) {
            return Ok(());
        }
        unsafe {
            let layout = Layout::new(&f)?;
            let px = |d: f32| (d * f.dpi as f32 / 96.).round() as u32;
            let size = (px(324.), px(layout.height), f.dpi);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(
                MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST),
                &mut info,
            )
            .as_bool()
            {
                return Err(Error::from_win32());
            }
            let (x, y) = self.position()?;
            let r = snap_to_work_area(
                RECT {
                    left: x,
                    top: y,
                    right: x.saturating_add(size.0 as i32),
                    bottom: y.saturating_add(size.1 as i32),
                },
                info.rcWork,
                px(10.) as i32,
            );
            let (x, y) = clamp_to_visible_monitors(
                r.left,
                r.top,
                size.0 as i32,
                size.1 as i32,
                &[info.rcWork],
            );
            let bottom = cfg.z_order == StickyZOrder::DesktopBottom;
            self.events.bottom.set(bottom);
            self.events.collapsed.set(cfg.collapsed);
            SetWindowPos(
                self.hwnd,
                if bottom { HWND_BOTTOM } else { HWND_TOPMOST },
                x,
                y,
                size.0 as i32,
                size.1 as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
            if self.size != size {
                self.renderer = None;
                self.size = size;
            }
            if !f.dirty(self.last.as_ref()) {
                return Ok(());
            }
            self.last = None;
            render_frame(
                &mut self.renderer,
                self.hwnd,
                size,
                None,
                SurfaceStyle::Sticky,
                |r| layout.draw(r, &f),
            )?;
            self.count += 1;
            self.last = Some(f);
            Ok(())
        }
    }
}
struct Layout {
    height: f32,
    summary: Option<(IDWriteTextLayout, f32)>,
    steps: Vec<(IDWriteTextLayout, f32)>,
}
impl Layout {
    unsafe fn new(f: &Frame) -> Result<Self> {
        let mut l = Self {
            height: 196.,
            summary: None,
            steps: Vec::new(),
        };
        if f.config.collapsed {
            l.height = 40.;
            return Ok(l);
        }
        let Some(p) = &f.project else {
            return Ok(l);
        };
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let fmt = factory.CreateTextFormat(
            if f.lang == Language::ZhCn {
                w!("Microsoft YaHei UI")
            } else {
                w!("Segoe UI")
            },
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            13.,
            w!("zh-CN"),
        )?;
        let ellipsis = factory.CreateEllipsisTrimmingSign(&fmt)?;
        fmt.SetTrimming(
            &DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            },
            &ellipsis,
        )?;
        let measure = |text: &str, width, height| -> Result<_> {
            let t = factory.CreateTextLayout(
                &text.encode_utf16().collect::<Vec<_>>(),
                &fmt,
                width,
                height,
            )?;
            let mut m = DWRITE_TEXT_METRICS::default();
            t.GetMetrics(&mut m)?;
            Ok((t, m.height.ceil().min(height)))
        };
        l.summary = Some(measure(&p.current_summary, 296., 54.)?);
        let mut h = 40.
            + if p.progress.is_some() { 20. } else { 0. }
            + 20.
            + l.summary.as_ref().unwrap().1
            + 26.
            + 36.
            + if p.note.is_some() { 24. } else { 0. };
        for (i, step) in p.next_steps.iter().enumerate() {
            let available = (317. - h - 22. * (p.next_steps.len() - i - 1) as f32).clamp(18., 40.);
            let line = measure(step, 280., available)?;
            h += line.1 + 3.;
            l.steps.push(line);
        }
        l.height = h.clamp(196., 320.);
        Ok(l)
    }
    unsafe fn draw(&self, r: &Renderer, f: &Frame) -> Result<()> {
        let p = ThemePalette::for_theme(f.theme);
        let offset = if f.lang == Language::ZhCn { 4 } else { 0 };
        let c = Canvas {
            rt: r.context.cast()?,
            brush: &r.brush,
            formats_left: &r.formats_left[offset..],
            formats_right: &r.formats_right[offset..],
        };
        let local = |zh, en| localized(f.lang, zh, en);
        r.effect.SetOpacity2(f.config.opacity.clamp(0.45, 1.))?;
        c.rt.BeginDraw();
        c.rt.Clear(Some(&D2D1_COLOR_F::default()));
        let area = rect(0.5, 0.5, 323.5, self.height - 0.5);
        let mut background = p.bg_overlay;
        background[3] = 1.;
        c.round(area, 14., background);
        c.ink(p.border_strong);
        c.rt.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: area,
                radiusX: 14.,
                radiusY: 14.,
            },
            c.brush,
            1.,
            None,
        );
        let (label, tone) = match f.project.as_ref().map(|v| v.status) {
            Some(ProjectStatus::Active) => (local("进行中", "Active"), p.ok),
            Some(ProjectStatus::Review) => (local("待验证", "Review"), p.warn),
            Some(ProjectStatus::Blocked) => (local("阻塞", "Blocked"), p.danger),
            Some(ProjectStatus::Paused) => (local("暂停", "Paused"), p.text_muted),
            Some(ProjectStatus::Done) => (local("已收尾", "Done"), p.accent_ag),
            None => ("", p.text_muted),
        };
        c.round(rect(14., 16., 22., 24.), 4., tone);
        c.text(
            f.project
                .as_ref()
                .map_or(local("项目进度", "Project notes"), |p| &p.name),
            rect(30., 5., 150., 35.),
            2,
            p.text_primary,
        );
        if !label.is_empty() {
            c.round(rect(152., 10., 205., 30.), 8., p.track);
            c.text(label, rect(157., 10., 204., 30.), 0, tone);
        }
        c.text("‹", rect(211., 5., 230., 35.), 2, p.text_primary);
        c.text(
            &format!("{}/{}", f.index.min(f.total), f.total),
            rect(231., 5., 277., 35.),
            0,
            p.text_secondary,
        );
        c.text("›", rect(278., 5., 294., 35.), 2, p.text_primary);
        c.text(
            if f.config.collapsed { "⌄" } else { "⌃" },
            rect(299., 5., 320., 35.),
            2,
            p.text_primary,
        );
        if !f.config.collapsed {
            if let Some(project) = &f.project {
                let mut y = 40.;
                if let Some(percent) = project.progress {
                    c.round(rect(14., y + 6., 267., y + 10.), 2., p.track);
                    if percent > 0 {
                        c.round(
                            rect(14., y + 6., 14. + 2.53 * f32::from(percent), y + 10.),
                            2.,
                            tone,
                        );
                    }
                    if let Some(fmt) = &r.percent_format {
                        c.ink(p.text_secondary);
                        c.rt.DrawText(
                            &format!("{percent}%").encode_utf16().collect::<Vec<_>>(),
                            fmt,
                            &rect(268., y, 310., y + 18.),
                            c.brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    y += 20.;
                }
                c.text(
                    local("当前进展", "Current"),
                    rect(14., y, 310., y + 18.),
                    0,
                    p.text_muted,
                );
                y += 20.;
                let draw = |x, y, t: &IDWriteTextLayout| {
                    c.ink(p.text_primary);
                    c.rt.DrawTextLayout(
                        D2D_POINT_2F { x, y },
                        t,
                        c.brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                };
                if let Some((t, h)) = &self.summary {
                    draw(14., y, t);
                    y += h + 8.;
                }
                c.text(
                    local("下一步", "Next steps"),
                    rect(14., y, 310., y + 16.),
                    0,
                    p.text_muted,
                );
                y += 18.;
                for (i, (t, h)) in self.steps.iter().enumerate() {
                    c.round(
                        rect(15., y + 6., 21., y + 12.),
                        3.,
                        if i == 0 { p.accent_codex } else { p.text_muted },
                    );
                    draw(30., y, t);
                    y += h + 3.;
                }
                if let Some(note) = &project.note {
                    c.round(rect(14., y, 310., y + 20.), 2., p.track);
                    c.round(rect(14., y, 16., y + 20.), 1., p.text_muted);
                    c.text(note, rect(21., y, 307., y + 20.), 0, p.text_secondary);
                }
                if let Some(t) = crate::overlay::unix_ms_to_local_systemtime(
                    project.updated_at.saturating_mul(1000),
                ) {
                    c.text(
                        &format!(
                            "{:02}/{:02} {:02}:{:02}",
                            t.wMonth, t.wDay, t.wHour, t.wMinute
                        ),
                        rect(14., self.height - 30., 180., self.height - 6.),
                        0,
                        p.text_muted,
                    );
                }
            } else {
                c.text(
                    local("还没有项目", "No projects yet"),
                    rect(14., 55., 308., 90.),
                    2,
                    p.text_primary,
                );
                c.text(
                    local(
                        "右键或 Ctrl+V 导入项目进展",
                        "Right-click or press Ctrl+V to import",
                    ),
                    rect(14., 94., 308., 125.),
                    1,
                    p.text_secondary,
                );
            }
            c.text_right(
                local("管理", "Manage"),
                rect(240., self.height - 32., 310., self.height - 4.),
                1,
                p.accent_codex,
            );
        }
        if let Some((ok, msg)) = &f.toast {
            c.round(
                rect(10., self.height - 32., 314., self.height - 6.),
                12.,
                if *ok { p.ok } else { p.danger },
            );
            c.text(
                msg,
                rect(20., self.height - 32., 304., self.height - 6.),
                1,
                p.bg_overlay,
            );
        }
        c.rt.EndDraw(None, None)?;
        r.chain.Present(1, DXGI_PRESENT(0)).ok()?;
        r.composition.Commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn directwrite_long_text_and_dirty_frames() -> Result<()> {
        let p = ProjectNote {
            id: "id".into(),
            name: "long".into(),
            status: ProjectStatus::Review,
            progress: Some(0),
            current_summary: "进展".repeat(200),
            next_steps: vec!["行动".repeat(80); 3],
            note: Some("备注".repeat(80)),
            updated_at: 0,
        };
        let mut frame = Frame {
            project: Some(p),
            index: 1,
            total: 1,
            config: Default::default(),
            theme: Theme::Dark,
            lang: Language::ZhCn,
            dpi: 144,
            toast: None,
        };
        let layout = unsafe { Layout::new(&frame) }?;
        assert!((196. ..=320.).contains(&layout.height));
        assert!(layout.summary.unwrap().1 <= 54.);
        assert_eq!(layout.steps.len(), 3);
        assert!(!frame.dirty(Some(&frame.clone())));
        let before = frame.clone();
        frame.config.collapsed = true;
        assert!(frame.dirty(Some(&before)));
        assert_eq!(unsafe { Layout::new(&frame) }?.height, 40.);
        Ok(())
    }
}
