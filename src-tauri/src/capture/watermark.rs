#![cfg(windows)]

use anyhow::{Context, Result};
use windows::core::{w, Interface};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory, ID2D1Factory1,
    ID2D1PathGeometry, ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_OPTIONS,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_LINE_JOIN_ROUND,
    D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};

const NAME: &str = "Afterpiece";

pub struct Stamp {
    target: ID2D1DeviceContext,
    _bitmap: ID2D1Bitmap1,
    lime: ID2D1SolidColorBrush,
    ink: ID2D1SolidColorBrush,
    text_brush: ID2D1SolidColorBrush,
    shadow: ID2D1SolidColorBrush,
    arc: ID2D1PathGeometry,
    triangle: ID2D1PathGeometry,
    stroke: ID2D1StrokeStyle,
    layout: IDWriteTextLayout,
    logo: f32,
    origin_x: f32,
    origin_y: f32,
    text_x: f32,
    text_y: f32,
}

impl Stamp {
    pub fn on_texture(texture: &ID3D11Texture2D, width: u32, height: u32) -> Result<Self> {
        let surface: IDXGISurface = texture.cast().context("watermark surface")?;
        let d3d = unsafe { texture.GetDevice().context("watermark device")? };
        let dxgi: IDXGIDevice = d3d.cast().context("dxgi device")?;
        let factory: ID2D1Factory1 = unsafe {
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).context("d2d factory")?
        };
        let d2d = unsafe { factory.CreateDevice(&dxgi).context("d2d device")? };
        let target = unsafe {
            d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .context("d2d context")?
        };
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: windows::Win32::Graphics::Direct2D::Common::D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS(
                D2D1_BITMAP_OPTIONS_TARGET.0 | D2D1_BITMAP_OPTIONS_CANNOT_DRAW.0,
            ),
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let bitmap = unsafe {
            target
                .CreateBitmapFromDxgiSurface(&surface, Some(&props))
                .context("watermark bitmap")?
        };
        unsafe {
            target.SetTarget(&bitmap);
            target.SetDpi(96.0, 96.0);
            target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }

        let unit = (height as f32 / 1080.0).clamp(0.72, 2.2);
        let logo = (44.0 * unit).clamp(32.0, 84.0);
        let font = (22.0 * unit).clamp(18.0, 42.0);
        let margin = (24.0 * unit).clamp(16.0, 48.0);
        let gap = (8.0 * unit).max(6.0);

        let write: IDWriteFactory = unsafe {
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).context("directwrite")?
        };
        let format = text_format(&write, font)?;
        let letters: Vec<u16> = NAME.encode_utf16().collect();
        let layout = unsafe {
            write
                .CreateTextLayout(&letters, &format, 800.0, logo)
                .context("watermark text")?
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics).context("text metrics")? };
        let _ = letters;

        // Top-right corner: games keep health, money and chat at the bottom left.
        let mark_w = logo + gap + metrics.widthIncludingTrailingWhitespace;
        let origin_x = (width as f32 - margin - mark_w).max(margin);
        let origin_y = margin;
        let text_x = origin_x + logo + gap;
        let text_y = origin_y;

        let lime = brush(&target, 198.0 / 255.0, 245.0 / 255.0, 74.0 / 255.0, 0.68)?;
        let ink = brush(&target, 20.0 / 255.0, 32.0 / 255.0, 6.0 / 255.0, 0.68)?;
        let text_brush = brush(&target, 1.0, 1.0, 1.0, 0.68)?;
        let shadow = brush(&target, 0.0, 0.0, 0.0, 0.4)?;
        let (arc, triangle) = logo_paths(&factory)?;
        let stroke = unsafe {
            let style = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 1.0,
                dashStyle: D2D1_DASH_STYLE_SOLID,
                dashOffset: 0.0,
            };
            ID2D1Factory::CreateStrokeStyle(&factory, &style, None).context("stroke")?
        };

        Ok(Self {
            target,
            _bitmap: bitmap,
            lime,
            ink,
            text_brush,
            shadow,
            arc,
            triangle,
            stroke,
            layout,
            logo,
            origin_x,
            origin_y,
            text_x,
            text_y,
        })
    }

    pub fn paint(&self) -> Result<()> {
        let scale = self.logo / 1024.0;
        let placed = Matrix3x2 {
            M11: scale,
            M22: scale,
            M31: self.origin_x,
            M32: self.origin_y,
            ..Default::default()
        };
        let identity = Matrix3x2 {
            M11: 1.0,
            M22: 1.0,
            ..Default::default()
        };
        let tile = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: 1024.0,
                bottom: 1024.0,
            },
            radiusX: 260.0,
            radiusY: 260.0,
        };
        unsafe {
            self.target.BeginDraw();
            self.target.SetTransform(&placed);
            self.target.FillRoundedRectangle(&tile, &self.lime);
            self.target.DrawGeometry(&self.arc, &self.ink, 100.0, &self.stroke);
            self.target.FillGeometry(&self.triangle, &self.ink, None);
            self.target.SetTransform(&identity);
            let shift = (self.logo * 0.035).max(1.0);
            self.target.DrawTextLayout(
                D2D_POINT_2F {
                    x: self.text_x + shift,
                    y: self.text_y + shift,
                },
                &self.layout,
                &self.shadow,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            self.target.DrawTextLayout(
                D2D_POINT_2F {
                    x: self.text_x,
                    y: self.text_y,
                },
                &self.layout,
                &self.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            self.target.EndDraw(None, None).context("draw watermark")?;
        }
        Ok(())
    }
}

fn text_format(write: &IDWriteFactory, size: f32) -> Result<IDWriteTextFormat> {
    let format = unsafe {
        match write.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-us"),
        ) {
            Ok(format) => format,
            Err(_) => write
                .CreateTextFormat(
                    w!("Arial"),
                    None,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )
                .context("watermark font")?,
        }
    };
    unsafe {
        format
            .SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)
            .context("text alignment")?;
        format
            .SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)
            .context("paragraph alignment")?;
    }
    Ok(format)
}

fn brush(
    target: &ID2D1RenderTarget,
    r: f32,
    g: f32,
    b: f32,
    a: f32,
) -> Result<ID2D1SolidColorBrush> {
    let color = D2D1_COLOR_F { r, g, b, a };
    unsafe {
        target
            .CreateSolidColorBrush(&color, None)
            .context("watermark brush")
    }
}

fn logo_paths(factory: &ID2D1Factory) -> Result<(ID2D1PathGeometry, ID2D1PathGeometry)> {
    let arc = unsafe { factory.CreatePathGeometry().context("arc path")? };
    let triangle = unsafe { factory.CreatePathGeometry().context("triangle path")? };
    unsafe {
        let sink = arc.Open().context("arc sink")?;
        sink.BeginFigure(point(560.0, 250.0), D2D1_FIGURE_BEGIN_HOLLOW);
        let segment = D2D1_ARC_SEGMENT {
            point: point(560.0, 774.0),
            size: D2D_SIZE_F {
                width: 270.0,
                height: 270.0,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        };
        sink.AddArc(&segment);
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close().context("arc close")?;

        let sink = triangle.Open().context("triangle sink")?;
        sink.BeginFigure(point(500.0, 340.0), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLine(point(790.0, 512.0));
        sink.AddLine(point(500.0, 684.0));
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close().context("triangle close")?;
    }
    Ok((arc, triangle))
}

fn point(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}
