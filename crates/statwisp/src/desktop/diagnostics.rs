use serde_json::json;
use statwisp::runtime::{Reading, Runtime};
use std::{env, time::Instant};

pub(super) struct Diagnostics {
    delays: [u64; 1001],
    last: Option<Instant>,
    max_ms: u128,
    redraws: u64,
}

impl Diagnostics {
    pub fn from_env() -> Option<Box<Self>> {
        (env::var_os("STATWISP_DIAGNOSTICS").as_deref() == Some("1".as_ref())).then(|| {
            Box::new(Self {
                delays: [0; 1001],
                last: None,
                max_ms: 0,
                redraws: 0,
            })
        })
    }

    pub fn sample(&mut self, reading: &Reading, now: Instant) {
        if let Reading::Live(snapshot) = reading
            && self.last != Some(snapshot.at)
        {
            self.last = Some(snapshot.at);
            let delay = now
                .saturating_duration_since(snapshot.at)
                .as_nanos()
                .div_ceil(1_000_000);
            self.max_ms = self.max_ms.max(delay);
            self.delays[delay.min(1000) as usize] += 1;
        }
    }

    pub fn redraw(&mut self) {
        self.redraws += 1;
    }

    pub fn report(&self, runtime: &Runtime) {
        let count: u64 = self.delays.iter().sum();
        let mut cumulative = 0;
        let p95 = self.delays.iter().position(|n| {
            cumulative += n;
            cumulative > 0 && cumulative >= (count * 95).div_ceil(100)
        });
        let report = json!({
            "worker_samples": runtime.published_count(),
            "live_samples": count,
            "overlay_redraws": self.redraws,
            "delivery_p95_ms_upper_bound": p95.map(|n| if n == 1000 { self.max_ms } else { n as u128 }),
            "delivery_max_ms": self.max_ms,
        });
        eprintln!("StatWisp diagnostics {report}");
    }
}
