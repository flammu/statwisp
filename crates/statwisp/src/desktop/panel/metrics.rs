use super::{Command, Frame, Labels, Palette, Rect, layout};
use statwisp::{
    settings::{Draft, Metric},
    view::{Availability, View},
};
use winit::{dpi::LogicalSize, event_loop::ActiveEventLoop};

pub(in crate::desktop) fn metrics_size(el: &ActiveEventLoop) -> LogicalSize<u32> {
    layout::fit_display(layout::dialog_size(520, Metric::ALL.len()), el)
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::desktop) enum MetricEdit {
    Add(Metric),
    Remove(Metric),
    Move(Metric, isize),
    Reset,
}

impl MetricEdit {
    fn follow(
        self,
        mut rows: impl Iterator<Item = Metric>,
        active: usize,
    ) -> Option<(usize, Self)> {
        let metric = match self {
            Self::Add(metric) | Self::Remove(metric) | Self::Move(metric, _) => metric,
            Self::Reset => return None,
        };
        let index = rows.position(|m| m == metric)?;
        let next = if index >= active {
            Self::Add(metric)
        } else if active == 1 {
            return None;
        } else if let Self::Move(_, delta) = self {
            let direction = if index == 0 {
                1
            } else if index + 1 == active {
                -1
            } else {
                delta
            };
            Self::Move(metric, direction)
        } else {
            Self::Remove(metric)
        };
        Some((index, next))
    }

    pub(in crate::desktop) fn apply(self, metrics: &mut Vec<Metric>) {
        match self {
            Self::Add(metric) if !metrics.contains(&metric) => metrics.push(metric),
            Self::Remove(metric) if metrics.len() > 1 => metrics.retain(|m| *m != metric),
            Self::Move(metric, delta) => {
                if let Some(index) = metrics.iter().position(|m| *m == metric)
                    && let Some(to) = index.checked_add_signed(delta)
                    && to < metrics.len()
                {
                    metrics.swap(index, to);
                }
            }
            Self::Reset => *metrics = Metric::DEFAULTS.to_vec(),
            _ => {}
        }
    }
}

pub(super) fn name(metric: Metric) -> &'static str {
    match metric {
        Metric::Read => "Disk read",
        Metric::Write => "Disk write",
        Metric::DiskActivity => "Disk activity",
        Metric::CpuFreq => "CPU frequency",
        Metric::CpuPower => "CPU power",
        Metric::CpuTemp => "CPU temperature",
        Metric::GpuFreq => "GPU frequency",
        Metric::GpuPower => "GPU power",
        Metric::GpuTemp => "GPU temperature",
        Metric::Fan => "Fan speed",
        _ => metric.label(),
    }
}

pub(super) fn status(state: Availability, labels: &Labels) -> &'static str {
    match state {
        Availability::Available => labels.sensor_available,
        Availability::Disabled => labels.not_sampled,
        Availability::Initializing => labels.initializing,
        Availability::Unsupported => labels.unsupported,
        Availability::PermissionDenied => labels.permission_denied,
        Availability::DriverUnavailable => labels.driver_unavailable,
        Availability::TemporarilyUnavailable => labels.sensor_unavailable,
        Availability::Paused => labels.paused,
    }
}

impl Frame {
    pub fn metrics(&mut self, p: &Palette, draft: &Draft, error: Option<&str>, view: &View) {
        let labels = draft.language.labels();
        let metrics = &draft.metrics;
        let (body, mut footer) = self.dialog(
            p,
            labels.displayed_metrics,
            &format!("{} / {}", metrics.len(), Metric::ALL.len()),
            error.unwrap_or(labels.immediate),
            error.is_some(),
        );
        if let Some(access) = &mut self.access {
            access.root.set_language(draft.language.key());
        }
        let available = Metric::ALL.iter().filter(|m| !metrics.contains(m));
        let rows = metrics.iter().chain(available).copied();
        let reveal = if let Some(Command::Metric(edit)) = self.focus
            && edit != MetricEdit::Reset
        {
            let target = edit.follow(rows.clone(), metrics.len());
            self.focus = target.map(|(_, next)| Command::Metric(next));
            target.map(|(index, _)| index)
        } else {
            None
        };
        let mut list = self.list(p, body, Metric::ALL.len(), reveal);
        for (index, metric) in rows.enumerate() {
            let mut row = list.row(p, index);
            let mut area = row.bounds;
            let toggle = area.take_right(78);
            let [up, down] = area.take_right(68).columns();
            let rank = area.take_left(20);
            let active = index < metrics.len();
            let color = if active { p.text } else { p.muted };
            let availability = view.availability(metric);
            let message = status(availability, labels);
            let tint = match availability {
                Availability::Available => p.accent,
                Availability::PermissionDenied
                | Availability::DriverUnavailable
                | Availability::TemporarilyUnavailable => p.danger,
                _ => p.muted,
            };
            if area.2 >= 240 {
                let [title, detail] = area.columns();
                row.label(title, name(metric), color);
                row.detail(detail, message, tint);
            } else {
                let Rect(x, y, w, h) = area;
                row.label(Rect(x, y, w, h / 2), name(metric), color);
                row.detail(Rect(x, y + h / 2, w, h / 2), message, tint);
            }
            let rank_label = if active {
                (index + 1).to_string()
            } else {
                "–".into()
            };
            row.text(rank, &rank_label, p.muted);
            let mut action = |r, glyph, label, edit, enabled| {
                row.control(r, glyph, Command::Metric(edit), false, enabled, |node| {
                    node.set_label(format!("{label} {}", name(metric)));
                    node.set_description(if active {
                        format!("{} / {} · {message}", index + 1, metrics.len())
                    } else {
                        message.to_owned()
                    });
                });
            };
            if active {
                action(
                    up,
                    "↑",
                    labels.move_up,
                    MetricEdit::Move(metric, -1),
                    index > 0,
                );
                action(
                    down,
                    "↓",
                    labels.move_down,
                    MetricEdit::Move(metric, 1),
                    index + 1 < metrics.len(),
                );
                action(
                    toggle,
                    labels.remove,
                    labels.remove,
                    MetricEdit::Remove(metric),
                    metrics.len() > 1,
                );
            } else {
                action(
                    toggle,
                    labels.add,
                    labels.add.trim_start_matches("+ "),
                    MetricEdit::Add(metric),
                    true,
                );
            }
        }
        self.button(
            p,
            footer.take_left(138),
            labels.reset,
            Command::Metric(MetricEdit::Reset),
            false,
        );
        self.button(p, footer.take_right(98), labels.done, Command::Done, true);
    }
}
