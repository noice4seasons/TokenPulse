use crate::{
    clamp_to_visible_monitors, localized,
    popover::{
        build_popover_frame, cursor_in_hover_zone, PopoverAction, PopoverStateMachine,
        PopoverWindow, WM_POPOVER_HOVER_ENTER, WM_POPOVER_HOVER_LEAVE,
    },
    Language, OverlayGeometry, OverlaySnapshotDto, Rgba, TaskbarPosition, Theme, ThemePalette,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::c_void,
    mem::size_of,
    rc::{Rc, Weak},
    time::{SystemTime, UNIX_EPOCH},
};
use tokenpulse_core_domain::{
    dto::Coverage,
    quota::{QuotaPeriodKind, QuotaWindowState},
};
use windows::{
    core::{w, Error, Interface, Result, HRESULT},
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            DirectComposition::*,
            DirectWrite::*,
            Dxgi::{Common::*, *},
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Accessibility::*, Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*,
            Shell::*, WindowsAndMessaging::*,
        },
    },
};

pub const OVERLAY_ACTION_OPEN_DETAIL: usize = 1;
pub const OVERLAY_ACTION_CONTEXT_MENU: usize = 2;
pub const OVERLAY_ACTION_MOVED: usize = 4;

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;
const TASKBAR_SLOT_WIDTH: i32 = 130;
const TASKBAR_DIVIDER_ZONE: i32 = 16;
const TASKBAR_PAD_X: i32 = 10;

pub fn is_pro_plan(plan_type: Option<&str>) -> bool {
    plan_type.is_some_and(|raw| {
        let lower = raw.trim().to_ascii_lowercase();
        lower == "pro" || lower.starts_with("pro")
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ResetBucket {
    DaysHours(i64, i64),
    HoursMins(i64, i64),
    Mins(i64),
}
impl ResetBucket {
    pub(crate) fn from_remaining_ms(remaining_ms: i64) -> (Self, i64) {
        if remaining_ms > DAY_MS {
            let total_hours = 1 + (remaining_ms - 1) / HOUR_MS;
            let wake = 1 + (remaining_ms - 1) % HOUR_MS;
            return (Self::DaysHours(total_hours / 24, total_hours % 24), wake);
        }
        let total_mins = 1 + (remaining_ms - 1) / 60_000;
        let wake = 1 + (remaining_ms - 1) % 60_000;
        let bucket = if total_mins >= 1440 {
            Self::DaysHours(1, 0)
        } else if total_mins >= 60 {
            Self::HoursMins(total_mins / 60, total_mins % 60)
        } else {
            Self::Mins(total_mins)
        };
        (bucket, wake)
    }
    fn format(self, lang: Language) -> String {
        match (self, lang) {
            (Self::DaysHours(d, 0), Language::ZhCn) => format!("{d}天"),
            (Self::DaysHours(d, h), Language::ZhCn) => format!("{d}天{h}时"),
            (Self::DaysHours(d, 0), Language::EnUs) => format!("{d}d"),
            (Self::DaysHours(d, h), Language::EnUs) => format!("{d}d {h}h"),
            (Self::HoursMins(h, 0), Language::ZhCn) => format!("{h}小时"),
            (Self::HoursMins(h, m), Language::ZhCn) => format!("{h}时{m}分"),
            (Self::HoursMins(h, 0), Language::EnUs) => format!("{h}h"),
            (Self::HoursMins(h, m), Language::EnUs) => format!("{h}h {m}m"),
            (Self::Mins(m), Language::ZhCn) => format!("{m}分钟"),
            (Self::Mins(m), Language::EnUs) => format!("{m} min"),
        }
    }
}

pub fn format_reset_duration(remaining_ms: i64, lang: Language) -> String {
    if remaining_ms <= 0 {
        return localized(lang, "0分钟", "0 min").into();
    }
    ResetBucket::from_remaining_ms(remaining_ms).0.format(lang)
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Quota {
    Active {
        remaining_pct: f64,
        bucket: Option<ResetBucket>,
    },
    Expired,
    LastKnown(f64),
    Restricted,
    Missing,
}
impl Quota {
    pub(crate) fn percent(&self) -> String {
        match self {
            Self::Active { remaining_pct, .. } | Self::LastKnown(remaining_pct) => format!("{remaining_pct:.0}%"),
            _ => "—".into(),
        }
    }
    pub(crate) fn short_duration(&self, lang: Language) -> Option<String> {
        match self {
            Self::Active { bucket, .. } => bucket.map(|b| b.format(lang)),
            _ => None,
        }
    }
    pub(crate) fn tone(&self, default_ink: Rgba, palette: &ThemePalette) -> Rgba {
        match self {
            Self::Active { remaining_pct, .. } if *remaining_pct <= 10. => palette.danger,
            Self::Active { remaining_pct, .. } if *remaining_pct <= 25. => palette.warn,
            Self::Expired | Self::LastKnown(_) => palette.warn,
            _ => default_ink,
        }
    }
}

pub(crate) fn count(value: Option<u64>) -> String {
    value
        .map(|n| match n {
            1_000_000_000.. => format!("{:.1}B", n as f64 / 1e9),
            1_000_000.. => format!("{:.1}M", n as f64 / 1e6),
            10_000.. => format!("{:.1}K", n as f64 / 1e3),
            _ => n.to_string(),
        })
        .unwrap_or_else(|| "—".into())
}

pub(crate) fn format_today(tokens: Option<u64>, coverage: Coverage) -> String {
    let mut text = count(tokens);
    if text != "—" && coverage == Coverage::Partial {
        text.insert(0, '≥');
    }
    text
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TaskbarProvider {
    Gpt,
    Antigravity,
}
impl TaskbarProvider {
    fn ring_colors(self, palette: &ThemePalette) -> (Rgba, Rgba) {
        match self {
            Self::Gpt => (palette.ring_gpt_primary, palette.ring_gpt_secondary),
            Self::Antigravity => (palette.ring_ag_primary, palette.ring_ag_secondary),
        }
    }
    fn brand_color(self, palette: &ThemePalette) -> Rgba {
        self.ring_colors(palette).0
    }
}

#[derive(Clone, PartialEq, Debug)]
struct TaskbarSlot {
    provider: TaskbarProvider,
    hide_five_hour: bool,
    five_hour: Quota,
    weekly: Quota,
    today: String,
}
impl TaskbarSlot {
    fn primary_quota(&self) -> &Quota {
        if self.hide_five_hour {
            &self.weekly
        } else if matches!(self.five_hour, Quota::Active { .. }) {
            &self.five_hour
        } else if matches!(self.weekly, Quota::Active { .. }) {
            &self.weekly
        } else if !matches!(self.five_hour, Quota::Missing) {
            &self.five_hour
        } else {
            &self.weekly
        }
    }
    fn headline(&self, lang: Language) -> String {
        let q = self.primary_quota();
        match q {
            Quota::Active { .. } => match q.short_duration(lang) {
                Some(dur) => format!("{} · {dur}", q.percent()),
                None => q.percent(),
            },
            Quota::LastKnown(_) => format!("{} {}", localized(lang, "上次", "Last"), q.percent()),
            Quota::Expired => localized(lang, "待新活动", "Expired").into(),
            Quota::Restricted => localized(lang, "受限", "Limited").into(),
            Quota::Missing => "—".into(),
        }
    }
    fn headline_color(&self, palette: &ThemePalette) -> Rgba {
        let q = self.primary_quota();
        match q {
            Quota::Active { .. } => q.tone(palette.text_primary, palette),
            Quota::Expired | Quota::LastKnown(_) => palette.warn,
            Quota::Restricted | Quota::Missing => palette.text_muted,
        }
    }
    fn subline(&self, lang: Language) -> String {
        format!("{} {}", localized(lang, "今日", "Today"), self.today)
    }
}

fn select_antigravity_taskbar_group<'a>(
    bars: &'a [tokenpulse_core_domain::dto::QuotaBarDto],
    updated: i64,
    now: i64,
) -> (
    Option<&'a tokenpulse_core_domain::dto::QuotaBarDto>,
    Option<&'a tokenpulse_core_domain::dto::QuotaBarDto>,
) {
    struct Group<'a> {
        label_lower: String,
        device: Option<&'a str>,
        five_hour: Option<&'a tokenpulse_core_domain::dto::QuotaBarDto>,
        weekly: Option<&'a tokenpulse_core_domain::dto::QuotaBarDto>,
    }
    let mut groups: Vec<Group<'a>> = Vec::new();
    for bar in bars {
        if !matches!(
            bar.period_kind,
            QuotaPeriodKind::FiveHour | QuotaPeriodKind::Weekly
        ) {
            continue;
        }
        if !matches!(
            bar.state,
            QuotaWindowState::Active { .. }
                | QuotaWindowState::AwaitingNewActivity { .. }
                | QuotaWindowState::PlanRestricted { .. }
        ) {
            continue;
        }
        let label_lower = bar.target_label.trim().to_ascii_lowercase();
        let device = bar.source_device_name.as_deref();
        let group = if let Some(existing) = groups
            .iter_mut()
            .find(|g| g.label_lower == label_lower && g.device == device)
        {
            existing
        } else {
            groups.push(Group {
                label_lower,
                device,
                five_hour: None,
                weekly: None,
            });
            groups.last_mut().unwrap()
        };
        match bar.period_kind {
            QuotaPeriodKind::FiveHour if group.five_hour.is_none() => group.five_hour = Some(bar),
            QuotaPeriodKind::Weekly if group.weekly.is_none() => group.weekly = Some(bar),
            _ => {}
        }
    }
    if groups.is_empty() {
        return (None, None);
    }
    let live_remaining = |bar: &tokenpulse_core_domain::dto::QuotaBarDto| match bar.state {
        QuotaWindowState::Active {
            remaining_pct,
            resets_in_ms,
            ..
        } if (0.0..=100.0).contains(&remaining_pct)
            && resets_in_ms.is_none_or(|ms| updated.saturating_add(ms) > now) =>
        {
            Some(remaining_pct)
        }
        _ => None,
    };
    let group_min_remaining = |g: &Group<'a>| {
        [g.five_hour, g.weekly]
            .into_iter()
            .flatten()
            .filter_map(live_remaining)
            .reduce(f64::min)
    };
    if let Some(gemini) = groups
        .iter()
        .find(|g| g.label_lower == "gemini models" && group_min_remaining(g).is_some())
        .or_else(|| groups.iter().find(|g| g.label_lower == "gemini models"))
    {
        return (gemini.five_hour, gemini.weekly);
    }
    if groups.len() == 1 {
        return (groups[0].five_hour, groups[0].weekly);
    }
    let chosen = groups
        .iter()
        .min_by(|a, b| match (group_min_remaining(a), group_min_remaining(b)) {
            (Some(x), Some(y)) => x.total_cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        })
        .unwrap();
    (chosen.five_hour, chosen.weekly)
}

#[derive(Clone, PartialEq, Debug)]
struct Frame {
    theme: Theme,
    lang: Language,
    opacity: u32,
    taskbar_slots: Vec<TaskbarSlot>,
}
impl Frame {
    fn layout_dip(&self) -> (i32, i32, i32, i32, f32) {
        let slots = self.taskbar_slots.len().max(1) as i32;
        let sw = TASKBAR_PAD_X * 2
            + slots * TASKBAR_SLOT_WIDTH
            + (slots - 1) * TASKBAR_DIVIDER_ZONE;
        (sw + 2, 38, sw, 36, 8.)
    }
    fn size_dip(&self) -> (i32, i32) {
        let (w, h, _, _, _) = self.layout_dip();
        (w, h)
    }
}

#[derive(Clone)]
struct Model {
    taskbar_position: TaskbarPosition,
    theme: Theme,
    lang: Language,
    opacity: u32,
    snapshot: Option<OverlaySnapshotDto>,
    ag: Option<u64>,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            taskbar_position: TaskbarPosition::Right,
            theme: Theme::Light,
            lang: Language::ZhCn,
            opacity: 90,
            snapshot: None,
            ag: None,
        }
    }
}
pub(crate) fn eval_quota(
    bar: &tokenpulse_core_domain::dto::QuotaBarDto,
    updated: i64,
    now: i64,
    wake: &mut Option<u32>,
    show_last: bool,
) -> Quota {
    match bar.state {
        QuotaWindowState::Active {
            remaining_pct,
            resets_in_ms,
            ..
        } if (0.0..=100.0).contains(&remaining_pct) => {
            let reset_at = resets_in_ms.map(|ms| updated.saturating_add(ms));
            let remaining = reset_at.map(|end| end.saturating_sub(now));
            if remaining.is_some_and(|ms| ms <= 0) {
                return if show_last { Quota::LastKnown(remaining_pct) } else { Quota::Expired };
            }
            let mut bucket = None;
            if let Some(ms) = remaining {
                let (b, dur_wake) = ResetBucket::from_remaining_ms(ms);
                let delay = dur_wake.clamp(1, i32::MAX.into()) as u32;
                *wake = Some(wake.map_or(delay, |prev: u32| prev.min(delay)));
                bucket = Some(b);
            }
            Quota::Active {
                remaining_pct,
                bucket,
            }
        }
        QuotaWindowState::AwaitingNewActivity { last_used_pct: Some(used), .. }
            if show_last && (0.0..=100.0).contains(&used) => Quota::LastKnown(100. - used),
        QuotaWindowState::AwaitingNewActivity { .. } => Quota::Expired,
        QuotaWindowState::PlanRestricted { .. } => Quota::Restricted,
        _ => Quota::Missing,
    }
}

