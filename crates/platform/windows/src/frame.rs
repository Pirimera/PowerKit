//! PowerToys FrameDrawer port: D2D hollow rounded ring on the AlwaysTop border HWND.
use std::cell::RefCell;
use windows::{
    Win32::{
        Foundation::HWND as D2D_HWND,
        Graphics::{
            Direct2D::{
                Common::{
                    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
                    D2D1_FILL_MODE_ALTERNATE, D2D1_PIXEL_FORMAT,
                },
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_FACTORY_TYPE_MULTI_THREADED,
                D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
                D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT,
                D2D1CreateFactory, ID2D1Factory, ID2D1Geometry, ID2D1HwndRenderTarget,
                ID2D1SolidColorBrush,
            },
            Dxgi::Common::DXGI_FORMAT_UNKNOWN,
        },
    },
    core::Interface,
};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Dwm::{
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DWMWCP_ROUND, DWMWCP_ROUNDSMALL,
        DwmGetColorizationColor, DwmGetWindowAttribute,
    },
    UI::HiDpi::GetDpiForWindow,
};
/// FrameDrawer keeps this many transparent pixels outside its stroke. The
/// border HWND must reserve them in addition to the requested visible width.
const OUTER_INSET: i32 = 1;
/// Paint under the composited edge by one physical pixel. This is extra
/// coverage behind the window, independent of DPI and visible stroke width.
const WINDOW_OVERLAP: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Corners {
    pub window_radius: f32,
    pub rounded: bool,
}
thread_local! {
    static FACTORY: RefCell<Option<ID2D1Factory>> = const { RefCell::new(None) };
}
pub struct FrameDrawer {
    window: HWND,
    target: Option<ID2D1HwndRenderTarget>,
    brush: Option<ID2D1SolidColorBrush>,
    size: D2D_SIZE_U,
    /// What the window currently shows; `None` after the target was recreated or the ring was shown again.
    painted: Option<PaintKey>,
}
/// Every input that changes the ring's pixels. Equal keys draw the same frame.
#[derive(Clone, Copy, PartialEq, Debug)]
struct PaintKey {
    width: i32,
    height: i32,
    rgb: u32,
    alpha: u32,
    thickness: i32,
    corners: Corners,
}
impl PaintKey {
    fn new(frame: RECT, rgb: u32, alpha: f32, thickness: i32, corners: Corners) -> Self {
        Self {
            width: frame.right - frame.left,
            height: frame.bottom - frame.top,
            rgb,
            alpha: alpha.to_bits(),
            thickness,
            corners,
        }
    }
}
/// A failed draw may have overwritten the old pixels. Retry even if the next
/// request has exactly the same dimensions, colour and corner radius.
fn paint_if_changed(
    last: Option<PaintKey>,
    next: PaintKey,
    draw: impl FnOnce() -> bool,
) -> Option<PaintKey> {
    (last == Some(next) || draw()).then_some(next)
}
impl FrameDrawer {
    pub(crate) fn new(window: HWND) -> Self {
        Self {
            window,
            target: None,
            brush: None,
            size: D2D_SIZE_U::default(),
            painted: None,
        }
    }
    /// The caller has positioned the borderless popup, so its local rectangle
    /// is already the physical pixel size required by the render target.
    pub(crate) fn paint(
        &mut self,
        frame: RECT,
        rgb: u32,
        alpha: f32,
        thickness: i32,
        corners: Corners,
    ) -> bool {
        let key = PaintKey::new(frame, rgb, alpha, thickness, corners);
        self.painted = paint_if_changed(self.painted, key, || {
            self.ensure_targets(rect_size(frame))
                && self.render(frame, convert_color(rgb, alpha), thickness, corners)
        });
        self.painted.is_some()
    }
    /// Forces the next paint to reach D2D, for a ring that was hidden and shown again.
    pub fn invalidate(&mut self) {
        self.painted = None;
    }
    fn ensure_targets(&mut self, size: D2D_SIZE_U) -> bool {
        if self.target.is_some() && self.size.width == size.width && self.size.height == size.height
        {
            return true;
        }
        // SAFETY: the UI thread owns the render target and the size lives for the call.
        if let Some(target) = &self.target
            && unsafe { target.Resize(&size) }.is_ok()
        {
            self.size = size;
            return true;
        }
        self.brush = None;
        self.target = None;
        let Some(factory) = factory() else {
            return false;
        };
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_UNKNOWN,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: D2D_HWND(self.window),
            pixelSize: size,
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        // SAFETY: hwnd is our live layered border window; factory is created on this UI thread.
        let target = unsafe { factory.CreateHwndRenderTarget(&props, &hwnd_props) }.ok();
        let Some(target) = target else {
            return false;
        };
        // SAFETY: this live UI-thread target creates and owns the brush's resources.
        let brush = unsafe {
            target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)
        }
        .ok();
        let Some(brush) = brush else {
            return false;
        };
        self.target = Some(target);
        self.brush = Some(brush);
        self.size = size;
        true
    }
    fn render(
        &mut self,
        frame: RECT,
        color: D2D1_COLOR_F,
        thickness: i32,
        corners: Corners,
    ) -> bool {
        let (Some(target), Some(brush)) = (&self.target, &self.brush) else {
            return false;
        };
        // Do not clear the frame until we know its replacement can be drawn.
        let Some(geometry) =
            factory().and_then(|factory| border_geometry(&factory, frame, thickness, corners))
        else {
            return false;
        };
        // SAFETY: this UI-thread drawer keeps its target, compatible brush and
        // geometry alive through the complete BeginDraw/EndDraw pair.
        let result = unsafe {
            brush.SetColor(&color);
            target.BeginDraw();
            target.Clear(Some(&D2D1_COLOR_F::default()));
            target.FillGeometry(&geometry, brush, None);
            target.EndDraw(None, None)
        };
        if result.is_err() {
            // This also handles D2DERR_RECREATE_TARGET. Rebuild the pair on the
            // next sync rather than reusing a potentially lost device.
            self.brush = None;
            self.target = None;
            return false;
        }
        true
    }
}
/// Releases the cached factory on the UI thread during shutdown, after every ring
/// is gone. Left to the thread-local destructor at process exit, the release
/// raised exception 0x87A in KERNELBASE after a session that had drawn a ring.
pub fn release_factory() {
    let factory = FACTORY.with(|slot| slot.borrow_mut().take());
    drop(factory);
}
fn factory() -> Option<ID2D1Factory> {
    FACTORY.with(|slot| {
        if let Some(existing) = slot.borrow().as_ref() {
            return Some(existing.clone());
        }
        // SAFETY: D2D returns an owned factory. Hold no borrow across creation
        // because the UI thread can dispatch another window message.
        let created =
            unsafe { D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_MULTI_THREADED, None) }
                .ok()?;
        let mut slot = slot.borrow_mut();
        Some(slot.get_or_insert_with(|| created.clone()).clone())
    })
}
fn rect_size(rect: RECT) -> D2D_SIZE_U {
    D2D_SIZE_U {
        width: (rect.right - rect.left).max(0) as u32,
        height: (rect.bottom - rect.top).max(0) as u32,
    }
}
fn convert_color(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (rgb & 0xff) as f32 / 255.0,
        g: ((rgb >> 8) & 0xff) as f32 / 255.0,
        b: ((rgb >> 16) & 0xff) as f32 / 255.0,
        a: alpha,
    }
}
fn inset_rect(rect: D2D_RECT_F, amount: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: rect.left + amount,
        top: rect.top + amount,
        right: rect.right - amount,
        bottom: rect.bottom - amount,
    }
}
/// Reserve the requested width outside the window, even for a 1 px border.
pub(crate) fn popup_rect(bounds: RECT, thickness: i32) -> RECT {
    let pad = thickness + OUTER_INSET;
    RECT {
        left: bounds.left - pad,
        top: bounds.top - pad,
        right: bounds.right + pad,
        bottom: bounds.bottom + pad,
    }
}
fn outer_rect(rect: RECT) -> D2D_RECT_F {
    inset_rect(
        D2D_RECT_F {
            left: rect.left as f32,
            top: rect.top as f32,
            right: rect.right as f32,
            bottom: rect.bottom as f32,
        },
        OUTER_INSET as f32,
    )
}
fn rectangle_geometry(
    factory: &ID2D1Factory,
    rect: D2D_RECT_F,
    radius: f32,
) -> Option<ID2D1Geometry> {
    // SAFETY: the factory is held on the UI thread and copies the local
    // rectangle during creation. The returned geometry owns its COM reference.
    unsafe {
        if radius > 0.0 {
            factory
                .CreateRoundedRectangleGeometry(&D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: radius,
                    radiusY: radius,
                })
                .ok()?
                .cast()
                .ok()
        } else {
            factory.CreateRectangleGeometry(&rect).ok()?.cast().ok()
        }
    }
}
fn border_geometry(
    factory: &ID2D1Factory,
    frame: RECT,
    thickness: i32,
    corners: Corners,
) -> Option<ID2D1Geometry> {
    let edge = outer_rect(frame);
    let width = thickness as f32;
    // DWM reports the window's radius. Keep both arcs concentric with it.
    // A square exterior still needs to fill around a rounded window.
    let outer_radius = if corners.rounded && corners.window_radius > 0.0 {
        corners.window_radius + width
    } else {
        0.0
    };
    let outer = rectangle_geometry(factory, edge, outer_radius)?;
    let inner = inset_rect(edge, width + WINDOW_OVERLAP);
    if inner.left >= inner.right || inner.top >= inner.bottom {
        return Some(outer);
    }
    let inner = rectangle_geometry(
        factory,
        inner,
        (corners.window_radius - WINDOW_OVERLAP).max(0.0),
    )?;
    // SAFETY: both geometries belong to this factory and remain live for the
    // call. The returned group holds its own references to them.
    unsafe { factory.CreateGeometryGroup(D2D1_FILL_MODE_ALTERNATE, &[Some(outer), Some(inner)]) }
        .ok()?
        .cast()
        .ok()
}
pub fn scale_factor(hwnd: HWND) -> f32 {
    // SAFETY: this handle-only query returns zero for a stale window.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let dpi = if dpi == 0 { 96 } else { dpi };
    dpi as f32 / 96.0
}
pub fn corners_radius(preference: i32) -> i32 {
    match preference {
        x if x == DWMWCP_ROUND || x == DWMWCP_DEFAULT => 8,
        x if x == DWMWCP_ROUNDSMALL => 4,
        _ => 0,
    }
}
pub(crate) fn corner_radius(hwnd: HWND, scale: f32) -> f32 {
    let mut preference = -1i32;
    // SAFETY: preference is a writable DWORD on this thread for the call.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw mut preference).cast(),
            4,
        );
    }
    corners_radius(preference) as f32 * scale
}
pub fn accent_color() -> u32 {
    if let Ok(settings) = windows::UI::ViewManagement::UISettings::new()
        && let Ok(color) = settings.GetColorValue(windows::UI::ViewManagement::UIColorType::Accent)
    {
        return u32::from(color.R) | (u32::from(color.G) << 8) | (u32::from(color.B) << 16);
    }
    let mut color = 0u32;
    let mut opaque = 0i32;
    // SAFETY: both output pointers refer to live local values of the requested size.
    if unsafe { DwmGetColorizationColor(&mut color, &mut opaque) } == 0 {
        let r = (color >> 16) & 0xff;
        let g = (color >> 8) & 0xff;
        let b = color & 0xff;
        return r | (g << 8) | (b << 16);
    }
    0x00d4_7800
}
#[cfg(test)]
mod tests {
    use super::*;

