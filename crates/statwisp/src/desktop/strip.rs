use super::panel::{Palette, Rect};
use statwisp::{
    settings::Metric,
    view::{Meter, SEGMENTS, View},
};

pub(super) trait Surface {
    fn fill(&mut self, rect: Rect, color: u32);
    fn text(&mut self, rect: Rect, text: &str, size: f64, color: u32);
    fn meter(&mut self, rect: Rect, metric: Metric, reading: &Meter, palette: &Palette);
}

#[derive(Clone, Copy)]
pub(super) struct Layout<'a> {
    pub metrics: &'a [Metric],
    pub paired: bool,
}

impl Layout<'_> {
    fn columns(&self) -> impl Iterator<Item = (&[Metric], i32)> {
        let mut remaining = self.metrics;
        std::iter::from_fn(move || {
            let first = *remaining.first()?;
            let pair = remaining.len() > 1
                && (self.paired || (first.is_network() && remaining[1].is_network()));
            let (column, tail) = remaining.split_at(if pair { 2 } else { 1 });
            remaining = tail;
            let width = if self.paired {
                if column.contains(&Metric::Vram) {
                    43
                } else if column.iter().any(|m| m.is_sensor()) {
                    42
                } else if column.iter().any(|m| m.is_network()) {
                    38
                } else {
                    31
                }
            } else if first.is_network() {
                46
            } else {
                let gap = if cfg!(target_os = "macos") { 2 } else { 0 };
                gap + match first {
                    Metric::Cpu | Metric::Ram | Metric::Gpu => 25,
                    Metric::Vram => 33,
                    Metric::Read | Metric::Write | Metric::DiskActivity => 29,
                    Metric::CpuFreq
                    | Metric::CpuPower
                    | Metric::CpuTemp
                    | Metric::GpuFreq
                    | Metric::GpuPower
                    | Metric::GpuTemp
                    | Metric::Fan => 34,
                    Metric::Download | Metric::Upload => unreachable!(),
                }
            };
            Some((column, width))
        })
    }

    pub fn width(&self) -> i32 {
        self.columns().map(|(_, width)| width).sum()
    }

    pub fn draw(&self, surface: &mut impl Surface, height: i32, view: &View, palette: &Palette) {
        if view.status.is_some() {
            let width = self.width();
            if let Some(label) = view.taskbar_status(width as f32) {
                surface.text(Rect(0, 0, width, height), &label, 11., palette.text);
            }
            return;
        }
        let mut x = 0;
        for (column, width) in self.columns() {
            if self.paired || column[0].is_network() {
                for (i, &metric) in column.iter().enumerate() {
                    let row = height / column.len() as i32;
                    let y = i as i32 * (height - row);
                    let center = y + row / 2;
                    let reading = view.meter(metric);
                    let size = if self.paired && height < 24 { 8.5 } else { 10. };
                    let prefix = if metric.is_network() {
                        let color = if metric == Metric::Download {
                            palette.accent
                        } else {
                            palette.upload
                        };
                        let (radius, stem) = if row < 14 { (4, 4) } else { (5, 7) };
                        let top = center - (stem + radius + 1) / 2;
                        for Rect(dx, dy, w, h) in arrow(metric, radius, stem) {
                            surface.fill(Rect(x + radius + 1 + dx, top + dy, w, h), color);
                        }
                        2 * radius + 3
                    } else {
                        for step in (1..=SEGMENTS).step_by(2) {
                            surface.fill(
                                Rect(x, center + 4 - i32::from(step), 2, 1),
                                palette.segment(step, 2, reading.lit),
                            );
                        }
                        let label = abbreviation(metric);
                        let w = if label.len() == 2 { 13 } else { 8 };
                        surface.text(Rect(x + 2, y, w, row), label, size, palette.muted);
                        w + 2
                    };
                    surface.text(
                        Rect(x + prefix, y, width - prefix, row),
                        &smol_str::format_smolstr!("{reading}"),
                        size,
                        palette.text,
                    );
                }
            } else {
                surface.meter(
                    Rect(x, 0, width, height),
                    column[0],
                    view.meter(column[0]),
                    palette,
                );
            }
            x += width;
        }
    }
}

fn arrow(metric: Metric, radius: i32, stem: i32) -> impl Iterator<Item = Rect> {
    let down = metric == Metric::Download;
    let shaft = Rect(-1, if down { 0 } else { radius + 1 }, 3, stem);
    std::iter::once(shaft).chain((0..=radius).map(move |i| {
        let y = if down { stem + radius - i } else { i };
        Rect(-i, y, 2 * i + 1, 1)
    }))
}

fn abbreviation(metric: Metric) -> &'static str {
    match metric {
        Metric::Download | Metric::Upload => unreachable!(),
        Metric::Cpu => "C",
        Metric::Ram => "M",
        Metric::Gpu => "G",
        Metric::Vram if cfg!(target_os = "macos") => "S",
        Metric::Vram => "V",
        Metric::Read => "R",
        Metric::Write => "W",
        Metric::DiskActivity => "D",
        Metric::CpuFreq => "CF",
        Metric::CpuPower => "CP",
        Metric::CpuTemp => "CT",
        Metric::GpuFreq => "GF",
        Metric::GpuPower => "GP",
        Metric::GpuTemp => "GT",
        Metric::Fan => "F",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use statwisp::runtime::Reading;

    struct Bounds(i32, i32);

    impl Surface for Bounds {
        fn fill(&mut self, Rect(x, y, w, h): Rect, _: u32) {
            assert!(x >= 0 && y >= 0 && w > 0 && h > 0);
            assert!(x + w <= self.0 && y + h <= self.1);
        }

        fn text(&mut self, rect: Rect, _: &str, _: f64, color: u32) {
            self.fill(rect, color);
        }

        fn meter(&mut self, rect: Rect, _: Metric, _: &Meter, palette: &Palette) {
            self.fill(rect, palette.text);
        }
    }

    #[test]
    fn shared_layout_stays_inside_the_native_strip() {
        let palette = &Palette::CLASSIC;
        let mut view = View::for_taskbar(&Reading::Waiting);
        for metrics in Metric::ALL
            .windows(2)
            .chain([Metric::ALL.as_slice(), &[Metric::Download]])
        {
            for paired in [false, true] {
                let layout = Layout { metrics, paired };
                for height in [21, 36, 40] {
                    let mut bounds = Bounds(layout.width(), height);
                    for status in [None, Some("Unavailable")] {
                        view.status = status;
                        layout.draw(&mut bounds, height, &view, palette);
                    }
                }
            }
        }
    }
}
