use super::{Command, Frame, Paint, Palette, Rect, Settings, TextAlign, View, layout};
use statwisp::settings::Metric;
use winit::{dpi::LogicalSize, event_loop::ActiveEventLoop};

struct Grid<'a> {
    header: &'a [Metric],
    meters: &'a [Metric],
    width: u32,
    height: u32,
}

impl<'a> Grid<'a> {
    fn new(settings: &'a Settings) -> Self {
        let selection = &settings.draft().metrics;
        let (header, meters) = Metric::split_header(selection);
        let (width, height) = settings.overlay().size.dimensions_for(selection);
        Self {
            header,
            meters,
            width: width.into(),
            height: height.into(),
        }
    }

    fn rows(&self, width: u32) -> u32 {
        let count = self.meters.len() as u32;
        // Converting a fractional physical size back to logical units can lose one pixel.
        let available = (width.min(self.width) + 1).saturating_sub(16);
        let columns = available * count / (self.width - 16);
        count.div_ceil(columns.max(1))
    }

    fn title(&self) -> u32 {
        self.height * 22 / 100
    }

    fn fit(&self, limit: LogicalSize<u32>) -> LogicalSize<u32> {
        let width = self.width.min(limit.width);
        let height = self.title() + self.rows(width) * (self.height - self.title());
        LogicalSize::new(width, height.min(limit.height))
    }
}

pub(super) fn window_size(settings: &Settings, el: &ActiveEventLoop) -> LogicalSize<u32> {
    let grid = Grid::new(settings);
    let limit = layout::fit_display(LogicalSize::new(grid.width, u32::MAX), el);
    grid.fit(limit)
}

impl Frame {
    pub fn monitor(&mut self, p: &Palette, settings: &Settings, view: &View) {
        let grid = Grid::new(settings);
        let (w, h) = (self.size.width as i32, self.size.height as i32);
        let title = grid.title() as i32;
        let font = grid.height as i32 / 10 + 1;
        if let Some(access) = &mut self.access {
            access.root.set_label("StatWisp");
            access.root.set_description(view.state());
            access.context_menu = true;
        }
        self.background(p, w, h);
        self.hit(Rect(0, 0, w, title), Command::Drag);
        if let Some(status) = view.status {
            self.text(Rect(4, 0, w - 8, title), status, font, p.accent);
        } else {
            let name = (font * 6).min(w - 8);
            self.text(Rect(4, 0, name, title), "StatWisp", font + 1, p.text);
            let count = grid.header.len() as i32;
            for (i, &metric) in grid.header.iter().enumerate() {
                let width = ((w - name - 13) / count).min(font * 8);
                let left = w - 9 - (count - i as i32) * width;
                let rect = Rect(left + 4, 0, width - 4, title);
                if let Some(access) = &mut self.access {
                    access.reading(rect, metric, view, settings);
                }
                let (arrow, color) = if metric == Metric::Download {
                    ("↓", p.accent)
                } else {
                    ("↑", p.upload)
                };
                self.paint.push(Paint::Text(
                    rect,
                    smol_str::format_smolstr!("{arrow} {}", view.meter(metric)),
                    font,
                    color,
                    TextAlign::Right,
                ));
            }
        }
        let rows = grid.rows(self.size.width) as usize;
        let boundary = |row: usize| title + (h - title) * row as i32 / rows as i32;
        let index = |row: usize| (grid.meters.len() * row).div_ceil(rows);
        for row in 0..rows {
            let top = boundary(row);
            self.fill(Rect(9, top, w - 18, 1), p.border);
            let meters = &grid.meters[index(row)..index(row + 1)];
            let edge = |i: usize| 8 + (w - 16) * i as i32 / meters.len() as i32;
            for (i, &metric) in meters.iter().enumerate() {
                let rect = Rect(edge(i), top, edge(i + 1) - edge(i), boundary(row + 1) - top);
                if let Some(access) = &mut self.access {
                    access.reading(rect, metric, view, settings);
                }
                self.meter(p, rect, font, metric, view);
            }
        }
    }

    fn meter(&mut self, p: &Palette, r: Rect, font: i32, metric: Metric, view: &View) {
        let Rect(x, y, w, h) = r;
        let meter = view.meter(metric);
        let font = font.min((h / 6).max(9));
        let label = (h * 19 / 100).max(font + 2);
        let line = (h * 18 / 100).max(font + 2);
        self.text(Rect(x, y, w, label), metric.label(), font - 1, p.muted);
        let width = (w * 7 / 10).min(52);
        let end = y + h - 2 * line;
        self.bars(
            p,
            Rect(x + (w - width) / 2, y + label, width, end - y - label),
            meter.lit,
        );
        self.text(Rect(x, end, w, line), &meter.value, font + 1, p.text);
        self.text(
            Rect(x, end + line - 1, w, line - 1),
            &meter.unit,
            font - 1,
            p.muted,
        );
    }
}
