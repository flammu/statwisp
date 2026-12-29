use super::{
    Options,
    panel::{Paint, Rect},
    render::{self, Damage, Scale},
};
use pangocairo::{
    cairo::{Antialias, Context, Format, ImageSurface},
    functions, pango,
};
use std::{error::Error, num::NonZeroU32, rc::Rc};
use winit::window::Window;

pub(super) struct Renderer {
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    buffer: Option<BackBuffer>,
    monitor: bool,
}

struct BackBuffer {
    image: ImageSurface,
    scale: Scale,
    paint: Vec<Paint>,
}

impl render::Renderer for Renderer {
    fn new(window: &Rc<Window>, options: Options) -> Result<Self, Box<dyn Error>> {
        #[cfg(feature = "x11")]
        if options.opacity < 100
            && let Err(error) = super::x11::opacity(window, options.opacity)
        {
            eprintln!("Cannot set monitor opacity: {error}");
        }
        if options.click_through {
            window.set_cursor_hittest(false)?;
        }
        let context = softbuffer::Context::new(window.clone())?;
        Ok(Self {
            surface: softbuffer::Surface::new(&context, window.clone())?,
            buffer: None,
            monitor: !options.activate,
        })
    }

    fn draw(&mut self, window: &Window, paint: Vec<Paint>) -> Result<(), Box<dyn Error>> {
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        self.surface.resize(w, h)?;
        let (width, height) = (size.width as i32, size.height as i32);
        let scale = Scale(window.scale_factor());
        if self.buffer.as_ref().is_none_or(|b| {
            b.image.width() != width || b.image.height() != height || b.scale.0 != scale.0
        }) {
            self.buffer = Some(BackBuffer::new(width, height, scale)?);
        }
        let buffer = self.buffer.as_mut().expect("surface initialized");
        buffer.update(paint, self.monitor)?;
        let mut output = self.surface.buffer_mut()?;
        for (pixel, bytes) in output
            .iter_mut()
            .zip(buffer.image.data()?.as_chunks::<4>().0)
        {
            *pixel = u32::from_ne_bytes(*bytes) & 0xffffff;
        }
        window.pre_present_notify();
        output.present()?;
        Ok(())
    }
}

impl BackBuffer {
    fn new(width: i32, height: i32, scale: Scale) -> Result<Self, pangocairo::cairo::Error> {
        Ok(Self {
            image: ImageSurface::create(Format::Rgb24, width, height)?,
            scale,
            paint: Vec::new(),
        })
    }

    fn update(&mut self, next: Vec<Paint>, monitor: bool) -> Result<(), pangocairo::cairo::Error> {
        let damage = Damage::between(&self.paint, &next);
        if matches!(&damage, Damage::Partial(areas) if areas.is_empty()) {
            return Ok(());
        }
        self.paint.clear();
        let ctx = Context::new(&self.image)?;
        let rectangle = |Rect(x, y, w, h): Rect| {
            ctx.rectangle(x.into(), y.into(), w.into(), h.into());
        };
        if let Damage::Partial(areas) = &damage {
            for &area in areas {
                rectangle(self.scale.rect(area));
            }
            ctx.clip();
        }
        let color = |rgb: u32| {
            let [_, r, g, b] = rgb.to_be_bytes();
            ctx.set_source_rgb(
                f64::from(r) / 255.,
                f64::from(g) / 255.,
                f64::from(b) / 255.,
            );
        };
        // LCD filtering can leave colored pixels outside the damaged text bounds.
        let mut options = ctx.font_options()?;
        options.set_antialias(Antialias::Gray);
        ctx.set_font_options(&options);
        let layout = functions::create_layout(&ctx);
        layout.set_single_paragraph_mode(true);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        let mut font = pango::FontDescription::from_string("Sans");
        let mut measure = |size: f64, weight| {
            font.set_weight(weight);
            font.set_absolute_size(size * f64::from(pango::SCALE));
            layout.set_font_description(Some(&font));
            layout.pixel_size()
        };
        for op in &next {
            if let Damage::Partial(areas) = &damage
                && !areas.iter().any(|&area| intersects(area, op.bounds()))
            {
                continue;
            }
            let area @ Rect(x, y, w, h) = self.scale.rect(op.bounds());
            if w <= 0 || h <= 0 {
                continue;
            }
            match op {
                Paint::Fill(_, rgb) => {
                    color(*rgb);
                    rectangle(area);
                    ctx.fill()?;
                }
                Paint::Text(_, text, size, rgb, align) => {
                    color(*rgb);
                    layout.set_width(-1);
                    layout.set_text(text);
                    let weight = if monitor || *size >= 16 {
                        pango::Weight::Bold
                    } else {
                        pango::Weight::Medium
                    };
                    let mut size = f64::from(self.scale.px(*size));
                    let (mut width, mut height) = measure(size, weight);
                    if width > w {
                        size = render::fit_font(size, self.scale.0, width.into(), w.into()).floor();
                        (width, height) = measure(size, weight);
                        if width > w && size > f64::from(self.scale.px(8)) {
                            (width, height) = measure(size - 1., weight);
                        }
                        if width > w {
                            layout.set_width(w * pango::SCALE);
                            (width, height) = layout.pixel_size();
                        }
                    }
                    ctx.save()?;
                    rectangle(area);
                    ctx.clip();
                    let left = align.offset(f64::from(w - width));
                    ctx.move_to(
                        f64::from(x) + left.round(),
                        f64::from(y) + (f64::from(h - height) / 2.).round(),
                    );
                    functions::show_layout(&ctx, &layout);
                    ctx.restore()?;
                }
            }
        }
        self.paint = next;
        Ok(())
    }
}

fn intersects(Rect(x, y, w, h): Rect, Rect(a, b, c, d): Rect) -> bool {
    x < a + c && a < x + w && y < b + d && b < y + h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::panel::TextAlign;

    #[test]
    fn incremental_repaint_matches_clean_surface() -> Result<(), Box<dyn Error>> {
        let frame = |reading: &str, x| {
            vec![
                Paint::Fill(Rect(0, 0, 132, 40), 0x112233),
                Paint::Fill(Rect(1, 3, 128, 32), 0x152435),
                Paint::Text(
                    Rect(x, 5, 72, 22),
                    reading.into(),
                    14,
                    0xffeeff,
                    TextAlign::Right,
                ),
                Paint::Fill(Rect(70, 4, 3, 26), 0xaa3300),
            ]
        };
        for scale in [Scale(1.), Scale(1.25), Scale(1.5)] {
            let make = || BackBuffer::new(scale.px(132), scale.px(40), scale);
            let mut cached = make()?;
            for (reading, x) in [("100.0%", 3), ("1%", 3), ("--", 3), ("--", 3), ("--", 12)] {
                let mut clean = make()?;
                cached.update(frame(reading, x), true)?;
                clean.update(frame(reading, x), true)?;
                assert!(
                    cached.image.data()?[..] == clean.image.data()?[..],
                    "Mismatched repaint at {}x for {reading:?}, x={x}",
                    scale.0
                );
            }
        }
        Ok(())
    }
}
