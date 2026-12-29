mod shell;
use super::{
    Event, Native, Options, Proxy, gdi,
    panel::{Frame, Palette, Rect},
    strip::{Layout, Surface},
};
pub(super) use shell::Space;
use statwisp::{
    runtime::Runtime,
    settings::Metric,
    view::{Meter, View},
};
use std::sync::mpsc;
use winit::{dpi::LogicalSize, event_loop::ActiveEventLoop};

#[derive(Default)]
pub(super) struct Taskbar {
    observer: Option<mpsc::Sender<bool>>,
    paused: bool,
    pub window: Option<Strip>,
    pub space: Option<Space>,
}

pub(super) struct Strip {
    pub native: Native,
    pub input: Native,
    slot: shell::Slot,
    view: View,
    metrics: Vec<Metric>,
    paired: bool,
}

impl Taskbar {
    pub fn sync(&mut self, el: &ActiveEventLoop, proxy: &Proxy, runtime: &Runtime) {
        let settings = runtime.settings();
        if !settings.draft().taskbar.visible {
            *self = Self::default();
            return;
        }
        if self.paused != runtime.paused() {
            self.paused = runtime.paused();
            if let Some(observer) = &self.observer
                && observer.send(self.paused).is_err()
            {
                self.observer = None;
            }
        }
        if self.observer.is_none() {
            self.space = None;
            match shell::watch(proxy.clone(), self.paused) {
                Ok(observer) => self.observer = Some(observer),
                Err(e) => eprintln!("Cannot monitor taskbar: {e}"),
            }
            return;
        }
        let metrics = &settings.draft().metrics;
        let Some((space, slot, layout)) = self.space.as_ref().and_then(|space| {
            [false, true].into_iter().find_map(|paired| {
                let layout = Layout { metrics, paired };
                space.fit(layout.width()).map(|slot| (space, slot, layout))
            })
        }) else {
            self.window = None;
            return;
        };
        let width = layout.width();
        let view = View::for_taskbar(runtime.reading());
        if let Some(strip) = &mut self.window {
            if strip.slot != slot
                && let Err(e) = space.position(
                    &slot,
                    &strip.native.renderer.hwnd,
                    &strip.input.renderer.hwnd,
                )
            {
                eprintln!("Cannot position taskbar: {e}");
                self.window = None;
                return;
            }
            if strip.slot != slot
                || strip.paired != layout.paired
                || *metrics != strip.metrics
                || !view.matches_metrics(&strip.view, metrics)
            {
                strip.slot = slot;
                strip.view = view;
                strip.paired = layout.paired;
                strip.metrics.clone_from(metrics);
                strip.native.window.request_redraw();
            }
            return;
        }
        let options = Options {
            strip: true,
            ..Default::default()
        };
        let open = |title| {
            Native::open(
                el,
                title,
                LogicalSize::new(width as u32, 40),
                None,
                options,
                proxy,
            )
        };
        match open("StatWisp Taskbar")
            .and_then(|native| open("StatWisp Taskbar Input").map(|input| (native, input)))
        {
            Ok((native, input)) => {
                if let Err(e) = space.position(&slot, &native.renderer.hwnd, &input.renderer.hwnd) {
                    eprintln!("Cannot attach taskbar: {e}");
                    return;
                }
                native.window.request_redraw();
                self.window = Some(Strip {
                    native,
                    input,
                    slot,
                    view,
                    metrics: metrics.clone(),
                    paired: layout.paired,
                });
            }
            Err(e) => eprintln!("Taskbar unavailable: {e}"),
        }
    }
}

impl Strip {
    pub fn draw(&mut self) {
        let palette = Palette::for_taskbar(self.slot.light);
        let logical = |v: i32| (v as f64 * 96. / f64::from(self.slot.dpi)).round() as i32;
        let w = logical(self.slot.width);
        let h = logical(self.slot.height);
        self.native.draw(|f| {
            f.fill(Rect(0, 0, w + 1, h + 1), gdi::KEY);
            Layout {
                metrics: &self.metrics,
                paired: self.paired,
            }
            .draw(f, h, &self.view, &palette);
        });
    }
}

impl Surface for Frame {
    fn fill(&mut self, rect: Rect, color: u32) {
        self.fill(rect, color);
    }

    fn text(&mut self, rect: Rect, text: &str, size: f64, color: u32) {
        self.text(rect, text, size.round() as i32, color);
    }

    fn meter(
        &mut self,
        Rect(x, _, w, h): Rect,
        metric: Metric,
        reading: &Meter,
        palette: &Palette,
    ) {
        let label = h / 4;
        self.text(Rect(x, 0, w, label), metric.label(), 9, palette.muted);
        self.bars(
            palette,
            Rect(x + 2, label, w - 4, h - 2 * label),
            reading.lit,
        );
        self.text(
            Rect(x, h - label, w, label),
            &smol_str::format_smolstr!("{reading}"),
            9,
            palette.text,
        );
    }
}