impl Model {
    fn frame(&self, now: i64) -> (Frame, Option<u32>) {
        let snapshot = self.snapshot.as_ref();
        let mut wake = None;
        let updated = snapshot.map_or(now, |dto| dto.updated_at_ms);
        let mut taskbar_slots = Vec::new();
        let codex_enabled = snapshot.map_or(true, |dto| dto.codex_enabled);
        let ag_enabled = snapshot.map_or(true, |dto| dto.antigravity_enabled);
        let show_ag = ag_enabled || !codex_enabled;
        if show_ag {
            let (ag_5h_bar, ag_7d_bar) = snapshot.map_or((None, None), |dto| {
                select_antigravity_taskbar_group(&dto.antigravity, updated, now)
            });
            let ag_hide_5h = is_pro_plan(
                snapshot.and_then(|dto| dto.antigravity_plan_type.as_deref()),
            ) || (ag_5h_bar.is_none() && ag_7d_bar.is_some());
            let five_hour = if ag_hide_5h {
                Quota::Missing
            } else {
                ag_5h_bar.map_or(Quota::Missing, |bar| eval_quota(bar, updated, now, &mut wake, true))
            };
            let weekly = ag_7d_bar.map_or(Quota::Missing, |bar| eval_quota(bar, updated, now, &mut wake, true));
            let ag_today = snapshot.map_or_else(
                || count(self.ag),
                |dto| {
                    format_today(
                        dto.antigravity_today_tokens.or(self.ag),
                        dto.antigravity_today_coverage,
                    )
                },
            );
            taskbar_slots.push(TaskbarSlot {
                provider: TaskbarProvider::Antigravity,
                hide_five_hour: ag_hide_5h,
                five_hour,
                weekly,
                today: ag_today,
            });
        }
        if codex_enabled {
            let gpt_5h_bar = snapshot.and_then(|dto| {
                dto.codex.iter().find(|bar| {
                    bar.period_kind == QuotaPeriodKind::FiveHour
                        && !matches!(
                            bar.state,
                            QuotaWindowState::NoData | QuotaWindowState::PlanRestricted { .. }
                        )
                })
            });
            let gpt_long_bar = snapshot.and_then(|dto| {
                let valid = |bar: &&tokenpulse_core_domain::dto::QuotaBarDto| {
                    !matches!(
                        bar.state,
                        QuotaWindowState::NoData | QuotaWindowState::PlanRestricted { .. }
                    )
                };
                dto.codex
                    .iter()
                    .find(|bar| bar.period_kind == QuotaPeriodKind::Weekly && valid(bar))
                    .or_else(|| {
                        dto.codex
                            .iter()
                            .filter(|bar| {
                                matches!(bar.period_kind, QuotaPeriodKind::Unknown(_)) && valid(bar)
                            })
                            .max_by_key(|bar| bar.period_kind.duration_minutes().unwrap_or(0))
                    })
            });
            let gpt_hide_5h = is_pro_plan(snapshot.and_then(|dto| dto.codex_plan_type.as_deref()))
                || (gpt_5h_bar.is_none() && gpt_long_bar.is_some());
            let five_hour = if gpt_hide_5h {
                Quota::Missing
            } else {
                gpt_5h_bar.map_or(Quota::Missing, |bar| eval_quota(bar, updated, now, &mut wake, false))
            };
            let weekly = gpt_long_bar.map_or(Quota::Missing, |bar| eval_quota(bar, updated, now, &mut wake, false));
            let gpt_today = snapshot.map_or_else(
                || "—".into(),
                |dto| format_today(dto.codex_today_tokens, dto.codex_today_coverage),
            );
            taskbar_slots.push(TaskbarSlot {
                provider: TaskbarProvider::Gpt,
                hide_five_hour: gpt_hide_5h,
                five_hour,
                weekly,
                today: gpt_today,
            });
        }
        (
            Frame {
                theme: self.theme,
                lang: self.lang,
                opacity: self.opacity,
                taskbar_slots,
            },
            wake,
        )
    }
}

fn dirty(last: Option<&Frame>, next: &Frame) -> bool {
    last != Some(next)
}

pub(crate) unsafe fn d3d(kind: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut device = None;
    D3D11CreateDevice(
        None,
        kind,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        None,
        D3D11_SDK_VERSION,
        Some(&mut device),
        None,
        None,
    )?;
    device.ok_or(Error::from_hresult(E_POINTER))
}

pub(crate) fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

