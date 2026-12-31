//! Lets the system write what Inter has no letters for. See `text.rs`.
use super::raster::Rgb;
use super::text::Picture;

#[cfg(target_os = "linux")]
use linux as system;
#[cfg(target_os = "macos")]
use macos as system;
#[cfg(target_os = "windows")]
use windows_text as system;

pub(super) fn write(text: &str, size: f64, ratio: f64, color: Rgb) -> Option<Picture> {
    system::write(text, size, ratio, color)
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{Picture, Rgb};
    use gtk::cairo::{self, Context, Format, ImageSurface};
    use gtk::glib::translate::ToGlibPtr;
    use gtk::pango;

    // GTK links this library already.
    #[link(name = "pangocairo-1.0")]
    extern "C" {
        fn pango_cairo_create_layout(context: *mut cairo::ffi::cairo_t) -> *mut pango::ffi::PangoLayout;
        fn pango_cairo_show_layout(context: *mut cairo::ffi::cairo_t, layout: *mut pango::ffi::PangoLayout);
    }

    fn layout(context: &Context, text: &str, size: f64) -> pango::Layout {
        // The new layout belongs to the caller.
        let layout: pango::Layout = unsafe { gtk::glib::translate::from_glib_full(pango_cairo_create_layout(context.to_raw_none())) };
        let mut font = pango::FontDescription::new();
        font.set_family("sans-serif");
        font.set_weight(pango::Weight::Medium);
        font.set_absolute_size(size * f64::from(pango::SCALE));
        layout.set_font_description(Some(&font));
        layout.set_single_paragraph_mode(true);
        layout.set_text(text);
        layout
    }

    pub(super) fn write(text: &str, size: f64, ratio: f64, color: Rgb) -> Option<Picture> {
        let size = size * ratio;
        let probe = Context::new(ImageSurface::create(Format::ARgb32, 1, 1).ok()?).ok()?;
        let measured = layout(&probe, text, size);
        let (ink, logical) = measured.pixel_extents();
        let up = measured.baseline() / pango::SCALE;
        // One pixel of room, because the extents are rounded.
        let (width, height) = (ink.width() + 2, ink.height() + 2);
        let mut surface = ImageSurface::create(Format::ARgb32, width, height).ok()?;
        {
            let context = Context::new(&surface).ok()?;
            let [r, g, b] = color.map(|value| value / 255.0);
            context.set_source_rgb(r, g, b);
            context.move_to(f64::from(1 - ink.x()), f64::from(1 - ink.y()));
            let words = layout(&context, text, size);
            unsafe { pango_cairo_show_layout(context.to_raw_none(), words.to_glib_none().0) };
        }
        surface.flush();
        let stride = surface.stride() as usize;
        let row = width as usize * 4;
        let data = surface.data().ok()?;
        let pixels = data.chunks(stride).flat_map(|line| &line[..row]).copied().collect();
        Some(Picture { advance: f64::from(logical.width()), left: ink.x() - 1, top: ink.y() - 1 - up, width: width as usize, pixels })
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{Picture, Rgb};
    use core_foundation::attributed_string::CFMutableAttributedString;
    use core_foundation::base::{CFRange, TCFType};
    use core_foundation::string::{CFString, CFStringRef};
    use core_graphics::base::{kCGBitmapByteOrder32Little, kCGImageAlphaPremultipliedFirst};
    use core_graphics::color_space::{kCGColorSpaceSRGB, CGColorSpace};
    use core_graphics::context::CGContext;
    use core_graphics::geometry::CGRect;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use std::ffi::c_void;

    #[link(name = "CoreText", kind = "framework")]
    extern "C" {
        static kCTFontAttributeName: CFStringRef;
        static kCTForegroundColorFromContextAttributeName: CFStringRef;
        fn CTLineCreateWithAttributedString(text: *const c_void) -> *const c_void;
        fn CTLineGetTypographicBounds(line: *const c_void, up: *mut f64, down: *mut f64, gap: *mut f64) -> f64;
        fn CTLineGetImageBounds(line: *const c_void, context: *mut c_void) -> CGRect;
        fn CTLineDraw(line: *const c_void, context: *mut c_void);
    }

    extern "C" {
        fn CFRelease(object: *const c_void);
        fn CFAttributedStringSetAttribute(text: *mut c_void, range: CFRange, name: CFStringRef, value: *const c_void);
    }

    /// The weight that AppKit calls medium.
    const MEDIUM: f64 = 0.23;

    struct Line(*const c_void);

    impl Drop for Line {
        fn drop(&mut self) {
            unsafe { CFRelease(self.0) };
        }
    }

    fn line(text: &str, size: f64) -> Option<Line> {
        let mut words = CFMutableAttributedString::new();
        words.replace_str(&CFString::new(text), CFRange::init(0, 0));
        let all = CFRange::init(0, words.char_len());
        unsafe {
            // A font of AppKit is one of Core Text too.
            let font: *mut AnyObject = msg_send![class!(NSFont), systemFontOfSize: size, weight: MEDIUM];
            let target = words.as_concrete_TypeRef() as *mut c_void;
            CFAttributedStringSetAttribute(target, all, kCTFontAttributeName, font.cast());
            let yes = core_foundation::boolean::CFBoolean::true_value();
            CFAttributedStringSetAttribute(target, all, kCTForegroundColorFromContextAttributeName, yes.as_concrete_TypeRef().cast());
            let line = CTLineCreateWithAttributedString(target);
            (!line.is_null()).then(|| Line(line))
        }
    }

    fn page(width: usize, height: usize) -> Option<CGContext> {
        let space = CGColorSpace::create_with_name(unsafe { kCGColorSpaceSRGB })?;
        let format = kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst;
        Some(CGContext::create_bitmap_context(None, width, height, 8, width * 4, &space, format))
    }

    fn raw(context: &CGContext) -> *mut c_void {
        use core_graphics::sys::CGContextRef as Raw;
        let context: &core_graphics::context::CGContextRef = context;
        std::ptr::from_ref(context).cast_mut().cast::<Raw>().cast()
    }

    pub(super) fn write(text: &str, size: f64, ratio: f64, color: Rgb) -> Option<Picture> {
        // Set at the size it is read at, like in a browser. Small emoji and small letters
        // are wider on a Mac than large ones made smaller.
        let line = line(text, size)?;
        let probe = page(1, 1)?;
        let advance = unsafe { CTLineGetTypographicBounds(line.0, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
        // Counted upwards from the line that the letters stand on.
        let ink = unsafe { CTLineGetImageBounds(line.0, raw(&probe)) };
        let (x, y) = (ink.origin.x * ratio, ink.origin.y * ratio);
        // One pixel of room for soft edges.
        let (left, low) = (x.floor() - 1.0, y.floor() - 1.0);
        let (right, high) = ((x + ink.size.width * ratio).ceil() + 1.0, (y + ink.size.height * ratio).ceil() + 1.0);
        let (width, height) = ((right - left) as usize, (high - low) as usize);
        let mut page = page(width, height)?;
        let [r, g, b] = color.map(|value| value / 255.0);
        page.set_rgb_fill_color(r, g, b, 1.0);
        // This is what makes letters heavier on a Mac.
        page.set_should_smooth_fonts(true);
        page.translate(-left, -low);
        page.scale(ratio, ratio);
        page.set_text_position(0.0, 0.0);
        unsafe { CTLineDraw(line.0, raw(&page)) };
        page.flush();
        Some(Picture { advance: advance * ratio, left: left as i32, top: -high as i32, width, pixels: page.data().to_vec() })
    }
}

#[cfg(target_os = "windows")]
mod windows_text {
    use super::{Picture, Rgb};
    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT};
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1Factory, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_FACTORY_TYPE_SINGLE_THREADED,
        D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_LINE_METRICS, DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
    };
    use windows_numerics::Vector2;

    /// More than the pill has, so the text never reaches the end of its box.
    const ROOM: f32 = 8192.0;

    pub(super) fn write(text: &str, size: f64, ratio: f64, color: Rgb) -> Option<Picture> {
        draw(text, size * ratio, color).inspect_err(|error| log::warn!("could not write a name in the pill: {error}")).ok()
    }

    fn draw(text: &str, size: f64, color: Rgb) -> windows::core::Result<Picture> {
        unsafe {
            let letters: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let font = letters.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size as f32,
                w!("en-us"),
            )?;
            font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let words = letters.CreateTextLayout(&HSTRING::from(text), &font, ROOM, ROOM)?;
            let mut all = DWRITE_TEXT_METRICS::default();
            words.GetMetrics(&mut all)?;
            let mut lines = [DWRITE_LINE_METRICS::default(); 1];
            words.GetLineMetrics(Some(&mut lines), &mut 0)?;
            let over = words.GetOverhangMetrics()?;
            // The ink, from the top left corner of the text's box, with a pixel of room for soft edges.
            let (left, top) = ((-over.left).floor() - 1.0, (-over.top).floor() - 1.0);
            let (right, bottom) = ((ROOM + over.right).ceil() + 1.0, (ROOM + over.bottom).ceil() + 1.0);
            let (width, height) = ((right - left).max(1.0) as i32, (bottom - top).max(1.0) as i32);

            let layout = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..BITMAPINFOHEADER::default()
                },
                ..BITMAPINFO::default()
            };
            let context = CreateCompatibleDC(None);
            let mut start = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(context), &layout, DIB_RGB_COLORS, &mut start, None, 0) {
                Ok(bitmap) => bitmap,
                Err(error) => {
                    let _ = DeleteDC(context);
                    return Err(error);
                }
            };
            let before = SelectObject(context, bitmap.into());
            let paint = || -> windows::core::Result<Vec<u8>> {
                let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                let page = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..D2D1_RENDER_TARGET_PROPERTIES::default()
                })?;
                page.BindDC(context, &RECT { left: 0, top: 0, right: width, bottom: height })?;
                let [r, g, b] = color.map(|value| (value / 255.0) as f32);
                let ink = page.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a: 1.0 }, None)?;
                page.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                page.BeginDraw();
                page.Clear(None);
                page.DrawTextLayout(Vector2 { X: -left, Y: -top }, &words, &ink, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                page.EndDraw(None, None)?;
                let _ = GdiFlush();
                Ok(std::slice::from_raw_parts(start.cast::<u8>(), width as usize * height as usize * 4).to_vec())
            };
            let pixels = paint();
            SelectObject(context, before);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(context);
            Ok(Picture {
                advance: f64::from(all.widthIncludingTrailingWhitespace),
                left: left as i32,
                top: (top - lines[0].baseline).round() as i32,
                width: width as usize,
                pixels: pixels?,
            })
        }
    }
}
