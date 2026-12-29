#[cfg(test)]
mod tests;

use super::{
    Options,
    panel::{Paint, Rect, TextAlign},
    render::{self, Damage, Scale},
};
use std::{collections::HashMap, error::Error, rc::Rc};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};
use winsafe::{
    COLORREF, HBITMAP, HBRUSH, HFONT, HRGN, HWND, LOGFONT, POINT, RECT, SIZE, co,
    guard::DeleteObjectGuard,
};

struct BackBuffer {
    bitmap: DeleteObjectGuard<HBITMAP>,
    size: SIZE,
    scale: f64,
    paint: Vec<Paint>,
}

pub(super) struct Renderer {
    pub hwnd: HWND,
    previous: Option<BackBuffer>,
    strip: bool,
    fonts: HashMap<i32, DeleteObjectGuard<HFONT>>,
    brushes: HashMap<u32, DeleteObjectGuard<HBRUSH>>,
}

pub(super) const KEY: u32 = 0xff00ff;

pub(super) fn color(rgb: u32) -> COLORREF {
    let [_, r, g, b] = rgb.to_be_bytes();
    COLORREF::from_rgb(r, g, b)
}

impl Renderer {
    fn set_opacity(&self, opacity: u8) -> winsafe::SysResult<()> {
        self.hwnd
            .set_style_ex(self.hwnd.style_ex() | co::WS_EX::LAYERED);
        self.hwnd.SetLayeredWindowAttributes(
            color(KEY),
            (u16::from(opacity) * 255 / 100) as u8,
            co::LWA::ALPHA,
        )
    }

    pub(super) fn restore_opacity(&self, opacity: u8) -> winsafe::SysResult<()> {
        // Showing an interactive window makes winit rebuild its extended styles.
        if !self.hwnd.style_ex().has(co::WS_EX::LAYERED) {
            self.set_opacity(opacity)?;
        }
        Ok(())
    }

    fn font(&mut self, height: i32) -> winsafe::SysResult<&HFONT> {
        if let std::collections::hash_map::Entry::Vacant(entry) = self.fonts.entry(height) {
            let mut font = LOGFONT::new_face(-height, "Segoe UI");
            font.lfWeight = co::FW::NORMAL;
            font.lfQuality = if self.strip {
                co::QUALITY::NONANTIALIASED
            } else {
                co::QUALITY::ANTIALIASED
            };
            entry.insert(HFONT::CreateFontIndirect(&font)?);
        }
        Ok(&self.fonts[&height])
    }
}

impl render::Renderer for Renderer {
    fn new(window: &Rc<Window>, options: Options) -> Result<Self, Box<dyn Error>> {
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            return Err("Expected Win32".into());
        };
        let mut found = None;
        winsafe::EnumThreadWindows(winsafe::GetCurrentThreadId(), |hwnd| {
            if hwnd.ptr() as isize == handle.hwnd.get() {
                found = Some(hwnd)
            }
            true
        })?;
        let hwnd = found.ok_or("Cannot locate the native window")?;
        let renderer = Self {
            hwnd,
            previous: None,
            strip: options.strip,
            fonts: HashMap::new(),
            brushes: HashMap::new(),
        };
        if !options.strip {
            if options.click_through {
                window.set_cursor_hittest(false)?;
            }
            renderer.set_opacity(options.opacity)?;
        }
        Ok(renderer)
    }

    fn draw(&mut self, window: &Window, paint: Vec<Paint>) -> Result<(), Box<dyn Error>> {
        let size = window.inner_size();
        let scale = window.scale_factor();
        let pixels = Scale(scale);
        let rect = |area| {
            let Rect(x, y, w, h) = pixels.rect(area);
            RECT {
                left: x,
                right: x + w,
                top: y,
                bottom: y + h,
            }
        };
        let target = self.hwnd.GetDC()?;
        let dc = target.CreateCompatibleDC()?;
        let size = SIZE::with(size.width as i32, size.height as i32);
        let mut buffer = match self.previous.take() {
            Some(b) if b.size == size && b.scale == scale => b,
            _ => BackBuffer {
                bitmap: target.CreateCompatibleBitmap(size.cx, size.cy)?,
                size,
                scale,
                paint: Vec::new(),
            },
        };
        let selected = dc.SelectObject(&*buffer.bitmap)?;
        dc.SetBkMode(co::BKMODE::TRANSPARENT)?;
        let damage = match Damage::between(&buffer.paint, &paint) {
            Damage::Full => None,
            Damage::Partial(changed) => {
                let region = HRGN::CreateRectRgn(RECT::default())?;
                for r in changed {
                    let area = HRGN::CreateRectRgn(rect(r))?;
                    region.CombineRgn(&region, &area, co::RGN::OR)?;
                }
                Some(region)
            }
        };
        if let Some(region) = &damage {
            dc.SelectClipRgn(region)?;
        }
        for op in &paint {
            if damage
                .as_ref()
                .is_some_and(|r| !r.RectInRegion(rect(op.bounds())))
            {
                continue;
            }
            match *op {
                Paint::Fill(r, rgb) => {
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        self.brushes.entry(rgb)
                    {
                        entry.insert(HBRUSH::CreateSolidBrush(color(rgb))?);
                    }
                    dc.FillRect(rect(r), &self.brushes[&rgb])?;
                }
                Paint::Text(r, ref text, size, rgb, align) if !text.is_empty() => {
                    let mut area = rect(r);
                    let height = pixels.px(size);
                    let first = dc.SelectObject(self.font(height)?)?;
                    let width = dc.GetTextExtentPoint32(text)?.cx;
                    let limit = area.right - area.left;
                    let _fit = if width > limit {
                        drop(first);
                        let fitted =
                            render::fit_font(height.into(), scale, width.into(), limit.into());
                        Some(dc.SelectObject(self.font(fitted.floor() as i32)?)?)
                    } else {
                        None
                    };
                    dc.SetTextColor(color(rgb))?;
                    let align = match align {
                        TextAlign::Left => co::DT::LEFT,
                        TextAlign::Center => co::DT::CENTER,
                        TextAlign::Right => co::DT::RIGHT,
                    };
                    dc.DrawText(
                        text,
                        &mut area,
                        align
                            | co::DT::VCENTER
                            | co::DT::SINGLELINE
                            | co::DT::NOPREFIX
                            | co::DT::END_ELLIPSIS,
                    )?;
                }
                _ => {}
            }
        }
        target.BitBlt(POINT::new(), size, &dc, POINT::new(), co::ROP::SRCCOPY)?;
        drop(selected);
        buffer.paint = paint;
        self.previous = Some(buffer);
        Ok(())
    }
}