struct Renderer {
    context: ID2D1DeviceContext,
    chain: IDXGISwapChain1,
    composition: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    effect: IDCompositionEffectGroup,
    opacity: Cell<Option<f32>>,
    brush: ID2D1SolidColorBrush,
    formats: Vec<IDWriteTextFormat>,
}
impl Renderer {
    unsafe fn new(
        device: &ID3D11Device,
        hwnd: HWND,
        width: u32,
        height: u32,
        dpi: u32,
    ) -> Result<Self> {
        let dxgi: IDXGIDevice = device.cast()?;
        let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
        let chain = factory.CreateSwapChainForComposition(
            device,
            &DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            },
            None,
        )?;
        let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let context = factory
            .CreateDevice(&dxgi)?
            .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        let surface: IDXGISurface = chain.GetBuffer(0)?;
        let bitmap = context.CreateBitmapFromDxgiSurface(
            &surface,
            Some(&D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                ..Default::default()
            }),
        )?;
        context.SetTarget(&bitmap);
        context.SetDpi(dpi as f32, dpi as f32);
        context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let composition: IDCompositionDesktopDevice = DCompositionCreateDevice2(&dxgi)?;
        let target = composition.CreateTargetForHwnd(hwnd, true)?;
        let visual = composition.CreateVisual()?;
        let effect = composition.CreateEffectGroup()?;

        visual.SetEffect(&effect)?;
        visual.SetContent(&chain)?;
        target.SetRoot(&visual)?;
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut formats = Vec::new();
        for (family, locale) in [
            (w!("Segoe UI"), w!("en-US")),
            (w!("Microsoft YaHei UI"), w!("zh-CN")),
        ] {
            for (size, weight) in [
                (10.5, DWRITE_FONT_WEIGHT_NORMAL),
                (11.5, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            ] {
                let format = write.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    locale,
                )?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
                formats.push(format);
            }
        }
        let brush = solid_brush(&context.cast()?)?;
        Ok(Self {
            context,
            chain,
            composition,
            _target: target,
            effect,
            opacity: Cell::new(None),
            brush,
            formats,
        })
    }
}

#[repr(C)]
struct BrushVtablePrefix {
    resource: ID2D1Resource_Vtbl,
    bitmap_methods: [usize; 4],
    create_solid: unsafe extern "system" fn(
        *mut c_void,
        *const D2D1_COLOR_F,
        *const c_void,
        *mut *mut c_void,
    ) -> HRESULT,
}
const _: () = assert!(
    size_of::<BrushVtablePrefix>()
        == std::mem::offset_of!(ID2D1RenderTarget_Vtbl, CreateGradientStopCollection)
);
pub(crate) unsafe fn solid_brush(target: &ID2D1RenderTarget) -> Result<ID2D1SolidColorBrush> {
    let prefix = &*(target.vtable() as *const ID2D1RenderTarget_Vtbl).cast::<BrushVtablePrefix>();
    let mut brush = std::ptr::null_mut();
    (prefix.create_solid)(
        target.as_raw(),
        &D2D1_COLOR_F::default(),
        std::ptr::null(),
        &mut brush,
    )
    .ok()?;
    if brush.is_null() {
        return Err(Error::from_hresult(E_POINTER));
    }
    Ok(ID2D1SolidColorBrush::from_raw(brush))
}

struct Canvas<'a> {
    rt: ID2D1RenderTarget,
    brush: &'a ID2D1SolidColorBrush,
    formats: &'a [IDWriteTextFormat],
}
impl Canvas<'_> {
    unsafe fn ink(&self, [r, g, b, a]: Rgba) {
        self.brush.SetColor(&D2D1_COLOR_F { r, g, b, a });
    }
    unsafe fn round(&self, area: D2D_RECT_F, radius: f32, color: Rgba) {
        self.ink(color);
        self.rt.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: area,
                radiusX: radius,
                radiusY: radius,
            },
            self.brush,
        );
    }
    unsafe fn text(&self, text: &str, area: D2D_RECT_F, size: usize, color: Rgba) {
        self.ink(color);
        self.rt.DrawText(
            &text.encode_utf16().collect::<Vec<_>>(),
            &self.formats[size],
            &area,
            self.brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
    unsafe fn ring_at(
        &self,
        cx: f32,
        cy: f32,
        radius: f32,
        stroke: f32,
        quota: &Quota,
        ink: Rgba,
        p: &ThemePalette,
    ) {
        draw_ring_on(&self.rt, self.brush, cx, cy, radius, stroke, quota, ink, p);
    }
}

pub(crate) unsafe fn draw_ring_on(
    rt: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    radius: f32,
    stroke: f32,
    quota: &Quota,
    ink: Rgba,
    p: &ThemePalette,
) {
    let set_ink = |[r, g, b, a]: Rgba| {
        brush.SetColor(&D2D1_COLOR_F { r, g, b, a });
    };
    let ellipse = D2D1_ELLIPSE {
        point: D2D_POINT_2F { x: cx, y: cy },
        radiusX: radius,
        radiusY: radius,
    };
    set_ink(if *quota == Quota::Expired {
        p.warn
    } else {
        p.track
    });
    rt.DrawEllipse(&ellipse, brush, stroke, None);
    if let Quota::Active { remaining_pct, .. } | Quota::LastKnown(remaining_pct) = quota {
        set_ink(quota.tone(ink, p));
        let angle = (*remaining_pct as f32 / 100.) * std::f32::consts::TAU;
        let steps = (angle * radius).ceil() as u32;
        let point = |index: u32| {
            let phase = angle * index as f32 / steps as f32;
            D2D_POINT_2F {
                x: cx + phase.sin() * radius,
                y: cy - phase.cos() * radius,
            }
        };
        if steps > 0 {
            for index in [0, steps] {
                rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: point(index),
                        radiusX: stroke / 2.,
                        radiusY: stroke / 2.,
                    },
                    brush,
                );
            }
        }
        for index in 0..steps {
            rt.DrawLine(point(index), point(index + 1), brush, stroke, None);
        }
    }
}

impl Renderer {
    unsafe fn draw(&self, frame: &Frame) -> Result<()> {
        let rt: ID2D1RenderTarget = self.context.cast()?;
        let palette = ThemePalette::for_theme(frame.theme);
        let offset = if frame.lang == Language::ZhCn { 2 } else { 0 };
        let panel = Canvas {
            rt,
            brush: &self.brush,
            formats: &self.formats[offset..],
        };
        let opacity = (frame.opacity.max(85) as f32) / 100.;
        match self.opacity.get() {
            Some(previous) if previous != opacity => {
                let fade = self.composition.CreateAnimation()?;
                fade.AddCubic(0., previous, (opacity - previous) / 0.16, 0., 0.)?;
                fade.End(0.16, opacity)?;
                self.effect.SetOpacity(&fade)?;
            }
            None => self.effect.SetOpacity2(opacity)?,
            _ => {}
        }
        self.opacity.set(Some(opacity));
        panel.rt.BeginDraw();
        panel.rt.Clear(Some(&D2D1_COLOR_F::default()));

        let (width, height, sw, sh, radius) = frame.layout_dip();
        let left = (width - sw) as f32 / 2.;
        let top = (height - sh) as f32 / 2.;
        let area = rect(
            left + 0.5,
            top + 0.5,
            left + sw as f32 - 0.5,
            top + sh as f32 - 0.5,
        );
        panel.round(area, radius, palette.bg_overlay);
        panel.ink(palette.border_subtle);
        panel.rt.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: area,
                radiusX: radius,
                radiusY: radius,
            },
            panel.brush,
            1.,
            None,
        );

        let cy = height as f32 / 2.;
        for (idx, slot) in frame.taskbar_slots.iter().enumerate() {
            let slot_x = left
                + TASKBAR_PAD_X as f32
                + idx as f32 * (TASKBAR_SLOT_WIDTH + TASKBAR_DIVIDER_ZONE) as f32;
            if idx > 0 {
                let div_x = slot_x - (TASKBAR_DIVIDER_ZONE as f32 / 2.);
                panel.round(
                    rect(div_x - 0.5, top + 8., div_x + 0.5, top + sh as f32 - 8.),
                    0.,
                    palette.border_subtle,
                );
            }
            let cx = slot_x + 13.0;
            let (ring_primary, ring_secondary) = slot.provider.ring_colors(&palette);
            if slot.hide_five_hour {
                panel.ring_at(cx, cy, 10.6, 3.0, &slot.weekly, ring_primary, &palette);
            } else {
                panel.ring_at(cx, cy, 11.2, 2.6, &slot.five_hour, ring_primary, &palette);
                panel.ring_at(cx, cy, 6.8, 2.4, &slot.weekly, ring_secondary, &palette);
            }
            let text_x = slot_x + 33.0;
            let text_right = slot_x + TASKBAR_SLOT_WIDTH as f32;
            let headline = slot.headline(frame.lang);
            let headline_color = slot.headline_color(&palette);
            panel.text(&headline, rect(text_x, 2.5, text_right, 19.5), 1, headline_color);

            let brand = slot.provider.brand_color(&palette);
            panel.ink(brand);
            panel.rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: text_x + 2.5,
                        y: 27.2,
                    },
                    radiusX: 2.2,
                    radiusY: 2.2,
                },
                panel.brush,
            );
            let subline = slot.subline(frame.lang);
            panel.text(
                &subline,
                rect(text_x + 8.5, 19.5, text_right, 35.5),
                0,
                palette.text_secondary,
            );
        }

        panel.rt.EndDraw(None, None)?;
        self.chain.Present(1, DXGI_PRESENT(0)).ok()?;
        self.composition.Commit()
    }
}

