use super::{Options, panel::Paint};
use std::{error::Error, rc::Rc};
use winit::window::Window;

pub(super) trait Renderer: Sized {
    fn new(window: &Rc<Window>, options: Options) -> Result<Self, Box<dyn Error>>;
    fn draw(&mut self, window: &Window, paint: Vec<Paint>) -> Result<(), Box<dyn Error>>;
}

pub(super) fn fit_font(size: f64, scale: f64, width: f64, limit: f64) -> f64 {
    if width > limit && width > 0. {
        (size * limit / width).max((8. * scale).min(size))
    } else {
        size
    }
}

#[cfg(not(target_os = "macos"))]
use super::panel::Rect;

#[cfg(not(target_os = "macos"))]
impl Paint {
    pub fn bounds(&self) -> Rect {
        match self {
            Self::Fill(r, _) | Self::Text(r, ..) => *r,
        }
    }
}

#[cfg(not(target_os = "macos"))]
#[derive(Clone, Copy)]
pub(super) struct Scale(pub f64);

#[cfg(not(target_os = "macos"))]
impl Scale {
    pub fn px(self, v: i32) -> i32 {
        (f64::from(v) * self.0).round() as i32
    }

    pub fn rect(self, Rect(x, y, w, h): Rect) -> Rect {
        let left = self.px(x);
        let top = self.px(y);
        Rect(left, top, self.px(x + w) - left, self.px(y + h) - top)
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) enum Damage {
    Full,
    Partial(Vec<Rect>),
}

#[cfg(not(target_os = "macos"))]
impl Damage {
    pub fn between(previous: &[Paint], next: &[Paint]) -> Self {
        if previous.is_empty() || previous.len() != next.len() {
            return Self::Full;
        }
        let mut changed = Vec::new();
        for (old, new) in previous.iter().zip(next) {
            if old == new {
                continue;
            }
            if old.bounds() != new.bounds() {
                return Self::Full;
            }
            changed.push(new.bounds());
        }
        Self::Partial(changed)
    }
}
