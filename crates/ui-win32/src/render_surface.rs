use crate::Rgba;
use std::{cell::Cell, ffi::c_void, mem::size_of};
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
        },
    },
};
unsafe fn d3d(kind: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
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
pub(crate) struct Pulse {
    surface: IDCompositionSurface,
    pub(crate) effect: IDCompositionEffectGroup,
    side: u32,
}
impl Pulse {
    pub(crate) unsafe fn new(
        composition: &IDCompositionDesktopDevice,
        parent: &IDCompositionVisual2,
        device: &ID2D1Device,
        dpi: u32,
        x_dip: f32,
        y_dip: f32,
    ) -> Result<Self> {
        let visual = composition.CreateVisual()?;
        let effect = composition.CreateEffectGroup()?;
        let scale = dpi as f32 / 96.;
        let side = (16. * scale).ceil() as u32;
        let surface = composition.CreateSurfaceFactory(device)?.CreateSurface(
            side,
            side,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_ALPHA_MODE_PREMULTIPLIED,
        )?;
        visual.SetOffsetX2(x_dip * scale)?;
        visual.SetOffsetY2(y_dip * scale)?;
        visual.SetContent(&surface)?;
        visual.SetEffect(&effect)?;
        parent.AddVisual(&visual, true, None)?;
        Ok(Self {
            surface,
            effect,
            side,
        })
    }
    pub(crate) unsafe fn paint(
        &self,
        device: &IDCompositionDesktopDevice,
        color: Rgba,
    ) -> Result<()> {
        let mut origin = POINT::default();
        let ctx: ID2D1DeviceContext = self.surface.BeginDraw(None, &mut origin)?;
        let draw = (|| -> Result<()> {
            let rt: ID2D1RenderTarget = ctx.cast()?;
            rt.SetDpi(96., 96.);
            rt.Clear(Some(&D2D1_COLOR_F::default()));
            let brush = solid_brush(&rt)?;
            brush.SetColor(&D2D1_COLOR_F {
                r: color[0],
                g: color[1],
                b: color[2],
                a: 1.,
            });
            let radius = self.side as f32 / 2.;
            rt.FillEllipse(
                &D2D1_ELLIPSE {
                    point: D2D_POINT_2F {
                        x: origin.x as f32 + radius,
                        y: origin.y as f32 + radius,
                    },
                    radiusX: radius,
                    radiusY: radius,
                },
                &brush,
            );
            Ok(())
        })();
        let end = self.surface.EndDraw();
        draw?;
        end?;
        let pulse = device.CreateAnimation()?;
        pulse.AddCubic(0., 0., 1., 0., 0.)?;
        pulse.AddCubic(0.32, 0.32, -0.5, 0., 0.)?;
        pulse.End(0.96, 0.)?;
        self.effect.SetOpacity(&pulse)
    }
}
pub(crate) struct Renderer {
    pub(crate) context: ID2D1DeviceContext,
    pub(crate) chain: IDXGISwapChain1,
    pub(crate) composition: IDCompositionDesktopDevice,
    _target: IDCompositionTarget,
    pub(crate) effect: IDCompositionEffectGroup,
    pub(crate) opacity: Cell<Option<f32>>,
    pub(crate) pulse: Option<Pulse>,
    pub(crate) brush: ID2D1SolidColorBrush,
    pub(crate) percent_format: Option<IDWriteTextFormat>,
    pub(crate) formats_left: Vec<IDWriteTextFormat>,
    pub(crate) formats_right: Vec<IDWriteTextFormat>,
}
impl Renderer {
    unsafe fn new(
        style: SurfaceStyle,
        device: &ID3D11Device,
        hwnd: HWND,
        width: u32,
        height: u32,
        dpi: u32,
        pulse_pos_dip: Option<(f32, f32)>,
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
        let mut formats_left = Vec::new();
        let mut formats_right = Vec::new();
        for (family, locale) in [
            (w!("Segoe UI"), w!("en-US")),
            (w!("Microsoft YaHei UI"), w!("zh-CN")),
        ] {
            for (size, weight) in [
                (
                    if style == SurfaceStyle::Sticky {
                        11.
                    } else {
                        10.5
                    },
                    DWRITE_FONT_WEIGHT_NORMAL,
                ),
                (12.5, DWRITE_FONT_WEIGHT_NORMAL),
                (
                    if style == SurfaceStyle::Sticky {
                        14.
                    } else {
                        14.5
                    },
                    if style == SurfaceStyle::Sticky {
                        DWRITE_FONT_WEIGHT_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    },
                ),
                (19.0, DWRITE_FONT_WEIGHT_SEMI_BOLD),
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
                    if style == SurfaceStyle::Sticky {
                        let sign = write.CreateEllipsisTrimmingSign(&format)?;
                        format.SetTrimming(
                            &DWRITE_TRIMMING {
                                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                                ..Default::default()
                            },
                            &sign,
                        )?;
                    }
                    format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                    format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                    format.SetTextAlignment(align)?;
                    bucket.push(format);
                }
            }
        }
        let percent_format = if style == SurfaceStyle::Sticky {
            let fmt = write.CreateTextFormat(
                w!("Consolas"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                11.,
                w!("en-US"),
            )?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            Some(fmt)
        } else {
            None
        };
        let brush = solid_brush(&context.cast()?)?;
        let pulse = match pulse_pos_dip {
            Some((x, y)) => Some(Pulse::new(
                &composition,
                &visual,
                &context.GetDevice()?,
                dpi,
                x,
                y,
            )?),
            None => None,
        };
        Ok(Self {
            context,
            chain,
            composition,
            _target: target,
            effect,
            opacity: Cell::new(None),
            pulse,
            brush,
            percent_format,
            formats_left,
            formats_right,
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
unsafe fn solid_brush(target: &ID2D1RenderTarget) -> Result<ID2D1SolidColorBrush> {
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
pub(crate) struct Canvas<'a> {
    pub(crate) rt: ID2D1RenderTarget,
    pub(crate) brush: &'a ID2D1SolidColorBrush,
    pub(crate) formats_left: &'a [IDWriteTextFormat],
    pub(crate) formats_right: &'a [IDWriteTextFormat],
}
impl Canvas<'_> {
    pub(crate) unsafe fn ink(&self, [r, g, b, a]: Rgba) {
        self.brush.SetColor(&D2D1_COLOR_F { r, g, b, a });
    }
    pub(crate) unsafe fn round(&self, area: D2D_RECT_F, radius: f32, color: Rgba) {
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
    pub(crate) unsafe fn text(&self, text: &str, area: D2D_RECT_F, size: usize, color: Rgba) {
        self.text_aligned(text, area, size, color, false);
    }
    pub(crate) unsafe fn text_right(&self, text: &str, area: D2D_RECT_F, size: usize, color: Rgba) {
        self.text_aligned(text, area, size, color, true);
    }
    unsafe fn text_aligned(
        &self,
        text: &str,
        area: D2D_RECT_F,
        size: usize,
        color: Rgba,
        right: bool,
    ) {
        self.ink(color);
        let format = if right {
            &self.formats_right[size]
        } else {
            &self.formats_left[size]
        };
        self.rt.DrawText(
            &text.encode_utf16().collect::<Vec<_>>(),
            format,
            &area,
            self.brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SurfaceStyle {
    Overlay,
    Sticky,
}
pub(crate) unsafe fn render_frame(
    cached: &mut Option<Renderer>,
    hwnd: HWND,
    (width, height, dpi): (u32, u32, u32),
    pulse: Option<(f32, f32)>,
    style: SurfaceStyle,
    draw: impl Fn(&Renderer) -> Result<()>,
) -> Result<()> {
    for attempt in 0..2 {
        if cached.is_none() {
            let build = |kind| Renderer::new(style, &d3d(kind)?, hwnd, width, height, dpi, pulse);
            *cached =
                Some(build(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| build(D3D_DRIVER_TYPE_WARP))?);
        }
        match draw(cached.as_ref().unwrap()) {
            Ok(()) => return Ok(()),
            Err(e) => {
                *cached = None;
                if attempt == 1
                    || !matches!(
                        e.code(),
                        DXGI_ERROR_DEVICE_REMOVED
                            | DXGI_ERROR_DEVICE_RESET
                            | D2DERR_RECREATE_TARGET
                    )
                {
                    return Err(e);
                }
            }
        }
    }
    unreachable!()
}