const CLASS: windows::core::PCWSTR = w!("TokenPulse.Overlay.1");
const COUNTDOWN: usize = 1;
const TASKBAR_GUARD: usize = 2;
const HOVER_ENTER_TIMER: usize = 3;
const HOVER_LEAVE_TIMER: usize = 4;
const HOVER_ENTER_DELAY_MS: u32 = 140;
const HOVER_LEAVE_DELAY_MS: u32 = 200;
thread_local! {static WINDOWS:RefCell<HashMap<usize,Weak<Shared>>>=RefCell::new(HashMap::new());}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}
fn window_rect(hwnd: HWND) -> Result<RECT> {
    let mut area = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut area)? }
    Ok(area)
}
fn work_area(area: RECT) -> Result<RECT> {
    unsafe {
        let monitor = MonitorFromRect(&area, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info).ok()?;
        Ok(info.rcWork)
    }
}
pub(crate) fn taskbar_geometry() -> Option<(HWND, RECT, Option<RECT>, bool)> {
    unsafe {
        let taskbar = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        let visible = IsWindowVisible(taskbar).as_bool();
        let mut tb_rect = RECT::default();
        GetWindowRect(taskbar, &mut tb_rect).ok()?;
        let monitor = MonitorFromRect(&tb_rect, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let auto_hidden = if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let h = tb_rect.bottom - tb_rect.top;
            h <= 6 || tb_rect.top >= info.rcMonitor.bottom - 4
        } else {
            false
        };
        let tray_rect = FindWindowExW(taskbar, None, w!("TrayNotifyWnd"), None)
            .ok()
            .and_then(|tray| {
                let mut r = RECT::default();
                GetWindowRect(tray, &mut r).ok().map(|()| r)
            });
        Some((taskbar, tb_rect, tray_rect, visible && !auto_hidden))
    }
}
fn fullscreen_active() -> bool {
    unsafe {
        SHQueryUserNotificationState().is_ok_and(|state| {
            matches!(
                state,
                QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
            )
        })
    }
}
fn is_window_above(candidate: HWND, reference: HWND) -> bool {
    unsafe {
        let mut current = GetWindow(reference, GW_HWNDPREV).ok();
        let mut steps = 0;
        while let Some(hwnd) = current {
            if hwnd == candidate {
                return true;
            }
            steps += 1;
            if steps > 64 {
                break;
            }
            current = GetWindow(hwnd, GW_HWNDPREV).ok();
        }
        false
    }
}

fn compute_taskbar_x(
    tb_left: i32,
    tb_right: i32,
    tray_left: Option<i32>,
    width: i32,
    gap: i32,
    pad: i32,
    position: TaskbarPosition,
    offset_x: Option<i32>,
) -> (i32, i32, i32) {
    let right_bound = match tray_left {
        Some(tr_left) if tr_left > tb_left + width + gap => tr_left - width - gap,
        _ => tb_right - width - gap,
    };
    let min_x = tb_left + pad;
    let max_x = right_bound.max(min_x);
    let x = match offset_x {
        Some(offset) => tb_left.saturating_add(offset).clamp(min_x, max_x),
        None => match position {
            TaskbarPosition::Left => min_x,
            TaskbarPosition::Right => max_x,
        },
    };
    (x, min_x, max_x)
}

