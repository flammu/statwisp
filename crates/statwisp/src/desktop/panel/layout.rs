use super::{Command, Frame, Paint, Palette, Rect, TextAlign};
use winit::{dpi::LogicalSize, event_loop::ActiveEventLoop};

const GUTTER: i32 = 18;
const GAP: i32 = 6;
const HEADER: i32 = 78;
const FOOTER: i32 = 64;
const ROW: i32 = 34;

pub(super) fn dialog_size(width: u32, rows: usize) -> LogicalSize<u32> {
    LogicalSize::new(width, (HEADER + FOOTER) as u32 + ROW as u32 * rows as u32)
}

pub(in crate::desktop) fn fit_display(
    size: LogicalSize<u32>,
    el: &ActiveEventLoop,
) -> LogicalSize<u32> {
    el.available_monitors().fold(size, |mut size, monitor| {
        let display = monitor.size().to_logical::<u32>(monitor.scale_factor());
        size.width = size.width.min(display.width.saturating_sub(32).max(320));
        size.height = size.height.min(display.height.saturating_sub(88).max(224));
        size
    })
}

impl Rect {
    pub(super) fn inset(self, n: i32) -> Self {
        let Self(x, y, w, h) = self;
        Self(x + n, y + n, (w - 2 * n).max(0), (h - 2 * n).max(0))
    }

    pub(super) fn take_right(&mut self, width: i32) -> Self {
        let width = width.min(self.2);
        let part = Self(self.0 + self.2 - width, self.1, width, self.3);
        self.2 = (self.2 - width - GAP).max(0);
        part
    }

    pub(super) fn take_left(&mut self, width: i32) -> Self {
        let width = width.min(self.2);
        let part = Self(self.0, self.1, width, self.3);
        self.0 += width + GAP;
        self.2 = (self.2 - width - GAP).max(0);
        part
    }

    pub(super) fn column(self, i: usize, count: usize) -> Self {
        let edge = |n: usize| (self.2 + GAP) * n as i32 / count as i32;
        Self(
            self.0 + edge(i),
            self.1,
            edge(i + 1) - edge(i) - GAP,
            self.3,
        )
    }

    pub(super) fn columns<const N: usize>(self) -> [Self; N] {
        std::array::from_fn(|i| self.column(i, N))
    }
}

#[derive(Clone, Copy)]
pub(in crate::desktop) struct Target {
    pub command: Command,
    pub row: Option<usize>,
    pub rect: Option<Rect>,
}

#[derive(Clone, Copy, Default)]
pub(in crate::desktop) struct Scroll {
    pub(super) first: usize,
    pub visible: usize,
    rows: usize,
    track: Rect,
}

impl Scroll {
    pub const ROW_HEIGHT: f64 = ROW as f64;

    pub(super) fn limit(self) -> usize {
        self.rows.saturating_sub(self.visible)
    }

    pub fn shift(&mut self, delta: isize) -> bool {
        let old = self.first;
        self.first = self.first.saturating_add_signed(delta).min(self.limit());
        self.first != old
    }

    pub fn reveal(&mut self, row: usize) {
        let min = (row + 1).saturating_sub(self.visible);
        self.first = self.first.clamp(min, row).min(self.limit());
    }

    fn thumb(self) -> Rect {
        let Rect(x, y, width, height) = self.track;
        let size = (height * self.visible as i32 / self.rows as i32).clamp(18, height);
        let top = y + ((height - size) as usize * self.first / self.limit()) as i32;
        Rect(x, top, width, size)
    }

    pub fn drag_anchor(self, point: (i32, i32)) -> Option<i32> {
        if self.limit() == 0 || !self.track.contains(point) {
            return None;
        }
        let thumb = self.thumb();
        Some(if thumb.contains(point) {
            point.1 - thumb.1
        } else {
            thumb.3 / 2
        })
    }

    pub fn drag_to(&mut self, y: i32, anchor: i32) -> bool {
        if self.limit() == 0 {
            return false;
        }
        let distance = (self.track.3 - self.thumb().3).max(1);
        let position = (y - anchor - self.track.1).clamp(0, distance);
        let first =
            (f64::from(position) * self.limit() as f64 / f64::from(distance)).round() as usize;
        self.shift(first as isize - self.first as isize)
    }
}

