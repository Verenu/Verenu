//! Lets the system write what Inter has no letters for. See `text.rs`.
use super::raster::Rgb;
use super::text::Picture;

#[cfg(target_os = "linux")]
use linux as system;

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