#[derive(Default)]
struct Graphics {
    renderer: Option<Renderer>,
    surface: (i32, i32, u32),
    last: Option<Frame>,
}
struct Shared {
    hwnd: HWND,
    model: RefCell<Model>,
    graphics: RefCell<Graphics>,
    popover: RefCell<Option<PopoverWindow>>,
    popover_sm: RefCell<PopoverStateMachine>,
    visible: Cell<bool>,
    fullscreen_hidden: Cell<bool>,
    dpi: Cell<u32>,
    scale: Cell<u32>,
    count: Cell<u64>,
    drag: Cell<Option<(POINT, RECT)>>,
    moved: Cell<bool>,
    timer: Cell<bool>,
    taskbar_timer: Cell<bool>,
    hover_enter_timer: Cell<bool>,
    hover_leave_timer: Cell<bool>,
    tracking_bar_leave: Cell<bool>,
    taskbar_offset_x: Cell<Option<i32>>,
    owner_taskbar: Cell<isize>,
    win_event_hook: Cell<isize>,
    taskbar_created_msg: Cell<u32>,
    action_host: Cell<Option<(HWND, u32)>>,
    error: RefCell<Option<Error>>,
}
impl Shared {
    fn effective_dpi(&self) -> u32 {
        ((u64::from(self.dpi.get()) * u64::from(self.scale.get()) + 50) / 100)
            .clamp(1, u32::MAX.into()) as u32
    }
    fn px(&self, dip: i32) -> i32 {
        OverlayGeometry::dip_to_px(dip, self.effective_dpi())
    }
    fn post_action(&self, action: usize) {
        if let Some((host, msg)) = self.action_host.get() {
            unsafe {
                let _ = PostMessageW(host, msg, WPARAM(action), LPARAM(0));
            }
        }
    }
    fn cancel_timer(&self) {
        if self.timer.replace(false) {
            unsafe {
                let _ = KillTimer(self.hwnd, COUNTDOWN);
            }
        }
    }
    fn cancel_hover_enter_timer(&self) {
        if self.hover_enter_timer.replace(false) {
            unsafe {
                let _ = KillTimer(self.hwnd, HOVER_ENTER_TIMER);
            }
        }
    }
    fn arm_hover_enter_timer(&self) {
        self.cancel_hover_enter_timer();
        if unsafe { SetTimer(self.hwnd, HOVER_ENTER_TIMER, HOVER_ENTER_DELAY_MS, None) } != 0 {
            self.hover_enter_timer.set(true);
        }
    }
    fn cancel_hover_leave_timer(&self) {
        if self.hover_leave_timer.replace(false) {
            unsafe {
                let _ = KillTimer(self.hwnd, HOVER_LEAVE_TIMER);
            }
        }
    }
    fn arm_hover_leave_timer(&self) {
        self.cancel_hover_leave_timer();
        if unsafe { SetTimer(self.hwnd, HOVER_LEAVE_TIMER, HOVER_LEAVE_DELAY_MS, None) } != 0 {
            self.hover_leave_timer.set(true);
        }
    }
    fn hide_popover_window(&self) {
        if let Some(pop) = self.popover.borrow().as_ref() {
            pop.hide();
        }
    }
    fn sync_popover(&self, sampled_at: i64, ensure_visible: bool) -> Result<Option<u32>> {
        let (is_visible, is_pinned) = {
            let sm = self.popover_sm.borrow();
            (sm.is_visible(), sm.is_pinned())
        };
        if !self.visible.get() || self.fullscreen_hidden.get() || !is_visible {
            self.hide_popover_window();
            return Ok(None);
        }
        let (pop_frame, pop_wake) = {
            let model = self.model.borrow();
            build_popover_frame(
                model.snapshot.as_ref(),
                model.ag,
                model.theme,
                model.lang,
                is_pinned,
                sampled_at,
            )
        };
        if self.popover.borrow().is_none() {
            *self.popover.borrow_mut() = Some(PopoverWindow::create(self.hwnd)?);
        }
        let anchor = window_rect(self.hwnd)?;
        if let Some(pop) = self.popover.borrow().as_ref() {
            pop.render_and_place(&pop_frame, anchor, self.effective_dpi(), ensure_visible)?;
        }
        Ok(pop_wake)
    }
    fn apply_popover_action(&self, action: PopoverAction) -> Result<()> {
        match action {
            PopoverAction::None => Ok(()),
            PopoverAction::Hide => {
                self.hide_popover_window();
                Ok(())
            }
            PopoverAction::Show | PopoverAction::Update => self.render(),
        }
    }
    fn sync_taskbar_owner(&self, taskbar: Option<HWND>) {
        let want = taskbar.map_or(0, |h| h.0 as isize);
        if self.owner_taskbar.get() != want {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_HWNDPARENT, want);
            }
            self.owner_taskbar.set(want);
        }
    }
    fn update_taskbar_timer(&self) {
        let want = self.visible.get();
        if want && !self.taskbar_timer.get() {
            if unsafe { SetTimer(self.hwnd, TASKBAR_GUARD, 1500, None) } != 0 {
                self.taskbar_timer.set(true);
            }
        } else if !want && self.taskbar_timer.replace(false) {
            unsafe {
                let _ = KillTimer(self.hwnd, TASKBAR_GUARD);
            }
        }
        if want && self.win_event_hook.get() == 0 {
            let hook = unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(foreground_hook_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if !hook.is_invalid() {
                self.win_event_hook.set(hook.0 as isize);
            }
        } else if !want {
            let raw = self.win_event_hook.replace(0);
            if raw != 0 {
                unsafe {
                    let _ = UnhookWinEvent(HWINEVENTHOOK(raw as _));
                }
            }
        }
    }
    fn compute_taskbar_pos(&self, width: i32, height: i32) -> Option<(i32, i32, bool)> {
        let (_, tb, tray, shown) = taskbar_geometry()?;
        let gap = self.px(8);
        let pad = self.px(6);
        let position = self.model.borrow().taskbar_position;
        let (x, _, _) = compute_taskbar_x(
            tb.left,
            tb.right,
            tray.map(|tr| tr.left),
            width,
            gap,
            pad,
            position,
            self.taskbar_offset_x.get(),
        );
        let y = tb.top + ((tb.bottom - tb.top) - height) / 2;
        Some((x, y, shown))
    }
    fn apply_region_and_pos(&self, frame: &Frame, fallback_x: i32, fallback_y: i32) -> Result<()> {
        let (wd, hd, sw, sh, radius) = frame.layout_dip();
        let (width, height) = (self.px(wd), self.px(hd));
        self.sync_taskbar_owner(taskbar_geometry().map(|g| g.0));
        let (left, top) = if let Some((tx, ty, _)) = self.compute_taskbar_pos(width, height) {
            (tx, ty)
        } else {
            let area = work_area(RECT {
                left: fallback_x,
                top: fallback_y,
                right: fallback_x.saturating_add(width),
                bottom: fallback_y.saturating_add(height),
            })?;
            clamp_to_visible_monitors(fallback_x, fallback_y, width, height, &[area])
        };
        unsafe {
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                left,
                top,
                width,
                height,
                SWP_NOACTIVATE,
            )?;
            let dx = self.px((wd - sw) / 2);
            let dy = self.px((hd - sh) / 2);
            let diameter = self.px((radius * 2.).round() as i32);
            let region =
                CreateRoundRectRgn(dx, dy, width - dx + 1, height - dy + 1, diameter, diameter);
            if region.is_invalid() {
                return Err(Error::from_win32());
            }
            if SetWindowRgn(self.hwnd, region, true) == 0 {
                let err = Error::from_win32();
                let _ = DeleteObject(region);
                return Err(err);
            }
        }
        Ok(())
    }
    fn guard_taskbar(&self) {
        if !self.visible.get() {
            return;
        }
        let (wd, hd) = self.model.borrow().frame(now_ms()).0.size_dip();
        let (width, height) = (self.px(wd), self.px(hd));
        let should_hide = fullscreen_active();
        let geom = taskbar_geometry();
        self.sync_taskbar_owner(geom.as_ref().map(|g| g.0));
        let visible_bar = geom.as_ref().is_some_and(|g| g.3);
        if should_hide || !visible_bar {
            if !self.fullscreen_hidden.replace(true) {
                self.hide_popover_window();
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
            }
            return;
        }
        if let Some((x, y, _)) = self.compute_taskbar_pos(width, height) {
            let need_move = window_rect(self.hwnd)
                .map(|r| {
                    r.left != x
                        || r.top != y
                        || (r.right - r.left) != width
                        || (r.bottom - r.top) != height
                })
                .unwrap_or(true);
            let need_raise = geom
                .as_ref()
                .is_some_and(|(tb, _, _, _)| is_window_above(*tb, self.hwnd));
            if self.fullscreen_hidden.replace(false) {
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        x,
                        y,
                        width,
                        height,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
                if self.popover_sm.borrow().is_pinned() {
                    let _ = self.sync_popover(now_ms(), true);
                }
            } else if need_move {
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        x,
                        y,
                        width,
                        height,
                        SWP_NOACTIVATE,
                    );
                }
                if self.popover_sm.borrow().is_visible() {
                    let _ = self.sync_popover(now_ms(), true);
                }
            } else if need_raise {
                unsafe {
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }
    fn render(&self) -> Result<()> {
        self.cancel_timer();
        if !self.visible.get() {
            return Ok(());
        }
        let sampled_at = now_ms();
        let (frame, wake) = self.model.borrow().frame(sampled_at);
        let (width, height) = frame.size_dip();
        let px_w = self.px(width);
        let px_h = self.px(height);
        let surface = (px_w, px_h, self.effective_dpi());
        let mut graphics = self
            .graphics
            .try_borrow_mut()
            .map_err(|_| Error::from_hresult(ERROR_BUSY.to_hresult()))?;
        if graphics.surface != surface {
            if let Ok(cur) = window_rect(self.hwnd) {
                if cur.right - cur.left != px_w || cur.bottom - cur.top != px_h {
                    self.apply_region_and_pos(&frame, cur.left, cur.top)?;
                }
            }
            graphics.renderer = None;
            graphics.last = None;
            graphics.surface = surface;
        }
        if dirty(graphics.last.as_ref(), &frame) {
            for attempt in 0..2 {
                let result = (|| unsafe {
                    if graphics.renderer.is_none() {
                        let device =
                            d3d(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| d3d(D3D_DRIVER_TYPE_WARP))?;
                        graphics.renderer = Some(Renderer::new(
                            &device,
                            self.hwnd,
                            surface.0 as u32,
                            surface.1 as u32,
                            surface.2,
                        )?);
                    }
                    graphics
                        .renderer
                        .as_ref()
                        .ok_or(Error::from_hresult(E_UNEXPECTED))?
                        .draw(&frame)
                })();
                match result {
                    Ok(()) => {
                        graphics.last = Some(frame);
                        self.count.set(self.count.get().saturating_add(1));
                        break;
                    }
                    Err(err) => {
                        graphics.last = None;
                        graphics.renderer = None;
                        if attempt != 0
                            || !matches!(
                                err.code(),
                                DXGI_ERROR_DEVICE_REMOVED
                                    | DXGI_ERROR_DEVICE_RESET
                                    | D2DERR_RECREATE_TARGET
                            )
                        {
                            return Err(err);
                        }
                    }
                }
            }
        }
        let pop_wake = self.sync_popover(sampled_at, true)?;
        let combined_wake = match (wake, pop_wake) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if let Some(delay) = combined_wake {
            let deadline = sampled_at.saturating_add(delay.into());
            let delay = deadline.saturating_sub(now_ms()).clamp(1, i32::MAX.into()) as u32;
            if unsafe { SetTimer(self.hwnd, COUNTDOWN, delay, None) } == 0 {
                return Err(Error::from_win32());
            }
            self.timer.set(true);
        }
        Ok(())
    }
    fn layout(&self, fallback_x: i32, fallback_y: i32) -> Result<()> {
        let (frame, _) = self.model.borrow().frame(now_ms());
        self.apply_region_and_pos(&frame, fallback_x, fallback_y)?;
        self.render()
    }
    fn snap(&self) -> Result<()> {
        let position = self.model.borrow().taskbar_position;
        let area = window_rect(self.hwnd)?;
        if let Some((_, tb, tray, _)) = taskbar_geometry() {
            let w = area.right - area.left;
            let h = area.bottom - area.top;
            let gap = self.px(8);
            let pad = self.px(6);
            let (_, min_x, max_x) = compute_taskbar_x(
                tb.left,
                tb.right,
                tray.map(|tr| tr.left),
                w,
                gap,
                pad,
                position,
                None,
            );
            let anchor_x = match position {
                TaskbarPosition::Left => min_x,
                TaskbarPosition::Right => max_x,
            };
            let mut x = area.left.clamp(min_x, max_x);
            let y = tb.top + ((tb.bottom - tb.top) - h) / 2;
            let snap_tol = self.px(12);
            let next_offset = if (anchor_x - x).abs() <= snap_tol {
                x = anchor_x;
                None
            } else {
                Some(x.saturating_sub(tb.left))
            };
            self.taskbar_offset_x.set(next_offset);
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                )?;
            }
            self.post_action(OVERLAY_ACTION_MOVED);
            if self.popover_sm.borrow().is_visible() {
                let _ = self.sync_popover(now_ms(), true);
            }
        }
        Ok(())
    }
    fn drag_move(&self) -> Result<()> {
        if let Some((start, area)) = self.drag.get() {
            let mut point = POINT::default();
            unsafe { GetCursorPos(&mut point)? };
            let dx = point.x.saturating_sub(start.x);
            let dy = point.y.saturating_sub(start.y);
            if !self.moved.get()
                && dx.unsigned_abs() < self.px(4) as u32
                && dy.unsigned_abs() < self.px(4) as u32
            {
                return Ok(());
            }
            if !self.moved.replace(true) {
                self.cancel_hover_enter_timer();
                let action = self.popover_sm.borrow_mut().on_hide_hover_only();
                self.apply_popover_action(action)?;
            }
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    None,
                    area.left.saturating_add(dx),
                    area.top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
            }
        }
        Ok(())
    }
    fn handle(&self, msg: u32, wp: WPARAM, lp: LPARAM) -> Result<Option<LRESULT>> {
        unsafe {
            match msg {
                WM_MOUSEACTIVATE => {
                    return Ok(Some(LRESULT(MA_NOACTIVATE as isize)));
                }
                WM_DPICHANGED => {
                    self.dpi.set((wp.0 as u16 as u32).max(1));
                    if lp.0 != 0 {
                        let suggested = *(lp.0 as *const RECT);
                        self.layout(suggested.left, suggested.top)?;
                    }
                }
                WM_DISPLAYCHANGE => {
                    let area = window_rect(self.hwnd)?;
                    self.layout(area.left, area.top)?;
                }
                WM_TIMER if wp.0 == COUNTDOWN => {
                    self.render()?;
                }
                WM_TIMER if wp.0 == TASKBAR_GUARD => {
                    self.guard_taskbar();
                }
                WM_TIMER if wp.0 == HOVER_ENTER_TIMER => {
                    self.cancel_hover_enter_timer();
                    let action = self
                        .popover_sm
                        .borrow_mut()
                        .on_hover_enter_timer(self.drag.get().is_some());
                    self.apply_popover_action(action)?;
                }
                WM_TIMER if wp.0 == HOVER_LEAVE_TIMER => {
                    self.cancel_hover_leave_timer();
                    let in_zone = (|| -> bool {
                        let mut cursor = POINT::default();
                        if GetCursorPos(&mut cursor).is_err() {
                            return false;
                        }
                        let Ok(bar_rect) = window_rect(self.hwnd) else {
                            return false;
                        };
                        let pop_rect = self.popover.borrow().as_ref().and_then(PopoverWindow::rect);
                        cursor_in_hover_zone(cursor, bar_rect, pop_rect, self.px(6))
                    })();
                    let action = self.popover_sm.borrow_mut().on_hover_leave_timer(in_zone);
                    self.apply_popover_action(action)?;
                }
                WM_POPOVER_HOVER_ENTER => {
                    self.cancel_hover_leave_timer();
                    self.popover_sm.borrow_mut().on_popover_enter();
                }
                WM_POPOVER_HOVER_LEAVE => {
                    if self.popover_sm.borrow_mut().on_popover_leave() {
                        self.arm_hover_leave_timer();
                    }
                }
                WM_LBUTTONDOWN => {
                    let mut point = POINT::default();
                    GetCursorPos(&mut point)?;
                    self.drag.set(Some((point, window_rect(self.hwnd)?)));
                    self.moved.set(false);
                    SetCapture(self.hwnd);
                }
                WM_MOUSEMOVE => {
                    if self.drag.get().is_some() {
                        self.drag_move()?;
                    } else {
                        if !self.tracking_bar_leave.replace(true) {
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: self.hwnd,
                                dwHoverTime: 0,
                            };
                            let _ = TrackMouseEvent(&mut tme);
                        }
                        self.cancel_hover_leave_timer();
                        if self.popover_sm.borrow_mut().on_bar_enter(false)
                            && !self.hover_enter_timer.get()
                        {
                            self.arm_hover_enter_timer();
                        }
                    }
                }
                WM_MOUSELEAVE => {
                    self.tracking_bar_leave.set(false);
                    self.cancel_hover_enter_timer();
                    if self.popover_sm.borrow_mut().on_bar_leave() {
                        self.arm_hover_leave_timer();
                    }
                }
                WM_LBUTTONUP if self.drag.take().is_some() => {
                    ReleaseCapture()?;
                    if self.moved.get() {
                        self.snap()?;
                    } else {
                        self.cancel_hover_enter_timer();
                        self.cancel_hover_leave_timer();
                        let action = self.popover_sm.borrow_mut().on_bar_single_click();
                        self.apply_popover_action(action)?;
                    }
                }
                WM_CAPTURECHANGED => {
                    if self.drag.take().is_some() && self.moved.get() {
                        self.snap()?;
                    }
                }
                WM_LBUTTONDBLCLK => {
                    self.cancel_hover_enter_timer();
                    self.cancel_hover_leave_timer();
                    let action = self.popover_sm.borrow_mut().on_bar_double_click();
                    self.apply_popover_action(action)?;
                    self.post_action(OVERLAY_ACTION_OPEN_DETAIL);
                }
                WM_RBUTTONUP => {
                    self.cancel_hover_enter_timer();
                    let action = self.popover_sm.borrow_mut().on_hide_hover_only();
                    self.apply_popover_action(action)?;
                    self.post_action(OVERLAY_ACTION_CONTEXT_MENU);
                }
                WM_CLOSE => {
                    self.visible.set(false);
                    self.cancel_timer();
                    self.cancel_hover_enter_timer();
                    self.cancel_hover_leave_timer();
                    let _ = self.popover_sm.borrow_mut().on_force_hide();
                    self.hide_popover_window();
                    self.update_taskbar_timer();
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
                _ if self.taskbar_created_msg.get() != 0
                    && msg == self.taskbar_created_msg.get() =>
                {
                    self.owner_taskbar.set(0);
                    self.guard_taskbar();
                }
                _ => return Ok(None),
            }
            Ok(Some(LRESULT(0)))
        }
    }
}

