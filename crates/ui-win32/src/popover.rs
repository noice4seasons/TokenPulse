use crate::{
    localized,
    overlay::{
        count, d3d, draw_ring_on, format_today, is_pro_plan, rect, solid_brush, taskbar_geometry,
        eval_quota, Quota,
    },
    Language, OverlayGeometry, OverlaySnapshotDto, Rgba, Theme, ThemePalette,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    mem::size_of,
    rc::{Rc, Weak},
};
use tokenpulse_core_domain::{
    dto::{Coverage, ModelUsageDto, QuotaBarDto},
    models::ProviderId,
    quota::{QuotaPeriodKind, QuotaWindowState},
};
use windows::{
    core::{w, Error, Interface, Result},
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
        UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const POPOVER_CLASS: windows::core::PCWSTR = w!("TokenPulse.Popover.1");
const POPOVER_WIDTH_DIP: i32 = 312;
const POPOVER_SURFACE_W_DIP: i32 = 310;
const POPOVER_RADIUS_DIP: f32 = 12.;
const POPOVER_PAD_X: f32 = 16.;
const POPOVER_TOP_PAD: f32 = 14.;
const POPOVER_BOTTOM_PAD: f32 = 12.;
const POPOVER_GAP_DIP: i32 = 6;

pub(crate) const WM_POPOVER_HOVER_ENTER: u32 = WM_APP + 0x71;
pub(crate) const WM_POPOVER_HOVER_LEAVE: u32 = WM_APP + 0x72;

thread_local! {
    static POPOVERS: RefCell<HashMap<usize, Weak<PopoverShared>>> = RefCell::new(HashMap::new());
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PopoverMode {
    Hidden,
    HoverPreview,
    Pinned,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PopoverAction {
    None,
    Show,
    Hide,
    Update,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PopoverStateMachine {
    pub mode: PopoverMode,
    pub hover_on_bar: bool,
    pub hover_on_popover: bool,
    pub suppress_hover_until_leave: bool,
}
impl Default for PopoverStateMachine {
    fn default() -> Self {
        Self {
            mode: PopoverMode::Hidden,
            hover_on_bar: false,
            hover_on_popover: false,
            suppress_hover_until_leave: false,
        }
    }
}
impl PopoverStateMachine {
    pub fn on_bar_enter(&mut self, dragging: bool) -> bool {
        self.hover_on_bar = true;
        !dragging && self.mode == PopoverMode::Hidden && !self.suppress_hover_until_leave
    }
    pub fn on_hover_enter_timer(&mut self, dragging: bool) -> PopoverAction {
        if self.hover_on_bar
            && !dragging
            && self.mode == PopoverMode::Hidden
            && !self.suppress_hover_until_leave
        {
            self.mode = PopoverMode::HoverPreview;
            PopoverAction::Show
        } else {
            PopoverAction::None
        }
    }
    pub fn on_bar_leave(&mut self) -> bool {
        self.hover_on_bar = false;
        self.suppress_hover_until_leave = false;
        self.mode == PopoverMode::HoverPreview
    }
    pub fn on_popover_enter(&mut self) {
        self.hover_on_popover = true;
    }
    pub fn on_popover_leave(&mut self) -> bool {
        self.hover_on_popover = false;
        self.mode == PopoverMode::HoverPreview
    }
    pub fn on_hover_leave_timer(&mut self, cursor_in_zone: bool) -> PopoverAction {
        if self.mode == PopoverMode::HoverPreview && !cursor_in_zone {
            self.mode = PopoverMode::Hidden;
            PopoverAction::Hide
        } else {
            PopoverAction::None
        }
    }
    pub fn on_bar_single_click(&mut self) -> PopoverAction {
        match self.mode {
            PopoverMode::Hidden => {
                self.mode = PopoverMode::Pinned;
                PopoverAction::Show
            }
            PopoverMode::HoverPreview => {
                self.mode = PopoverMode::Pinned;
                PopoverAction::Update
            }
            PopoverMode::Pinned => {
                self.mode = PopoverMode::Hidden;
                self.suppress_hover_until_leave = true;
                PopoverAction::Hide
            }
        }
    }
    pub fn on_bar_double_click(&mut self) -> PopoverAction {
        self.suppress_hover_until_leave = true;
        if self.mode != PopoverMode::Hidden {
            self.mode = PopoverMode::Hidden;
            PopoverAction::Hide
        } else {
            PopoverAction::None
        }
    }
    pub fn on_hide_hover_only(&mut self) -> PopoverAction {
        if self.mode == PopoverMode::HoverPreview {
            self.mode = PopoverMode::Hidden;
            PopoverAction::Hide
        } else {
            PopoverAction::None
        }
    }
    pub fn on_force_hide(&mut self) -> PopoverAction {
        self.hover_on_bar = false;
        self.hover_on_popover = false;
        self.suppress_hover_until_leave = false;
        if self.mode != PopoverMode::Hidden {
            self.mode = PopoverMode::Hidden;
            PopoverAction::Hide
        } else {
            PopoverAction::None
        }
    }
    pub fn is_visible(&self) -> bool {
        self.mode != PopoverMode::Hidden
    }
    pub fn is_pinned(&self) -> bool {
        self.mode == PopoverMode::Pinned
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ModelSliceTone {
    Antigravity(u8),
    Codex(u8),
    Other,
}
impl ModelSliceTone {
    fn color(self, theme: Theme, palette: &ThemePalette) -> Rgba {
        const fn rgb(r: u8, g: u8, b: u8) -> Rgba {
            [r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.]
        }
        match (self, theme) {
            (Self::Antigravity(0), _) => palette.ring_ag_primary,
            (Self::Antigravity(1), Theme::Dark) => rgb(74, 143, 59),
            (Self::Antigravity(1), Theme::Light) => rgb(127, 184, 107),
            (Self::Antigravity(2), Theme::Dark) => rgb(148, 204, 128),
            (Self::Antigravity(2), Theme::Light) => rgb(167, 212, 150),
            (Self::Antigravity(_), _) => rgb(62, 115, 48),
            (Self::Codex(0), _) => palette.ring_gpt_primary,
            (Self::Codex(1), Theme::Dark) => rgb(2, 132, 199),
            (Self::Codex(1), Theme::Light) => rgb(56, 189, 248),
            (Self::Codex(2), Theme::Dark) => rgb(125, 211, 252),
            (Self::Codex(2), Theme::Light) => rgb(125, 211, 252),
            (Self::Codex(_), _) => rgb(3, 105, 161),
            (Self::Other, _) => palette.active,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
struct ModelSlice {
    label: String,
    tokens: u64,
    value_text: String,
    tone: ModelSliceTone,
}

#[derive(Clone, PartialEq, Debug)]
struct TodayModelsSection {
    total_text: String,
    meta_text: Option<String>,
    slices: Vec<ModelSlice>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum GroupAccent {
    Antigravity,
    Codex,
}
impl GroupAccent {
    fn ring_color(self, palette: &ThemePalette) -> Rgba {
        match self {
            Self::Antigravity => palette.ring_ag_primary,
            Self::Codex => palette.ring_gpt_primary,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
struct UsageRow {
    label: String,
    subline: Option<String>,
    subline_warn: bool,
    quota: Quota,
    token_value: Option<String>,
}
impl UsageRow {
    fn height_dip(&self) -> f32 {
        if self.subline.is_some() {
            42.
        } else {
            28.
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
struct UsageGroup {
    title: String,
    accent: GroupAccent,
    rows: Vec<UsageRow>,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct PopoverFrame {
    theme: Theme,
    lang: Language,
    pinned: bool,
    today: TodayModelsSection,
    groups: Vec<UsageGroup>,
}

impl PopoverFrame {
    fn top_section_height(&self) -> f32 {
        let legend_rows = self.today.slices.len().max(1) as f32;
        // Header(20) + Summary(22) + Bar(14) + legend rows * 22 + bottom pad(12)
        68. + legend_rows * 22.
    }

    fn usage_section_height(&self) -> f32 {
        // Top gap(12) + "Usage" header(24)
        let mut h = 36.;
        for (i, group) in self.groups.iter().enumerate() {
            if i > 0 {
                h += 10.;
            }
            h += 24.; // group title
            for row in &group.rows {
                h += row.height_dip();
            }
        }
        h
    }

    pub(crate) fn size_dip(&self) -> (i32, i32) {
        let surface_h = (POPOVER_TOP_PAD
            + self.top_section_height()
            + 1.
            + self.usage_section_height()
            + POPOVER_BOTTOM_PAD)
            .ceil() as i32;
        (POPOVER_WIDTH_DIP, surface_h + 2)
    }
}

fn format_plan_suffix(plan: Option<&str>) -> Option<String> {
    let raw = plan?.trim();
    if raw.is_empty() {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    let label = match lower.as_str() {
        "pro" => "Pro".to_owned(),
        "prolite" | "pro_lite" | "pro-lite" => "Pro Lite".to_owned(),
        "plus" => "Plus".to_owned(),
        "team" => "Team".to_owned(),
        "enterprise" => "Enterprise".to_owned(),
        "free" => "Free".to_owned(),
        _ => {
            let mut chars = raw.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => return None,
            }
        }
    };
    Some(label)
}

fn truncate_group_text(text: &str, width: usize) -> String {
    let units = |ch: char| if ch.is_ascii() { 1 } else { 2 };
    if text.chars().map(units).sum::<usize>() <= width {
        return text.to_owned();
    }
    let mut used = 0;
    let mut output: String = text.chars().take_while(|&ch| {
        used += units(ch);
        used < width
    }).collect();
    output.push('…');
    output
}

fn quota_group_title(base: &str, label: Option<&str>, plan: Option<&str>) -> String {
    let mut title = base.to_owned();
    if let Some(label) = label.filter(|label| !label.trim().is_empty()) {
        title.push_str(" · ");
        title.push_str(&truncate_group_text(label, 19));
    }
    if let Some(plan) = format_plan_suffix(plan) {
        title.push_str(" · ");
        title.push_str(&truncate_group_text(&plan, 11));
    }
    title
}

fn make_quota_row(label: String, q: Quota, lang: Language) -> UsageRow {
    let (subline, subline_warn) = match &q {
        Quota::Active { .. } => match q.short_duration(lang) {
            Some(dur) => {
                let text = match lang {
                    Language::ZhCn => format!("{dur}后重置"),
                    Language::EnUs => format!("Resets in {dur}"),
                };
                (Some(text), false)
            }
            None => (None, false),
        },
        Quota::Expired | Quota::LastKnown(_) => (
            Some(localized(lang, "已重置 · 待新活动", "Expired · awaiting activity").into()),
            true,
        ),
        Quota::Restricted => (
            Some(localized(lang, "套餐限制", "Plan restricted").into()),
            false,
        ),
        Quota::Missing => (None, false),
    };
    UsageRow {
        label,
        subline,
        subline_warn,
        quota: q,
        token_value: None,
    }
}

fn period_title(kind: QuotaPeriodKind, fallback_label: &str, lang: Language) -> String {
    match kind {
        QuotaPeriodKind::Weekly => localized(lang, "每周额度", "Weekly limit").into(),
        QuotaPeriodKind::FiveHour => localized(lang, "5 小时额度", "5h limit").into(),
        QuotaPeriodKind::Unknown(Some(m)) if (40_320..=44_640).contains(&m) => {
            localized(lang, "每月额度", "Monthly limit").into()
        }
        QuotaPeriodKind::Unknown(Some(1440)) => localized(lang, "每日额度", "Daily limit").into(),
        QuotaPeriodKind::Unknown(Some(m)) if m > 0 && m % 1440 == 0 => match lang {
            Language::ZhCn => format!("{} 天额度", m / 1440),
            Language::EnUs => format!("{}d limit", m / 1440),
        },
        QuotaPeriodKind::Unknown(Some(m)) if m > 0 && m % 60 == 0 => match lang {
            Language::ZhCn => format!("{} 小时额度", m / 60),
            Language::EnUs => format!("{}h limit", m / 60),
        },
        QuotaPeriodKind::Unknown(Some(m)) if m > 0 => match lang {
            Language::ZhCn => format!("{m} 分钟额度"),
            Language::EnUs => format!("{m}m limit"),
        },
        QuotaPeriodKind::Unknown(_) => fallback_label.to_owned(),
    }
}

fn build_model_slices(
    models: &[ModelUsageDto],
    ag_enabled: bool,
    codex_enabled: bool,
    ag_fallback: Option<u64>,
    ag_cov: Coverage,
    codex_fallback: Option<u64>,
    codex_cov: Coverage,
    lang: Language,
) -> (Vec<ModelSlice>, usize) {
    let mut merged: Vec<(String, ProviderId, u64)> = Vec::new();
    for m in models {
        let allowed = match m.provider {
            ProviderId::Antigravity => ag_enabled,
            ProviderId::Codex => codex_enabled,
        };
        if !allowed || m.metrics.total_tokens == 0 {
            continue;
        }
        let name = m.display_model.trim();
        let label = if name.is_empty() {
            match m.provider {
                ProviderId::Antigravity => "Antigravity".to_owned(),
                ProviderId::Codex => "Codex".to_owned(),
            }
        } else {
            name.to_owned()
        };
        if let Some((_, _, total)) = merged
            .iter_mut()
            .find(|(existing, prov, _)| *prov == m.provider && existing.eq_ignore_ascii_case(&label))
        {
            *total = total.saturating_add(m.metrics.total_tokens);
        } else {
            merged.push((label, m.provider, m.metrics.total_tokens));
        }
    }
    merged.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));

    if merged.is_empty() {
        let mut fallback = Vec::new();
        if ag_enabled && ag_fallback.is_some_and(|v| v > 0) {
            fallback.push(ModelSlice {
                label: "Antigravity".into(),
                tokens: ag_fallback.unwrap_or(0),
                value_text: format_today(ag_fallback, ag_cov),
                tone: ModelSliceTone::Antigravity(0),
            });
        }
        if codex_enabled && codex_fallback.is_some_and(|v| v > 0) {
            fallback.push(ModelSlice {
                label: "Codex".into(),
                tokens: codex_fallback.unwrap_or(0),
                value_text: format_today(codex_fallback, codex_cov),
                tone: ModelSliceTone::Codex(0),
            });
        }
        let n = fallback.len();
        return (fallback, n);
    }

    let total_models = merged.len();
    let keep = if total_models > 4 { 3 } else { total_models };
    let mut ag_rank = 0u8;
    let mut cx_rank = 0u8;
    let mut slices = Vec::with_capacity(keep + usize::from(total_models > 4));
    for (label, provider, tokens) in merged.iter().take(keep) {
        let tone = match provider {
            ProviderId::Antigravity => {
                let t = ModelSliceTone::Antigravity(ag_rank);
                ag_rank = ag_rank.saturating_add(1);
                t
            }
            ProviderId::Codex => {
                let t = ModelSliceTone::Codex(cx_rank);
                cx_rank = cx_rank.saturating_add(1);
                t
            }
        };
        slices.push(ModelSlice {
            label: label.clone(),
            tokens: *tokens,
            value_text: count(Some(*tokens)),
            tone,
        });
    }
    if total_models > 4 {
        let rest_count = total_models - keep;
        let rest_tokens: u64 = merged
            .iter()
            .skip(keep)
            .map(|(_, _, t)| *t)
            .fold(0u64, u64::saturating_add);
        let label = match lang {
            Language::ZhCn => format!("其他模型 ({rest_count})"),
            Language::EnUs => format!("Other ({rest_count})"),
        };
        slices.push(ModelSlice {
            label,
            tokens: rest_tokens,
            value_text: count(Some(rest_tokens)),
            tone: ModelSliceTone::Other,
        });
    }
    (slices, total_models)
}

pub(crate) fn build_popover_frame(
    snapshot: Option<&OverlaySnapshotDto>,
    offline_ag_today: Option<u64>,
    theme: Theme,
    lang: Language,
    pinned: bool,
    now: i64,
) -> (PopoverFrame, Option<u32>) {
    let mut wake = None;
    let updated = snapshot.map_or(now, |dto| dto.updated_at_ms);

    let codex_enabled = snapshot.map_or(true, |dto| dto.codex_enabled);
    let ag_enabled = snapshot.map_or(true, |dto| dto.antigravity_enabled);

    let ag_tokens_opt = snapshot
        .and_then(|dto| dto.antigravity_today_tokens)
        .or(offline_ag_today);
    let ag_cov = snapshot.map_or(Coverage::Unknown, |dto| dto.antigravity_today_coverage);
    let codex_tokens_opt = snapshot.and_then(|dto| dto.codex_today_tokens);
    let codex_cov = snapshot.map_or(Coverage::Unknown, |dto| dto.codex_today_coverage);

    let (slices, model_count) = build_model_slices(
        snapshot.map_or(&[][..], |dto| &dto.today_models[..]),
        ag_enabled,
        codex_enabled,
        ag_tokens_opt,
        ag_cov,
        codex_tokens_opt,
        codex_cov,
        lang,
    );

    let total_text = snapshot.map_or_else(
        || "—".into(),
        |dto| format_today(dto.today_tokens, dto.today_coverage),
    );
    let meta_text = snapshot
        .and_then(|dto| dto.latest_turn_cache_hit_ratio.or(dto.cache_hit_ratio))
        .filter(|n| (0.0..=1.0).contains(n))
        .map(|n| {
            let pct = format!("{:.0}%", n * 100.);
            match lang {
                Language::ZhCn => format!("本轮缓存 {pct}"),
                Language::EnUs => format!("Cache {pct}"),
            }
        })
        .or_else(|| {
            (model_count > 0).then(|| match lang {
                Language::ZhCn => format!("{model_count} 个模型"),
                Language::EnUs => {
                    if model_count == 1 {
                        "1 model".into()
                    } else {
                        format!("{model_count} models")
                    }
                }
            })
        });

    let today = TodayModelsSection {
        total_text,
        meta_text,
        slices,
    };

    let mut groups: Vec<UsageGroup> = Vec::new();

    // 1. Antigravity groups first (主控在前)
    if ag_enabled {
        let mut ag_quota_groups: Vec<(String, Vec<&QuotaBarDto>)> = Vec::new();
        let mut ag_token_rows: Vec<UsageRow> = Vec::new();
        if let Some(dto) = snapshot {
            for bar in &dto.antigravity {
                match &bar.state {
                    QuotaWindowState::ContextUsage { .. } => {}
                    QuotaWindowState::TokenWindow {
                        total_tokens,
                        window_label,
                        ..
                    } => {
                        ag_token_rows.push(UsageRow {
                            label: format!("{window_label} {}", localized(lang, "窗口用量", "window")),
                            subline: None,
                            subline_warn: false,
                            quota: Quota::Missing,
                            token_value: Some(count(Some(*total_tokens))),
                        });
                    }
                    _ => {
                        let key = bar.target_label.trim();
                        let title = if key.is_empty() {
                            "Antigravity".to_owned()
                        } else {
                            key.to_owned()
                        };
                        if let Some((_, list)) = ag_quota_groups
                            .iter_mut()
                            .find(|(t, _)| t.eq_ignore_ascii_case(&title))
                        {
                            list.push(bar);
                        } else {
                            ag_quota_groups.push((title, vec![bar]));
                        }
                    }
                }
            }
        }
        // Prefer "Gemini Models" first among Antigravity groups.
        ag_quota_groups.sort_by_key(|(title, _)| {
            if title.eq_ignore_ascii_case("gemini models") {
                0
            } else {
                1
            }
        });
        let ag_account = snapshot.and_then(|dto| dto.antigravity_account_label.as_deref());
        let ag_plan = snapshot.and_then(|dto| dto.antigravity_plan_type.as_deref());
        let ag_pro = is_pro_plan(ag_plan);
        if !ag_quota_groups.is_empty() {
            for (title, bars) in ag_quota_groups {
                let mut rows = Vec::new();
                let weekly_bar = bars.iter().copied().find(|b| b.period_kind == QuotaPeriodKind::Weekly);
                let five_bar = bars.iter().copied().find(|b| b.period_kind == QuotaPeriodKind::FiveHour);
                let hide_5h = ag_pro || (five_bar.is_none() && weekly_bar.is_some());
                if let Some(bar) = weekly_bar {
                    let q = eval_quota(bar, updated, now, &mut wake, true);
                    rows.push(make_quota_row(
                        period_title(QuotaPeriodKind::Weekly, &bar.target_label, lang),
                        q,
                        lang,
                    ));
                }
                if !hide_5h {
                    if let Some(bar) = five_bar {
                        let q = eval_quota(bar, updated, now, &mut wake, true);
                        rows.push(make_quota_row(
                            period_title(QuotaPeriodKind::FiveHour, &bar.target_label, lang),
                            q,
                            lang,
                        ));
                    }
                }
                for bar in bars
                    .iter()
                    .copied()
                    .filter(|b| matches!(b.period_kind, QuotaPeriodKind::Unknown(_)))
                {
                    let q = eval_quota(bar, updated, now, &mut wake, true);
                    rows.push(make_quota_row(
                        localized(lang, "模型额度", "Model quota").into(),
                        q,
                        lang,
                    ));
                }
                if !rows.is_empty() {
                    let title = if ag_account.is_some() {
                        quota_group_title(&truncate_group_text(&title, 18), ag_account, ag_plan)
                    } else {
                        title
                    };
                    let title = if snapshot.is_some_and(|dto| dto.antigravity_cached) {
                        format!("{title} · {}", localized(lang, "缓存", "Cached"))
                    } else { title };
                    groups.push(UsageGroup {
                        title,
                        accent: GroupAccent::Antigravity,
                        rows,
                    });
                }
            }
        } else if !ag_token_rows.is_empty() {
            groups.push(UsageGroup {
                title: quota_group_title("Antigravity", ag_account, ag_account.and(ag_plan)),
                accent: GroupAccent::Antigravity,
                rows: ag_token_rows,
            });
        } else {
            groups.push(UsageGroup {
                title: quota_group_title("Antigravity", ag_account, ag_account.and(ag_plan)),
                accent: GroupAccent::Antigravity,
                rows: vec![make_quota_row(
                    localized(lang, "暂无额度数据", "No quota data").into(),
                    Quota::Missing,
                    lang,
                )],
            });
        }
    }

    // 2. Codex group second
    if codex_enabled {
        let title = quota_group_title(
            "Codex",
            snapshot.and_then(|dto| dto.codex_account_label.as_deref()),
            snapshot.and_then(|dto| dto.codex_plan_type.as_deref()),
        );
        let codex_bars = snapshot.map_or(&[][..], |dto| &dto.codex[..]);
        let weekly_bar = codex_bars
            .iter()
            .find(|b| b.period_kind == QuotaPeriodKind::Weekly);
        let five_bar = codex_bars
            .iter()
            .find(|b| b.period_kind == QuotaPeriodKind::FiveHour);
        let hide_5h = is_pro_plan(snapshot.and_then(|dto| dto.codex_plan_type.as_deref()))
            || (five_bar.is_none() && weekly_bar.is_some());
        let mut rows = Vec::new();
        if let Some(bar) = weekly_bar {
            let q = eval_quota(bar, updated, now, &mut wake, false);
            rows.push(make_quota_row(
                period_title(QuotaPeriodKind::Weekly, &bar.target_label, lang),
                q,
                lang,
            ));
        }
        if !hide_5h {
            if let Some(bar) = five_bar {
                let q = eval_quota(bar, updated, now, &mut wake, false);
                rows.push(make_quota_row(
                    period_title(QuotaPeriodKind::FiveHour, &bar.target_label, lang),
                    q,
                    lang,
                ));
            }
        }
        for bar in codex_bars.iter().filter(|b| {
            matches!(b.period_kind, QuotaPeriodKind::Unknown(_))
                && !matches!(b.state, QuotaWindowState::NoData)
        }) {
            let q = eval_quota(bar, updated, now, &mut wake, false);
            rows.push(make_quota_row(
                period_title(bar.period_kind, &bar.target_label, lang),
                q,
                lang,
            ));
        }
        if rows.is_empty() {
            rows.push(make_quota_row(
                localized(lang, "暂无额度数据", "No quota data").into(),
                Quota::Missing,
                lang,
            ));
        }
        groups.push(UsageGroup {
            title,
            accent: GroupAccent::Codex,
            rows,
        });
    }

    (
        PopoverFrame {
            theme,
            lang,
            pinned,
            today,
            groups,
        },
        wake,
    )
}

pub(crate) fn compute_popover_pos(
    anchor: RECT,
    monitor: RECT,
    pop_w: i32,
    pop_h: i32,
    gap: i32,
    pad: i32,
) -> (i32, i32) {
    let anchor_cx = anchor.left + (anchor.right - anchor.left) / 2;
    let min_x = monitor.left + pad;
    let max_x = (monitor.right - pop_w - pad).max(min_x);
    let x = (anchor_cx - pop_w / 2).clamp(min_x, max_x);

    let monitor_mid_y = monitor.top + (monitor.bottom - monitor.top) / 2;
    let y = if anchor.top >= monitor_mid_y {
        (anchor.top - pop_h - gap).max(monitor.top + pad)
    } else {
        (anchor.bottom + gap).min((monitor.bottom - pop_h - pad).max(monitor.top + pad))
    };
    (x, y)
}

pub(crate) fn cursor_in_hover_zone(
    cursor: POINT,
    bar: RECT,
    popover: Option<RECT>,
    bridge_px: i32,
) -> bool {
    let contains = |r: RECT, p: POINT| p.x >= r.left && p.x <= r.right && p.y >= r.top && p.y <= r.bottom;
    if contains(bar, cursor) {
        return true;
    }
    if let Some(pop) = popover {
        if contains(pop, cursor) {
            return true;
        }
        // Bridge corridor between popover and taskbar bar so cursor doesn't drop across the 6 DIP gap.
        let bridge_left = bar.left.min(pop.left);
        let bridge_right = bar.right.max(pop.right);
        let (bridge_top, bridge_bottom) = if pop.bottom <= bar.top {
            (pop.bottom - 2, bar.top + 2)
        } else {
            (bar.bottom - 2, pop.top + 2)
        };
        if (bridge_bottom - bridge_top) <= bridge_px + 12
            && cursor.x >= bridge_left
            && cursor.x <= bridge_right
            && cursor.y >= bridge_top
            && cursor.y <= bridge_bottom
        {
            return true;
        }
    }
    false
}

struct PopoverRenderer {
    context: ID2D1DeviceContext,
    chain: IDXGISwapChain1,
    composition: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    _effect: IDCompositionEffectGroup,
    brush: ID2D1SolidColorBrush,
    formats_left: Vec<IDWriteTextFormat>,
    formats_right: Vec<IDWriteTextFormat>,
}
impl PopoverRenderer {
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
        effect.SetOpacity2(1.0)?;
        visual.SetEffect(&effect)?;
        visual.SetContent(&chain)?;
        target.SetRoot(&visual)?;

        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut formats_left = Vec::new();
        let mut formats_right = Vec::new();
        // 0: 11.0 Normal (reset subline / badge)
        // 1: 12.0 Normal (section headers / row labels / legend labels / right values)
        // 2: 12.5 SemiBold (top primary metric)
        // 3: 13.0 SemiBold (usage group headings)
        for (family, locale) in [
            (w!("Segoe UI"), w!("en-US")),
            (w!("Microsoft YaHei UI"), w!("zh-CN")),
        ] {
            for (size, weight) in [
                (11.0, DWRITE_FONT_WEIGHT_NORMAL),
                (12.0, DWRITE_FONT_WEIGHT_NORMAL),
                (12.5, DWRITE_FONT_WEIGHT_SEMI_BOLD),
                (13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            ] {
                for (align, bucket) in [
                    (DWRITE_TEXT_ALIGNMENT_LEADING, &mut formats_left),
                    (DWRITE_TEXT_ALIGNMENT_TRAILING, &mut formats_right),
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
                    format.SetTextAlignment(align)?;
                    bucket.push(format);
                }
            }
        }
        let brush = solid_brush(&context.cast()?)?;
        Ok(Self {
            context,
            chain,
            composition,
            _target: target,
            _effect: effect,
            brush,
            formats_left,
            formats_right,
        })
    }

    unsafe fn draw(&self, frame: &PopoverFrame) -> Result<()> {
        let rt: ID2D1RenderTarget = self.context.cast()?;
        let palette = ThemePalette::for_theme(frame.theme);
        let offset = if frame.lang == Language::ZhCn { 4 } else { 0 };
        let fl = &self.formats_left[offset..];
        let fr = &self.formats_right[offset..];
        let local = |zh, en| localized(frame.lang, zh, en);

        let ink = |c: Rgba| {
            self.brush.SetColor(&D2D1_COLOR_F {
                r: c[0],
                g: c[1],
                b: c[2],
                a: c[3],
            });
        };
        let fill_round = |area: D2D_RECT_F, r: f32, c: Rgba| {
            ink(c);
            rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: area,
                    radiusX: r,
                    radiusY: r,
                },
                &self.brush,
            );
        };
        let draw_text = |text: &str, area: D2D_RECT_F, idx: usize, c: Rgba, right: bool| {
            ink(c);
            let fmt = if right { &fr[idx] } else { &fl[idx] };
            rt.DrawText(
                &text.encode_utf16().collect::<Vec<_>>(),
                fmt,
                &area,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        };
        let draw_dot = |cx: f32, cy: f32, r: f32, fill: Rgba, stroke: Option<Rgba>| {
            let e = D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: cx, y: cy },
                radiusX: r,
                radiusY: r,
            };
            ink(fill);
            rt.FillEllipse(&e, &self.brush);
            if let Some(sc) = stroke {
                ink(sc);
                rt.DrawEllipse(&e, &self.brush, 0.8, None);
            }
        };

        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F::default()));

        let (width, height) = frame.size_dip();
        let sw = POPOVER_SURFACE_W_DIP as f32;
        let sh = (height - 2) as f32;
        let left = (width as f32 - sw) / 2.;
        let top = 1.;
        let card_rect = rect(left + 0.5, top + 0.5, left + sw - 0.5, top + sh - 0.5);

        // Crisp card background (slightly higher opacity than taskbar bar for clean readability)
        let mut bg = palette.bg_overlay;
        bg[3] = bg[3].max(0.98);
        fill_round(card_rect, POPOVER_RADIUS_DIP, bg);
        ink(palette.border_strong);
        rt.DrawRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: card_rect,
                radiusX: POPOVER_RADIUS_DIP,
                radiusY: POPOVER_RADIUS_DIP,
            },
            &self.brush,
            1.,
            None,
        );

        let x0 = left + POPOVER_PAD_X;
        let x1 = left + sw - POPOVER_PAD_X;
        let bar_w = x1 - x0;
        let mut y = top + POPOVER_TOP_PAD;

        // --- Section 1: Today by Model (mirroring screenshot top section) ---
        draw_text(
            local("今日模型用量", "Today by Model"),
            rect(x0, y, x1 - 70., y + 18.),
            1,
            palette.text_secondary,
            false,
        );
        if frame.pinned {
            draw_text(
                local("已固定", "Pinned"),
                rect(x1 - 68., y, x1, y + 18.),
                0,
                palette.text_muted,
                true,
            );
        }
        y += 22.;
        let total_line = if frame.today.total_text == "—" {
            "—".into()
        } else {
            format!("{} tokens", frame.today.total_text)
        };
        draw_text(
            &total_line,
            rect(x0, y, x0 + 150., y + 20.),
            2,
            palette.text_primary,
            false,
        );
        if let Some(meta) = &frame.today.meta_text {
            draw_text(
                meta,
                rect(x0 + 145., y, x1, y + 20.),
                1,
                palette.text_secondary,
                true,
            );
        }
        y += 24.;

        // Multi-segment pill progress bar drawn back-to-front so caps stay seamlessly rounded
        fill_round(rect(x0, y, x1, y + 6.), 3., palette.track);
        let slice_sum: u64 = frame
            .today
            .slices
            .iter()
            .map(|s| s.tokens)
            .fold(0u64, u64::saturating_add);
        if slice_sum > 0 {
            let mut prefix_widths = Vec::with_capacity(frame.today.slices.len());
            let mut acc = 0u64;
            for slice in &frame.today.slices {
                acc = acc.saturating_add(slice.tokens);
                let w = ((acc as f64 / slice_sum as f64) as f32 * bar_w).min(bar_w);
                prefix_widths.push(w);
            }
            for (slice, w) in frame.today.slices.iter().zip(prefix_widths.into_iter()).rev() {
                if w > 0.5 {
                    let color = slice.tone.color(frame.theme, &palette);
                    fill_round(rect(x0, y, x0 + w, y + 6.), 3., color);
                }
            }
        }
        y += 14.;

        if frame.today.slices.is_empty() {
            draw_dot(x0 + 4., y + 11., 3.8, palette.track, Some(palette.border_subtle));
            draw_text(
                local("今日暂无用量", "No usage today"),
                rect(x0 + 16., y, x1 - 76., y + 22.),
                1,
                palette.text_muted,
                false,
            );
            draw_text("—", rect(x1 - 76., y, x1, y + 22.), 1, palette.text_muted, true);
            y += 22.;
        } else {
            for slice in &frame.today.slices {
                let color = slice.tone.color(frame.theme, &palette);
                draw_dot(x0 + 4., y + 11., 3.8, color, None);
                draw_text(
                    &slice.label,
                    rect(x0 + 16., y, x1 - 72., y + 22.),
                    1,
                    palette.text_primary,
                    false,
                );
                draw_text(
                    &slice.value_text,
                    rect(x1 - 72., y, x1, y + 22.),
                    1,
                    palette.text_primary,
                    true,
                );
                y += 22.;
            }
        }
        y += 8.;

        // Full-width hairline divider (matching screenshot)
        fill_round(rect(left + 1., y, left + sw - 1., y + 1.), 0., palette.border_subtle);
        y += 13.;

        // --- Section 2: Usage (mirroring screenshot bottom section) ---
        draw_text(
            local("额度用量", "Usage"),
            rect(x0, y, x1, y + 18.),
            1,
            palette.text_secondary,
            false,
        );
        y += 24.;

        for (gi, group) in frame.groups.iter().enumerate() {
            if gi > 0 {
                y += 10.;
            }
            draw_text(&group.title, rect(x0, y, x1, y + 20.), 3, palette.text_primary, false);
            y += 24.;

            let ring_ink = group.accent.ring_color(&palette);
            for row in &group.rows {
                let rh = row.height_dip();
                if let Some(tokens) = &row.token_value {
                    draw_text(&row.label, rect(x0, y, x1 - 80., y + rh), 1, palette.text_secondary, false);
                    draw_text(tokens, rect(x1 - 80., y, x1, y + rh), 1, palette.text_primary, true);
                } else {
                    if let Some(sub) = &row.subline {
                        draw_text(&row.label, rect(x0, y + 1., x1 - 102., y + 20.), 1, palette.text_secondary, false);
                        let sub_color = if row.subline_warn {
                            palette.warn
                        } else {
                            palette.text_secondary
                        };
                        draw_text(sub, rect(x0, y + 20., x1 - 102., y + 38.), 0, sub_color, false);
                    } else {
                        draw_text(&row.label, rect(x0, y, x1 - 102., y + rh), 1, palette.text_secondary, false);
                    }
                    let pct_text = match &row.quota {
                        Quota::Active { .. } => match frame.lang {
                            Language::ZhCn => format!("剩余 {}", row.quota.percent()),
                            Language::EnUs => format!("{} left", row.quota.percent()),
                        },
                        Quota::LastKnown(_) => format!("{} {}", localized(frame.lang, "上次", "Last"), row.quota.percent()),
                        _ => "—".into(),
                    };
                    let pct_color = match &row.quota {
                        Quota::Active { .. } => row.quota.tone(palette.text_secondary, &palette),
                        _ => palette.text_muted,
                    };
                    let ring_cx = x1 - 9.;
                    let ring_cy = y + rh / 2.;
                    draw_text(
                        &pct_text,
                        rect(x1 - 102., y, ring_cx - 14., y + rh),
                        1,
                        pct_color,
                        true,
                    );
                    draw_ring_on(&rt, &self.brush, ring_cx, ring_cy, 7.8, 2.2, &row.quota, ring_ink, &palette);
                }
                y += rh;
            }
        }

        rt.EndDraw(None, None)?;
        self.chain.Present(1, DXGI_PRESENT(0)).ok()?;
        self.composition.Commit()
    }
}

#[derive(Default)]
struct PopoverGraphics {
    renderer: Option<PopoverRenderer>,
    surface: (i32, i32, u32),
    last: Option<PopoverFrame>,
}

struct PopoverShared {
    hwnd: HWND,
    bar_hwnd: HWND,
    graphics: RefCell<PopoverGraphics>,
    visible: Cell<bool>,
    tracking_leave: Cell<bool>,
    owner_taskbar: Cell<isize>,
}

unsafe extern "system" fn popover_wndproc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        POPOVERS.with(|map| map.borrow_mut().remove(&(hwnd.0 as usize)));
    }
    let state = POPOVERS.with(|map| map.borrow().get(&(hwnd.0 as usize)).and_then(Weak::upgrade));
    if let Some(state) = state {
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                if !state.tracking_leave.replace(true) {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    let _ = PostMessageW(state.bar_hwnd, WM_POPOVER_HOVER_ENTER, WPARAM(0), LPARAM(0));
                }
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                state.tracking_leave.set(false);
                let _ = PostMessageW(state.bar_hwnd, WM_POPOVER_HOVER_LEAVE, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            _ => {}
        }
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

pub(crate) struct PopoverWindow {
    state: Rc<PopoverShared>,
}
impl PopoverWindow {
    pub(crate) fn create(bar_hwnd: HWND) -> Result<Self> {
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(popover_wndproc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: POPOVER_CLASS,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(Error::from_win32());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                POPOVER_CLASS,
                w!("TokenPulse.Popover"),
                WS_POPUP,
                0,
                0,
                POPOVER_WIDTH_DIP,
                260,
                None,
                None,
                instance,
                None,
            )?;
            let state = Rc::new(PopoverShared {
                hwnd,
                bar_hwnd,
                graphics: RefCell::default(),
                visible: Cell::new(false),
                tracking_leave: Cell::new(false),
                owner_taskbar: Cell::new(0),
            });
            POPOVERS.with(|map| {
                map.borrow_mut()
                    .insert(hwnd.0 as usize, Rc::downgrade(&state))
            });
            Ok(Self { state })
        }
    }

    pub(crate) fn rect(&self) -> Option<RECT> {
        if !self.state.visible.get() {
            return None;
        }
        let mut r = RECT::default();
        unsafe { GetWindowRect(self.state.hwnd, &mut r).ok()? };
        Some(r)
    }

    fn sync_owner(&self) {
        let want = taskbar_geometry().map_or(0, |g| g.0 .0 as isize);
        if self.state.owner_taskbar.get() != want {
            unsafe {
                SetWindowLongPtrW(self.state.hwnd, GWLP_HWNDPARENT, want);
            }
            self.state.owner_taskbar.set(want);
        }
    }

    pub(crate) fn render_and_place(
        &self,
        frame: &PopoverFrame,
        anchor: RECT,
        dpi: u32,
        ensure_visible: bool,
    ) -> Result<()> {
        let px = |dip| OverlayGeometry::dip_to_px(dip, dpi);
        let (wd, hd) = frame.size_dip();
        let (pw, ph) = (px(wd), px(hd));

        let monitor_rect = unsafe {
            let mon = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(mon, &mut info).as_bool() {
                info.rcMonitor
            } else {
                RECT {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1080,
                }
            }
        };
        let (x, y) = compute_popover_pos(anchor, monitor_rect, pw, ph, px(POPOVER_GAP_DIP), px(8));
        self.sync_owner();

        let surface = (pw, ph, dpi);
        let mut graphics = self
            .state
            .graphics
            .try_borrow_mut()
            .map_err(|_| Error::from_hresult(ERROR_BUSY.to_hresult()))?;
        let surface_changed = graphics.surface != surface;
        if surface_changed || ensure_visible {
            unsafe {
                SetWindowPos(
                    self.state.hwnd,
                    HWND_TOPMOST,
                    x,
                    y,
                    pw,
                    ph,
                    SWP_NOACTIVATE,
                )?;
                if surface_changed {
                    let dx = px((wd - POPOVER_SURFACE_W_DIP) / 2);
                    let dy = px(1);
                    let diameter = px((POPOVER_RADIUS_DIP * 2.).round() as i32);
                    let region =
                        CreateRoundRectRgn(dx, dy, pw - dx + 1, ph - dy + 1, diameter, diameter);
                    if region.is_invalid() {
                        return Err(Error::from_win32());
                    }
                    if SetWindowRgn(self.state.hwnd, region, true) == 0 {
                        let err = Error::from_win32();
                        let _ = DeleteObject(region);
                        return Err(err);
                    }
                    graphics.renderer = None;
                    graphics.last = None;
                    graphics.surface = surface;
                }
            }
        }

        if graphics.last.as_ref() != Some(frame) {
            for attempt in 0..2 {
                let res = (|| unsafe {
                    if graphics.renderer.is_none() {
                        let device =
                            d3d(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| d3d(D3D_DRIVER_TYPE_WARP))?;
                        graphics.renderer = Some(PopoverRenderer::new(
                            &device,
                            self.state.hwnd,
                            surface.0 as u32,
                            surface.1 as u32,
                            surface.2,
                        )?);
                    }
                    graphics
                        .renderer
                        .as_ref()
                        .ok_or(Error::from_hresult(E_UNEXPECTED))?
                        .draw(frame)
                })();
                match res {
                    Ok(()) => {
                        graphics.last = Some(frame.clone());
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

        if ensure_visible && !self.state.visible.replace(true) {
            unsafe {
                let _ = ShowWindow(self.state.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        Ok(())
    }

    pub(crate) fn hide(&self) {
        self.state.tracking_leave.set(false);
        if self.state.visible.replace(false) {
            unsafe {
                let _ = ShowWindow(self.state.hwnd, SW_HIDE);
            }
        }
    }
}

impl Drop for PopoverWindow {
    fn drop(&mut self) {
        if self.state.owner_taskbar.replace(0) != 0 {
            unsafe {
                SetWindowLongPtrW(self.state.hwnd, GWLP_HWNDPARENT, 0);
            }
        }
        self.state.graphics.borrow_mut().renderer = None;
        let hwnd = self.state.hwnd;
        if POPOVERS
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
    use tokenpulse_core_domain::dto::PrivacyBadge;

    fn sample_snapshot() -> OverlaySnapshotDto {
        OverlaySnapshotDto {
            codex_account_label: None,
            antigravity_account_label: None,
            protocol_version: 1,
            codex_enabled: true,
            antigravity_enabled: true,
            codex: vec![
                QuotaBarDto {
                    target_label: "Primary".into(),
                    period_kind: QuotaPeriodKind::FiveHour,
                    state: QuotaWindowState::Active {
                        used_pct: 22.,
                        remaining_pct: 78.,
                        resets_in_ms: Some(2 * 3_600_000 + 15 * 60_000),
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
                        resets_in_ms: Some(4 * 86_400_000),
                    },
                    observed_at_ms: Some(100),
                    account_confirmed: true,
                    source_device_name: None,
                },
            ],
            codex_plan_type: Some("plus".into()),
            antigravity_plan_type: None,
            antigravity_cached: false,
            antigravity: vec![
                QuotaBarDto {
                    target_label: "Gemini Models".into(),
                    period_kind: QuotaPeriodKind::Weekly,
                    state: QuotaWindowState::Active {
                        used_pct: 51.,
                        remaining_pct: 49.,
                        resets_in_ms: Some(3 * 86_400_000 + 4 * 3_600_000),
                    },
                    observed_at_ms: Some(100),
                    account_confirmed: false,
                    source_device_name: None,
                },
                QuotaBarDto {
                    target_label: "Gemini Models".into(),
                    period_kind: QuotaPeriodKind::FiveHour,
                    state: QuotaWindowState::Active {
                        used_pct: 7.,
                        remaining_pct: 93.,
                        resets_in_ms: Some(4 * 3_600_000 + 52 * 60_000),
                    },
                    observed_at_ms: Some(100),
                    account_confirmed: false,
                    source_device_name: None,
                },
            ],
            today_tokens: Some(1_500_000),
            today_coverage: Coverage::Complete,
            codex_today_tokens: Some(1_200_000),
            codex_today_coverage: Coverage::Complete,
            antigravity_today_tokens: Some(300_000),
            antigravity_today_coverage: Coverage::Complete,
            today_models: vec![
                ModelUsageDto {
                    display_model: "gpt-5.4".into(),
                    provider: ProviderId::Codex,
                    metrics: tokenpulse_core_domain::models::UsageMetrics {
                        total_tokens: 900_000,
                        ..Default::default()
                    },
                },
                ModelUsageDto {
                    display_model: "gemini-4-neon".into(),
                    provider: ProviderId::Antigravity,
                    metrics: tokenpulse_core_domain::models::UsageMetrics {
                        total_tokens: 300_000,
                        ..Default::default()
                    },
                },
                ModelUsageDto {
                    display_model: "gpt-5.4-mini".into(),
                    provider: ProviderId::Codex,
                    metrics: tokenpulse_core_domain::models::UsageMetrics {
                        total_tokens: 180_000,
                        ..Default::default()
                    },
                },
                ModelUsageDto {
                    display_model: "o3".into(),
                    provider: ProviderId::Codex,
                    metrics: tokenpulse_core_domain::models::UsageMetrics {
                        total_tokens: 80_000,
                        ..Default::default()
                    },
                },
                ModelUsageDto {
                    display_model: "gemini-4-hydrogen".into(),
                    provider: ProviderId::Antigravity,
                    metrics: tokenpulse_core_domain::models::UsageMetrics {
                        total_tokens: 40_000,
                        ..Default::default()
                    },
                },
            ],
            cache_hit_ratio: Some(0.82),
            latest_turn_cache_hit_ratio: Some(0.85),
            privacy_badge: PrivacyBadge::LocalOnly,
            updated_at_ms: 100,
        }
    }

    #[test]
    fn popover_state_machine_hover_pin_toggle_and_double_click() {
        let mut sm = PopoverStateMachine::default();
        // Hover enter -> timer -> HoverPreview
        assert!(sm.on_bar_enter(false));
        assert_eq!(sm.on_hover_enter_timer(false), PopoverAction::Show);
        assert_eq!(sm.mode, PopoverMode::HoverPreview);

        // Mouse leaves bar into popover -> stays open
        assert!(sm.on_bar_leave());
        sm.on_popover_enter();
        assert_eq!(sm.on_hover_leave_timer(true), PopoverAction::None);
        assert_eq!(sm.mode, PopoverMode::HoverPreview);

        // Mouse leaves popover -> closes
        assert!(sm.on_popover_leave());
        assert_eq!(sm.on_hover_leave_timer(false), PopoverAction::Hide);
        assert_eq!(sm.mode, PopoverMode::Hidden);

        // Single click when HoverPreview -> Pinned (stays open after mouse leaves!)
        assert!(sm.on_bar_enter(false));
        assert_eq!(sm.on_hover_enter_timer(false), PopoverAction::Show);
        assert_eq!(sm.on_bar_single_click(), PopoverAction::Update);
        assert_eq!(sm.mode, PopoverMode::Pinned);
        assert!(!sm.on_bar_leave());
        assert_eq!(sm.on_hover_leave_timer(false), PopoverAction::None);
        assert_eq!(sm.mode, PopoverMode::Pinned);

        // Second single click -> Hidden + suppress hover until mouse leaves
        assert!(!sm.on_bar_enter(false));
        assert_eq!(sm.on_bar_single_click(), PopoverAction::Hide);
        assert_eq!(sm.mode, PopoverMode::Hidden);
        assert!(sm.suppress_hover_until_leave);
        assert!(!sm.on_bar_enter(false));
        assert_eq!(sm.on_hover_enter_timer(false), PopoverAction::None);
        sm.on_bar_leave();
        assert!(!sm.suppress_hover_until_leave);

        // Double click closes pinned popover cleanly
        assert_eq!(sm.on_bar_single_click(), PopoverAction::Show);
        assert_eq!(sm.mode, PopoverMode::Pinned);
        assert_eq!(sm.on_bar_double_click(), PopoverAction::Hide);
        assert_eq!(sm.mode, PopoverMode::Hidden);
    }

    #[test]
    fn popover_frame_orders_antigravity_first_and_weekly_before_five_hour() {
        let dto = sample_snapshot();
        let (frame, wake) =
            build_popover_frame(Some(&dto), None, Theme::Light, Language::EnUs, true, 100);
        assert!(frame.pinned);
        assert_eq!(wake, Some(60_000));
        assert_eq!(frame.groups.len(), 2);
        assert_eq!(frame.groups[0].title, "Gemini Models");
        assert_eq!(frame.groups[0].accent, GroupAccent::Antigravity);
        assert_eq!(frame.groups[0].rows[0].label, "Weekly limit");
        assert_eq!(frame.groups[0].rows[0].subline.as_deref(), Some("Resets in 3d 4h"));
        assert_eq!(frame.groups[0].rows[1].label, "5h limit");
        assert_eq!(frame.groups[1].title, "Codex · Plus");
        assert_eq!(frame.groups[1].accent, GroupAccent::Codex);
        assert_eq!(frame.groups[1].rows[0].label, "Weekly limit");
        assert_eq!(frame.groups[1].rows[1].label, "5h limit");
        let (w, h) = frame.size_dip();
        assert_eq!(w, 312);
        assert!(h > 250 && h < 450);

        // Top section aggregates 5 models into top 3 + Other (2) sorted descending
        assert_eq!(frame.today.slices.len(), 4);
        assert_eq!(frame.today.slices[0].label, "gpt-5.4");
        assert_eq!(frame.today.slices[0].value_text, "900.0K");
        assert_eq!(frame.today.slices[1].label, "gemini-4-neon");
        assert_eq!(frame.today.slices[1].value_text, "300.0K");
        assert_eq!(frame.today.slices[2].label, "gpt-5.4-mini");
        assert_eq!(frame.today.slices[3].label, "Other (2)");
        assert_eq!(frame.today.slices[3].tokens, 120_000);
        assert_eq!(frame.today.slices[3].value_text, "120.0K");
    }

    #[test]
    fn account_group_title_truncates_unicode_and_keeps_plan() {
        let title = quota_group_title("Codex", Some(&"长".repeat(48)), Some("plus"));
        assert!(title.starts_with("Codex · 长"));
        assert!(title.ends_with("… · Plus"));
        assert_eq!(quota_group_title("Codex", Some("Main"), Some("pro")), "Codex · Main · Pro");
    }

    #[test]
    fn popover_renders_free_monthly_codex_quota() {
        let mut dto = sample_snapshot();
        dto.codex_plan_type = Some("free".into());
        dto.codex = vec![QuotaBarDto {
            target_label: "Primary".into(),
            period_kind: QuotaPeriodKind::Unknown(Some(43_200)),
            state: QuotaWindowState::Active {
                used_pct: 0.,
                remaining_pct: 100.,
                resets_in_ms: Some(30 * 86_400_000),
            },
            observed_at_ms: Some(100),
            account_confirmed: true,
            source_device_name: None,
        }];
        let (zh, _) = build_popover_frame(Some(&dto), None, Theme::Light, Language::ZhCn, false, 100);
        assert_eq!(zh.groups[1].title, "Codex · Free");
        assert_eq!(zh.groups[1].rows.len(), 1);
        assert_eq!(zh.groups[1].rows[0].label, "每月额度");
        let (en, _) = build_popover_frame(Some(&dto), None, Theme::Light, Language::EnUs, false, 100);
        assert_eq!(en.groups[1].rows[0].label, "Monthly limit");
    }

    #[test]
    fn popover_positioning_clamps_within_monitor_above_taskbar() {
        let mon = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        // Anchor near right edge of bottom taskbar so centered popover clamps to right margin
        let anchor = RECT {
            left: 1700,
            top: 1036,
            right: 1910,
            bottom: 1074,
        };
        let (x, y) = compute_popover_pos(anchor, mon, 312, 320, 6, 8);
        assert_eq!(x, 1920 - 312 - 8);
        assert_eq!(y, 1036 - 320 - 6);
        assert!(cursor_in_hover_zone(
            POINT { x: 1700, y: 1033 },
            anchor,
            Some(RECT {
                left: x,
                top: y,
                right: x + 312,
                bottom: y + 320,
            }),
            6
        ));
    }
}