    fn filled(geometry: &ID2D1Geometry, x: f32, y: f32) -> bool {
        // Use the point type exposed by the existing Direct2D bindings.
        let mut point = windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE::default().point;
        point.X = x;
        point.Y = y;
        // SAFETY: the test thread owns the geometry, the point is passed by
        // value and no transform pointer is supplied.
        unsafe { geometry.FillContainsPoint(point, None, 0.01) }
            .unwrap()
            .as_bool()
    }

    #[test]
    fn ring_overlaps_the_window_by_one_pixel_without_losing_visible_width() {
        let factory = factory().unwrap();
        release_factory();
        let window = RECT {
            left: 100,
            top: 100,
            right: 500,
            bottom: 300,
        };
        for stroke in [1, 4, 5, 6, 8, 32, 64] {
            let frame = popup_rect(window, stroke);
            for radius in [0.0, 8.0, 16.0] {
                let corners = Corners {
                    window_radius: radius,
                    rounded: true,
                };
                let ring = border_geometry(&factory, frame, stroke, corners).unwrap();
                for (distance, expected) in [
                    (-(stroke as f32) - 0.5, false),
                    (-(stroke as f32) + 0.5, true),
                    (-0.5, true),
                    (0.5, true),
                    (1.5, false),
                ] {
                    for (x, y) in [
                        (window.left as f32 + distance, 200.0),
                        (window.right as f32 - distance, 200.0),
                        (300.0, window.top as f32 + distance),
                        (300.0, window.bottom as f32 - distance),
                    ] {
                        assert_eq!(
                            filled(&ring, x, y),
                            expected,
                            "stroke {stroke}, radius {radius}, point ({x}, {y})"
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn both_border_shapes_follow_the_window_at_the_inner_corner() {
        let factory = factory().unwrap();
        release_factory();
        let window = RECT {
            left: 100,
            top: 100,
            right: 500,
            bottom: 300,
        };
        for stroke in [1, 4, 32, 64] {
            let frame = popup_rect(window, stroke);
            for radius in [4.0, 8.0, 10.0, 12.0, 16.0] {
                for rounded in [true, false] {
                    let corners = Corners {
                        window_radius: radius,
                        rounded,
                    };
                    let ring = border_geometry(&factory, frame, stroke, corners).unwrap();
                    // Sample on the diagonal through the top-left DWM arc.
                    let center = window.left as f32 + radius;
                    for (distance, expected) in [(-0.5, true), (0.5, true), (1.5, false)] {
                        let d = center - (radius - distance) * std::f32::consts::FRAC_1_SQRT_2;
                        assert_eq!(
                            filled(&ring, d, d),
                            expected,
                            "stroke {stroke}, {corners:?}, distance {distance}"
                        );
                    }
                    let outer = window.left as f32 - stroke as f32 + 0.5;
                    assert_eq!(filled(&ring, outer, outer), !rounded);
                }
            }
        }
    }
    #[test]
    fn corner_preference_matches_powertoys_radii() {
        assert_eq!(corners_radius(DWMWCP_DEFAULT), 8);
        assert_eq!(corners_radius(DWMWCP_ROUND), 8);
        assert_eq!(corners_radius(DWMWCP_ROUNDSMALL), 4);
        assert_eq!(corners_radius(-1), 0);
        assert_eq!(corners_radius(1), 0);
    }
    fn key(width: i32, alpha: f32) -> PaintKey {
        PaintKey::new(
            RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: 50,
            },
            0x00d4_7800,
            alpha,
            4,
            Corners {
                window_radius: 8.0,
                rounded: true,
            },
        )
    }
    #[test]
    fn first_paint_and_any_changed_input_reach_d2d() {
        let first = key(200, 1.0);
        assert_eq!(paint_if_changed(None, first, || true), Some(first));
        for next in [
            key(201, 1.0),
            key(200, 0.5),
            PaintKey {
                height: 55,
                ..first
            },
            PaintKey {
                rgb: 0x0000_ff00,
                ..first
            },
            PaintKey {
                thickness: 6,
                ..first
            },
            PaintKey {
                corners: Corners {
                    window_radius: 4.0,
                    ..first.corners
                },
                ..first
            },
            PaintKey {
                corners: Corners {
                    rounded: false,
                    ..first.corners
                },
                ..first
            },
        ] {
            assert_eq!(paint_if_changed(Some(first), next, || true), Some(next));
        }
    }
    #[test]
    fn failed_draw_retries_the_same_frame_then_skips_repeats() {
        let old = key(200, 1.0);
        let next = key(200, 0.5);
        let failed = paint_if_changed(Some(old), next, || false);
        assert_eq!(failed, None);
        let retried = paint_if_changed(failed, next, || true);
        assert_eq!(retried, Some(next));
        assert_eq!(
            paint_if_changed(retried, next, || panic!("unexpected repaint")),
            retried
        );
    }
}