unsafe extern "system" fn foreground_hook_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    let states: Vec<Rc<Shared>> = WINDOWS.with(|map| {
        map.borrow()
            .values()
            .filter_map(Weak::upgrade)
            .collect()
    });
    for state in states {
        state.guard_taskbar();
    }
}
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCDESTROY {
        WINDOWS.with(|map| map.borrow_mut().remove(&(hwnd.0 as usize)));
    }
    let state = WINDOWS.with(|map| map.borrow().get(&(hwnd.0 as usize)).and_then(Weak::upgrade));
    if let Some(state) = state {
        match state.handle(msg, wp, lp) {
            Ok(Some(value)) => return value,
            Err(err) => {
                *state.error.borrow_mut() = Some(err);
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

pub struct OverlayWindow {
    state: Rc<Shared>,
}
impl OverlayWindow {
    pub fn create() -> Result<Self> {
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let app_icon = LoadImageW(
                instance,
                windows::core::PCWSTR(1 as *const u16),
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE | LR_SHARED,
            )
            .map(|h| HICON(h.0))
            .unwrap_or_default();
            let class = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                hIcon: app_icon,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: CLASS,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(Error::from_win32());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                CLASS,
                w!("TokenPulse"),
                WS_POPUP,
                0,
                0,
                298,
                38,
                None,
                None,
                instance,
                None,
            )?;
            let state = Rc::new(Shared {
                hwnd,
                model: RefCell::new(Model::default()),
                graphics: RefCell::default(),
                popover: RefCell::new(None),
                popover_sm: RefCell::new(PopoverStateMachine::default()),
                visible: Cell::new(false),
                fullscreen_hidden: Cell::new(false),
                dpi: Cell::new(GetDpiForWindow(hwnd).max(1)),
                scale: Cell::new(100),
                count: Cell::new(0),
                drag: Cell::new(None),
                moved: Cell::new(false),
                timer: Cell::new(false),
                taskbar_timer: Cell::new(false),
                hover_enter_timer: Cell::new(false),
                hover_leave_timer: Cell::new(false),
                tracking_bar_leave: Cell::new(false),
                taskbar_offset_x: Cell::new(None),
                owner_taskbar: Cell::new(0),
                win_event_hook: Cell::new(0),
                taskbar_created_msg: Cell::new(RegisterWindowMessageW(w!("TaskbarCreated"))),
                action_host: Cell::new(None),
                error: RefCell::default(),
            });
            WINDOWS.with(|map| {
                map.borrow_mut()
                    .insert(hwnd.0 as usize, Rc::downgrade(&state))
            });
            let window = Self { state };
            window.state.layout(0, 0)?;
            Ok(window)
        }
    }
    pub fn hwnd(&self) -> HWND {
        self.state.hwnd
    }
    pub fn set_action_host(&self, host: HWND, message: u32) {
        self.state.action_host.set(Some((host, message)));
    }
    pub fn taskbar_offset_x(&self) -> Option<i32> {
        self.state.taskbar_offset_x.get()
    }
    pub fn set_taskbar_anchor(
        &self,
        position: TaskbarPosition,
        offset_x: Option<i32>,
    ) -> Result<()> {
        let pos_changed = {
            let mut model = self.state.model.borrow_mut();
            let prev = model.taskbar_position;
            model.taskbar_position = position;
            prev != position
        };
        let offset_changed = self.state.taskbar_offset_x.replace(offset_x) != offset_x;
        if pos_changed || offset_changed {
            self.state.layout(0, 0)?;
        }
        Ok(())
    }
    pub fn present_commit_count(&self) -> u64 {
        self.state.count.get()
    }
    pub fn is_visible(&self) -> bool {
        self.state.visible.get()
    }
    pub fn take_event_error(&self) -> Option<Error> {
        self.state.error.borrow_mut().take()
    }
    pub fn show(&self) -> Result<()> {
        self.state.visible.set(true);
        self.state.fullscreen_hidden.set(false);
        if let Err(err) = self.state.render() {
            self.hide();
            return Err(err);
        }
        if fullscreen_active() {
            self.state.fullscreen_hidden.set(true);
        } else {
            unsafe {
                let _ = ShowWindow(self.hwnd(), SW_SHOWNOACTIVATE);
            }
        }
        self.state.update_taskbar_timer();
        Ok(())
    }
    pub fn hide(&self) {
        self.state.visible.set(false);
        self.state.fullscreen_hidden.set(false);
        self.state.cancel_timer();
        self.state.cancel_hover_enter_timer();
        self.state.cancel_hover_leave_timer();
        let _ = self.state.popover_sm.borrow_mut().on_force_hide();
        self.state.hide_popover_window();
        self.state.update_taskbar_timer();
        unsafe {
            let _ = ShowWindow(self.hwnd(), SW_HIDE);
        }
    }
    pub fn update_snapshot(&self, snapshot: OverlaySnapshotDto) -> Result<()> {
        self.update_snapshot_with_offline_tokens(snapshot, None)
    }
    pub fn update_snapshot_with_offline_tokens(
        &self,
        snapshot: OverlaySnapshotDto,
        ag_today: Option<u64>,
    ) -> Result<()> {
        {
            let mut model = self.state.model.borrow_mut();
            model.snapshot = Some(snapshot);
            model.ag = ag_today;
        }
        self.state.render()
    }
    pub fn set_theme(&self, theme: Theme) -> Result<()> {
        self.state.model.borrow_mut().theme = theme;
        self.state.render()
    }
    pub fn set_language(&self, language: Language) -> Result<()> {
        self.state.model.borrow_mut().lang = language;
        self.state.render()
    }
    pub fn set_scale(&self, percent: u32) -> Result<()> {
        self.state.scale.set(percent.clamp(50, 200));
        self.state.layout(0, 0)
    }
    pub fn set_opacity(&self, percent: u32) -> Result<()> {
        self.state.model.borrow_mut().opacity = percent.clamp(30, 100);
        self.state.render()
    }
    pub fn destroy(self) {
        drop(self)
    }
}
impl Drop for OverlayWindow {
    fn drop(&mut self) {
        self.state.cancel_timer();
        self.state.cancel_hover_enter_timer();
        self.state.cancel_hover_leave_timer();
        self.state.popover.borrow_mut().take();
        if self.state.taskbar_timer.replace(false) {
            unsafe {
                let _ = KillTimer(self.hwnd(), TASKBAR_GUARD);
            }
        }
        let hook = self.state.win_event_hook.replace(0);
        if hook != 0 {
            unsafe {
                let _ = UnhookWinEvent(HWINEVENTHOOK(hook as _));
            }
        }
        if self.state.owner_taskbar.replace(0) != 0 {
            unsafe {
                SetWindowLongPtrW(self.hwnd(), GWLP_HWNDPARENT, 0);
            }
        }
        self.state.graphics.borrow_mut().renderer = None;
        let hwnd = self.hwnd();
        if WINDOWS
            .with(|map| map.borrow_mut().remove(&(hwnd.0 as usize)))
            .is_some()
        {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokenpulse_core_domain::dto::{PrivacyBadge, QuotaBarDto};

    fn model() -> Model {
        Model {
            snapshot: Some(OverlaySnapshotDto {
                codex_account_label: None,
                antigravity_account_label: None,
                protocol_version: 1,
                codex_enabled: true,
                antigravity_enabled: true,
                codex: vec![QuotaBarDto {
                    target_label: "local".into(),
                    period_kind: QuotaPeriodKind::FiveHour,
                    state: QuotaWindowState::Active {
                        used_pct: 25.,
                        remaining_pct: 75.,
                        resets_in_ms: Some(120_000),
                    },
                    observed_at_ms: None,
                    account_confirmed: true,
                    source_device_name: None,
                }],
                codex_plan_type: None,
                antigravity_plan_type: None,
                antigravity_cached: false,
                antigravity: vec![],
                today_tokens: Some(0),
                today_coverage: Coverage::Complete,
                codex_today_tokens: Some(0),
                codex_today_coverage: Coverage::Complete,
                antigravity_today_tokens: None,
                antigravity_today_coverage: Coverage::Unknown,
                today_models: vec![],
                cache_hit_ratio: None,
                latest_turn_cache_hit_ratio: Some(0.35),
                privacy_badge: PrivacyBadge::LocalOnly,
                updated_at_ms: 100,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn expired_antigravity_reading_keeps_its_percentage_across_repaints() {
        let mut m = model();
        let dto = m.snapshot.as_mut().unwrap();
        dto.antigravity = dto.codex.clone();
        assert_eq!(m.frame(120_100).0.taskbar_slots[0].headline(Language::ZhCn), "上次 75%");
        m.snapshot.as_mut().unwrap().antigravity[0].state = QuotaWindowState::AwaitingNewActivity {
            last_used_pct: Some(25.), expired_at_ms: 120_100,
        };
        assert_eq!(m.frame(130_000).0.taskbar_slots[0].headline(Language::ZhCn), "上次 75%");
    }

    #[test]
    fn minute_boundary_and_expiry() {
        let model = model();
        let (first, delay) = model.frame(100);
        assert_eq!(delay, Some(60_000));
        assert_eq!(first.taskbar_slots[1].headline(Language::EnUs), "75% · 2 min");
        assert!(!dirty(Some(&first), &model.frame(60_099).0));
        assert!(dirty(Some(&first), &model.frame(60_100).0));
        let (expired, delay) = model.frame(120_100);
        assert_eq!(expired.taskbar_slots[1].five_hour, Quota::Expired);
        assert_eq!(expired.taskbar_slots[1].headline(Language::EnUs), "Expired");
        assert_eq!(delay, None);
    }

    #[test]
    fn pro_plan_hides_five_hour_and_formats_days_hours() {
        let mut model = model();
        let snap = model.snapshot.as_mut().unwrap();
        snap.codex_plan_type = Some("prolite".into());
        snap.codex = vec![QuotaBarDto {
            target_label: "Primary".into(),
            period_kind: QuotaPeriodKind::Weekly,
            state: QuotaWindowState::Active {
                used_pct: 8.,
                remaining_pct: 92.,
                resets_in_ms: Some(6 * DAY_MS + 11 * HOUR_MS),
            },
            observed_at_ms: None,
            account_confirmed: false,
            source_device_name: None,
        }];
        let (frame, delay) = model.frame(100);
        let gpt = &frame.taskbar_slots[1];
        assert!(gpt.hide_five_hour);
        assert_eq!(gpt.five_hour, Quota::Missing);
        assert_eq!(delay, Some(HOUR_MS as u32));
        assert_eq!(gpt.headline(Language::ZhCn), "92% · 6天11时");
        assert_eq!(gpt.headline(Language::EnUs), "92% · 6d 11h");
        assert!(is_pro_plan(Some("pro")));
        assert!(is_pro_plan(Some("prolite")));
        assert!(!is_pro_plan(Some("plus")));
    }

    #[test]
    fn free_plan_monthly_window_renders_single_ring() {
        let mut model = model();
        let snap = model.snapshot.as_mut().unwrap();
        snap.codex_plan_type = Some("free".into());
        snap.codex = vec![QuotaBarDto {
            target_label: "Primary".into(),
            period_kind: QuotaPeriodKind::Unknown(Some(43_200)),
            state: QuotaWindowState::Active {
                used_pct: 0.,
                remaining_pct: 100.,
                resets_in_ms: Some(30 * DAY_MS),
            },
            observed_at_ms: Some(100),
            account_confirmed: true,
            source_device_name: None,
        }];
        let (frame, _) = model.frame(100);
        let gpt = &frame.taskbar_slots[1];
        assert!(gpt.hide_five_hour);
        assert_eq!(gpt.five_hour, Quota::Missing);
        assert_eq!(gpt.headline(Language::ZhCn), "100% · 30天");
        assert_eq!(gpt.headline(Language::EnUs), "100% · 30d");
    }

    #[test]
    fn taskbar_antigravity_slot_never_mixes_windows_across_groups() {
        let mut model = model();
        let dto = model.snapshot.as_mut().unwrap();
        let mut five_hour = dto.codex.pop().unwrap();
        five_hour.target_label = "Gemini".into();
        let mut weekly = five_hour.clone();
        weekly.period_kind = QuotaPeriodKind::Weekly;
        weekly.state = QuotaWindowState::Active {
            used_pct: 100.,
            remaining_pct: 0.,
            resets_in_ms: Some(1000),
        };
        dto.antigravity = vec![
            five_hour,
            QuotaBarDto {
                target_label: "Claude".into(),
                ..weekly
            },
        ];
        let ag_slot = &model.frame(100).0.taskbar_slots[0];
        assert_eq!(ag_slot.provider, TaskbarProvider::Antigravity);
        assert!(
            matches!(
                (&ag_slot.five_hour, &ag_slot.weekly),
                (Quota::Missing, Quota::Active { .. }) | (Quota::Active { .. }, Quota::Missing)
            ),
            "must never pair 5h from Gemini with weekly from Claude: {ag_slot:?}"
        );
    }

    #[test]
    fn taskbar_dual_provider_slots_and_single_ring_rules() {
        let mut model = model();
        let snap = model.snapshot.as_mut().unwrap();
        snap.codex = vec![
            QuotaBarDto {
                target_label: "Primary".into(),
                period_kind: QuotaPeriodKind::FiveHour,
                state: QuotaWindowState::Active {
                    used_pct: 22.,
                    remaining_pct: 78.,
                    resets_in_ms: Some(2 * HOUR_MS + 15 * 60_000),
                },
                observed_at_ms: Some(100),
                account_confirmed: true,
                source_device_name: None,
            },
            QuotaBarDto {
                target_label: "Primary".into(),
                period_kind: QuotaPeriodKind::Weekly,
                state: QuotaWindowState::Active {
                    used_pct: 36.,
                    remaining_pct: 64.,
                    resets_in_ms: Some(4 * DAY_MS + 6 * HOUR_MS),
                },
                observed_at_ms: Some(100),
                account_confirmed: true,
                source_device_name: None,
            },
        ];
        snap.codex_today_tokens = Some(1_250_000);
        snap.codex_today_coverage = Coverage::Complete;
        snap.antigravity = vec![
            QuotaBarDto {
                target_label: "5h".into(),
                period_kind: QuotaPeriodKind::FiveHour,
                state: QuotaWindowState::TokenWindow {
                    total_tokens: 99_000,
                    request_count: 5,
                    window_label: "5h".into(),
                },
                observed_at_ms: Some(100),
                account_confirmed: false,
                source_device_name: None,
            },
            QuotaBarDto {
                target_label: "Gemini Models".into(),
                period_kind: QuotaPeriodKind::Weekly,
                state: QuotaWindowState::Active {
                    used_pct: 12.,
                    remaining_pct: 88.,
                    resets_in_ms: Some(3 * DAY_MS + 5 * HOUR_MS),
                },
                observed_at_ms: Some(100),
                account_confirmed: false,
                source_device_name: None,
            },
        ];
        snap.antigravity_today_tokens = Some(45_200);
        snap.antigravity_today_coverage = Coverage::Partial;

        let (frame, delay) = model.frame(100);
        assert_eq!(frame.size_dip(), (298, 38));
        assert_eq!(delay, Some(60_000));
        assert_eq!(frame.taskbar_slots.len(), 2);

        let ag = &frame.taskbar_slots[0];
        assert_eq!(ag.provider, TaskbarProvider::Antigravity);
        assert!(
            ag.hide_five_hour,
            "TokenWindow must be ignored so weekly-only AG renders single ring"
        );
        assert_eq!(ag.headline(Language::ZhCn), "88% · 3天5时");
        assert_eq!(ag.subline(Language::ZhCn), "今日 ≥45.2K");

        let gpt = &frame.taskbar_slots[1];
        assert_eq!(gpt.provider, TaskbarProvider::Gpt);
        assert!(!gpt.hide_five_hour);
        assert_eq!(gpt.headline(Language::ZhCn), "78% · 2时15分");
        assert_eq!(gpt.headline(Language::EnUs), "78% · 2h 15m");
        assert_eq!(gpt.subline(Language::ZhCn), "今日 1.2M");

        model.snapshot.as_mut().unwrap().codex[0].state = QuotaWindowState::AwaitingNewActivity {
            last_used_pct: Some(100.),
            expired_at_ms: 100,
        };
        let (fallback_frame, _) = model.frame(100);
        let gpt2 = &fallback_frame.taskbar_slots[1];
        assert!(!gpt2.hide_five_hour);
        assert_eq!(gpt2.five_hour, Quota::Expired);
        assert_eq!(gpt2.headline(Language::ZhCn), "64% · 4天6时");
    }

    #[test]
    fn taskbar_collapses_disabled_provider_and_handles_low_quota_tones() {
        let mut model = model();
        {
            let snap = model.snapshot.as_mut().unwrap();
            snap.antigravity_enabled = false;
            snap.codex_plan_type = Some("pro".into());
            snap.codex = vec![QuotaBarDto {
                target_label: "Primary".into(),
                period_kind: QuotaPeriodKind::Weekly,
                state: QuotaWindowState::Active {
                    used_pct: 92.,
                    remaining_pct: 8.,
                    resets_in_ms: Some(40 * 60_000),
                },
                observed_at_ms: Some(100),
                account_confirmed: true,
                source_device_name: None,
            }];
        }
        let frame = model.frame(100).0;
        assert_eq!(frame.size_dip(), (152, 38));
        assert_eq!(frame.taskbar_slots.len(), 1);
        let slot = &frame.taskbar_slots[0];
        assert_eq!(slot.provider, TaskbarProvider::Gpt);
        assert!(slot.hide_five_hour);
        let dark = ThemePalette::for_theme(Theme::Dark);
        assert_eq!(slot.headline_color(&dark), dark.danger);
        assert_eq!(slot.weekly.tone(dark.ring_gpt_primary, &dark), dark.danger);
        assert_eq!(slot.provider.brand_color(&dark), dark.ring_gpt_primary);

        model.snapshot.as_mut().unwrap().codex_enabled = false;
        let fallback = model.frame(100).0;
        assert_eq!(fallback.size_dip(), (152, 38));
        assert_eq!(fallback.taskbar_slots.len(), 1);
        assert_eq!(fallback.taskbar_slots[0].provider, TaskbarProvider::Antigravity);
    }

    #[test]
    fn formatting_helpers() {
        assert_eq!(count(None), "—");
        assert_eq!(count(Some(1_250_000)), "1.2M");
        assert_eq!(
            format_reset_duration(3 * HOUR_MS + 15 * 60_000, Language::ZhCn),
            "3时15分"
        );
        assert_eq!(
            format_reset_duration(2 * DAY_MS + 5 * HOUR_MS, Language::EnUs),
            "2d 5h"
        );
    }

    #[test]
    fn taskbar_position_left_right_and_offset_clamping() {
        let (x_right, min_x, max_x) =
            compute_taskbar_x(0, 1920, Some(1700), 200, 8, 6, TaskbarPosition::Right, None);
        assert_eq!((min_x, max_x, x_right), (6, 1492, 1492));
        let (x_left, _, _) =
            compute_taskbar_x(0, 1920, Some(1700), 200, 8, 6, TaskbarPosition::Left, None);
        assert_eq!(x_left, 6);
        let (x_custom, _, _) = compute_taskbar_x(
            0,
            1920,
            Some(1700),
            200,
            8,
            6,
            TaskbarPosition::Left,
            Some(320),
        );
        assert_eq!(x_custom, 320);
        let (x_clamped_low, _, _) = compute_taskbar_x(
            100,
            2020,
            Some(1800),
            200,
            8,
            6,
            TaskbarPosition::Right,
            Some(-50),
        );
        assert_eq!(x_clamped_low, 106);
        let (x_clamped_high, _, _) = compute_taskbar_x(
            100,
            2020,
            Some(1800),
            200,
            8,
            6,
            TaskbarPosition::Left,
            Some(5000),
        );
        assert_eq!(x_clamped_high, 1592);
    }

    #[test]
    #[ignore = "requires a composited Windows desktop"]
    fn desktop_dirty_check() -> Result<()> {
        let window = OverlayWindow::create()?;
        window.set_theme(Theme::Dark)?;
        window.show()?;
        let count = window.present_commit_count();
        window.set_theme(Theme::Dark)?;
        window.set_opacity(90)?;
        assert_eq!(window.present_commit_count(), count);
        window.hide();
        window.set_language(Language::EnUs)?;
        assert_eq!(window.present_commit_count(), count);
        window.show()?;
        assert_eq!(window.present_commit_count(), count + 1);
        window.set_opacity(10)?;
        window.set_opacity(95)?;
        assert_eq!(window.present_commit_count(), count + 2);
        let suggested = window_rect(window.hwnd())?;
        let changed_dpi = if window.state.dpi.get() == 144 {
            192
        } else {
            144
        };
        unsafe {
            SendMessageW(
                window.hwnd(),
                WM_DPICHANGED,
                WPARAM(changed_dpi | (changed_dpi << 16)),
                LPARAM((&suggested as *const RECT) as isize),
            );
        }
        assert!(window.take_event_error().is_none());
        assert_eq!(window.present_commit_count(), count + 3);
        Ok(())
    }

    #[test]
    #[ignore = "requires a composited Windows desktop"]
    fn desktop_expiry_then_idle() -> Result<()> {
        use std::time::{Duration, Instant};
        let window = OverlayWindow::create()?;
        window.show()?;
        let mut dto = model().snapshot.unwrap();
        dto.updated_at_ms = now_ms();
        if let QuotaWindowState::Active {
            ref mut resets_in_ms,
            ..
        } = dto.codex[0].state
        {
            *resets_in_ms = Some(500);
        }
        window.update_snapshot(dto.clone())?;
        let baseline = window.present_commit_count();
        window.update_snapshot(dto)?;
        assert_eq!(window.present_commit_count(), baseline);
        let pump = |duration| {
            let start = Instant::now();
            while start.elapsed() < duration {
                unsafe {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, window.hwnd(), 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        pump(Duration::from_millis(750));
        assert_eq!(window.present_commit_count(), baseline + 1);
        pump(Duration::from_millis(1100));
        assert_eq!(window.present_commit_count(), baseline + 1);
        assert!(window.take_event_error().is_none());
        Ok(())
    }
}
