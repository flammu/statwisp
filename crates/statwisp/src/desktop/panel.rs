mod accessibility;
mod editor;
mod layout;
mod menu;
mod metrics;
mod monitor;
mod palette;
mod updates;

use super::Command;
pub(super) use accessibility::{ROOT, Semantics};
pub(super) use editor::{Edit, Editor};
pub(super) use layout::{Scroll, Target, fit_display};
pub(super) use menu::Menu;
pub(super) use metrics::{MetricEdit, metrics_size};
pub(super) use palette::Palette;
use statwisp::{i18n::Labels, settings::Settings, view::View};
use winit::{dpi::LogicalSize, event_loop::ActiveEventLoop};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Page {
    Monitor,
    Settings,
    ConfirmQuit,
}

impl Page {
    pub fn window_size(self, settings: &Settings, el: &ActiveEventLoop) -> LogicalSize<u32> {
        match self {
            Self::Monitor => monitor::window_size(settings, el),
            Self::Settings => layout::fit_display(layout::dialog_size(484, 17), el),
            Self::ConfirmQuit => LogicalSize::new(300, 112),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Rect(pub i32, pub i32, pub i32, pub i32);

impl Rect {
    pub fn contains(self, (x, y): (i32, i32)) -> bool {
        x >= self.0 && y >= self.1 && x < self.0 + self.2 && y < self.1 + self.3
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum TextAlign {
    Left,
    Center,
    Right,
}

#[cfg(not(target_os = "windows"))]
impl TextAlign {
    pub fn offset(self, width: f64) -> f64 {
        match self {
            Self::Left => 0.,
            Self::Center => width / 2.,
            Self::Right => width,
        }
    }
}

#[derive(PartialEq)]
pub(super) enum Paint {
    Fill(Rect, u32),
    Text(Rect, smol_str::SmolStr, i32, u32, TextAlign),
}

#[derive(Default)]
pub(super) struct Frame {
    pub paint: Vec<Paint>,
    pub hits: Vec<Target>,
    pub hover: Option<Command>,
    pub focus: Option<Command>,
    pub size: LogicalSize<u32>,
    pub scroll: Scroll,
    pub access: Option<Box<Semantics>>,
}

impl Frame {
    pub fn fill(&mut self, r: Rect, color: u32) {
        self.paint.push(Paint::Fill(r, color))
    }
    pub fn text(&mut self, r: Rect, s: &str, size: i32, color: u32) {
        self.paint
            .push(Paint::Text(r, s.into(), size, color, TextAlign::Center))
    }
    fn label(&mut self, r: Rect, s: &str, size: i32, color: u32) {
        self.paint
            .push(Paint::Text(r, s.into(), size, color, TextAlign::Left))
    }
    fn button(&mut self, p: &Palette, r: Rect, label: &str, cmd: Command, selected: bool) {
        self.hit(r, cmd);
        if let Some(access) = &mut self.access {
            access.button(r, label, cmd, true, |_| {});
        }
        self.paint_button(p, r, label, cmd, selected);
    }
    fn hit(&mut self, r: Rect, cmd: Command) {
        self.hits.push(Target {
            rect: Some(r),
            command: cmd,
            row: None,
        });
    }
    fn paint_button(&mut self, p: &Palette, r: Rect, label: &str, cmd: Command, selected: bool) {
        let hover = self.hover == Some(cmd);
        let r = if self.focus == Some(cmd) {
            self.fill(r, p.accent);
            r.inset(2)
        } else {
            r
        };
        self.fill(
            r,
            if hover {
                p.hover
            } else if selected {
                p.selection
            } else {
                p.control
            },
        );
        self.text(
            r.inset(2),
            label,
            13,
            if selected { p.accent } else { p.text },
        );
    }

    fn background(&mut self, p: &Palette, w: i32, h: i32) {
        self.fill(Rect(0, 0, w, h), p.border);
        self.fill(Rect(1, 1, w - 2, h - 2), p.background);
    }

    pub fn bars(&mut self, p: &Palette, Rect(x, y, w, h): Rect, lit: u8) {
        let step = if h >= 20 { 1 } else { 2 };
        for index in (1..=10).step_by(step) {
            let top = y + h * (11 - index as i32 - step as i32) / 10;
            let bottom = y + h * (11 - index as i32) / 10;
            self.fill(
                Rect(x, top, w, (bottom - top - 1).max(1)),
                p.segment(index, step as u8, lit),
            );
        }
    }

    pub fn confirm(&mut self, p: &Palette, labels: &Labels) {
        if let Some(access) = &mut self.access {
            access.root.set_label(labels.confirm_quit);
            access.root.set_description(labels.no_tray);
        }
        self.background(p, 300, 112);
        self.label(Rect(16, 8, 268, 28), labels.confirm_quit, 17, p.text);
        self.label(Rect(16, 36, 268, 20), labels.no_tray, 13, p.muted);
        self.button(
            p,
            Rect(110, 68, 80, 28),
            labels.cancel,
            Command::Back,
            false,
        );
        self.button(p, Rect(200, 68, 84, 28), labels.quit, Command::Quit, true);
    }
}