impl Frame {
    pub(super) fn dialog(
        &mut self,
        p: &Palette,
        title: &str,
        badge: &str,
        subtitle: &str,
        failure: bool,
    ) -> (Rect, Rect) {
        let (width, height) = (self.size.width as i32, self.size.height as i32);
        self.background(p, width, height);
        self.hit(Rect(0, 0, width, HEADER - 8), Command::Drag);
        let line = |y, h| Rect(GUTTER, y, width - GUTTER * 2, h);
        let mut heading = line(10, 29);
        let badge_area = heading.take_right((heading.2 / 2).min(170));
        if let Some(access) = &mut self.access {
            access.root.set_label(title);
            access.root.set_description(subtitle);
            access.notice(badge_area, badge);
        }
        self.label(heading, title, 19, p.text);
        self.paint.push(Paint::Text(
            badge_area,
            badge.into(),
            13,
            p.accent,
            TextAlign::Right,
        ));
        self.label(
            line(39, 22),
            subtitle,
            12,
            if failure { p.danger } else { p.muted },
        );
        self.fill(line(HEADER - 8, 1), p.border);
        self.fill(line(height - FOOTER, 1), p.border);
        (
            line(HEADER, height - HEADER - FOOTER),
            line(height - 47, 30),
        )
    }

    pub(super) fn list(
        &mut self,
        p: &Palette,
        area: Rect,
        rows: usize,
        reveal: Option<usize>,
    ) -> List<'_> {
        self.scroll.visible = (area.3 / ROW).max(1) as usize;
        self.scroll.rows = rows;
        self.scroll.shift(0);
        if let Some(row) = reveal {
            self.scroll.reveal(row);
        }
        if self.scroll.limit() > 0 {
            self.scroll.track = Rect(
                area.0 + area.2 + 2,
                area.1,
                GUTTER - 4,
                self.scroll.visible as i32 * ROW - GAP,
            );
            let strip = |Rect(x, y, _, h)| Rect(x + 5, y, 4, h);
            self.fill(strip(self.scroll.track), p.control);
            self.fill(strip(self.scroll.thumb()), p.muted);
        }
        List { frame: self, area }
    }
}

pub(super) struct List<'a> {
    frame: &'a mut Frame,
    area: Rect,
}

impl List<'_> {
    pub fn row<'a>(&'a mut self, p: &'a Palette, index: usize) -> Row<'a> {
        let scroll = self.frame.scroll;
        let offset = index.saturating_sub(scroll.first);
        let visible = index >= scroll.first && offset < scroll.visible;
        let Rect(x, y, w, _) = self.area;
        Row {
            frame: self.frame,
            p,
            bounds: Rect(x, y + ROW * offset.min(scroll.visible) as i32, w, ROW - GAP),
            visible,
            index,
        }
    }
}

pub(super) struct Row<'a> {
    frame: &'a mut Frame,
    p: &'a Palette,
    pub bounds: Rect,
    visible: bool,
    index: usize,
}

impl Row<'_> {
    pub fn label(&mut self, r: Rect, text: &str, color: u32) {
        if self.visible {
            self.frame.label(r, text, 13, color);
        }
    }

    pub fn text(&mut self, r: Rect, text: &str, color: u32) {
        if self.visible {
            self.frame.text(r, text, 13, color);
        }
    }

    pub fn detail(&mut self, r: Rect, text: &str, color: u32) {
        if self.visible {
            self.frame.label(r, text, 12, color);
        }
    }

    pub fn reason(&mut self, r: Rect, text: &str) {
        if self.visible {
            self.frame.paint.push(Paint::Text(
                r,
                text.into(),
                12,
                self.p.muted,
                TextAlign::Right,
            ));
        }
    }

    pub fn report(&mut self, value: impl FnOnce() -> String) {
        if self.visible
            && let Some(access) = &mut self.frame.access
        {
            access.line(self.index, self.bounds, value());
        }
    }

    pub fn control(
        &mut self,
        r: Rect,
        label: &str,
        command: Command,
        selected: bool,
        enabled: bool,
        describe: impl FnOnce(&mut accesskit::Node),
    ) {
        if self.visible
            && let Some(access) = &mut self.frame.access
        {
            access.button(r, label, command, enabled, describe);
        }
        if enabled {
            // Offscreen controls stay in tab order but are never pointer targets.
            self.frame.hits.push(Target {
                rect: self.visible.then_some(r),
                command,
                row: Some(self.index),
            });
            if self.visible {
                self.frame.paint_button(self.p, r, label, command, selected);
            }
        } else if self.visible {
            self.frame.fill(r, self.p.disabled_background());
            self.frame.text(r, label, 13, self.p.disabled_text());
        }
    }
}
