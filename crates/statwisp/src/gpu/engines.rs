use statwisp_core::{Measurement, Unavailable};
use std::collections::HashMap;

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct Engine {
    name: String,
    running_time: u64,
    #[serde(rename = "Timestamp_Sys100NS")]
    timestamp: u64,
}

impl Engine {
    fn process_and_engine(&self, adapter: &str) -> Option<(u32, u32)> {
        let (pid, tail) = self.name.strip_prefix("pid_")?.split_once('_')?;
        let (instance, engine) = tail.split_once("_eng_")?;
        if !instance.eq_ignore_ascii_case(adapter) {
            return None;
        }
        Some((pid.parse().ok()?, engine.split('_').next()?.parse().ok()?))
    }
}

#[derive(Default)]
pub(crate) struct Engines {
    previous: HashMap<(u32, u32), (u64, u64)>,
    current: HashMap<(u32, u32), (u64, u64)>,
    busy: HashMap<u32, f64>,
}

impl Engines {
    pub fn sample(
        &mut self,
        rows: Vec<Engine>,
        adapter: &str,
        interval_ms: u64,
    ) -> Measurement<f32> {
        self.current.clear();
        self.busy.clear();
        let mut expired = false;
        for row in rows {
            let Some(key) = row.process_and_engine(adapter) else {
                continue;
            };
            self.current.insert(key, (row.timestamp, row.running_time));
            let Some(&(timestamp, counter)) = self.previous.get(&key) else {
                continue;
            };
            let elapsed = row.timestamp.saturating_sub(timestamp);
            if elapsed > 30_000 * interval_ms {
                expired = true;
                continue;
            }
            if elapsed == 0 {
                continue;
            }
            if let Some(delta) = row.running_time.checked_sub(counter) {
                *self.busy.entry(key.1).or_default() += delta as f64 / elapsed as f64;
            }
        }
        let first = self.previous.is_empty() && !self.current.is_empty();
        std::mem::swap(&mut self.previous, &mut self.current);
        // Processes share an engine, while different engines can run concurrently.
        self.busy
            .values()
            .copied()
            .reduce(f64::max)
            .map(|n| (n * 100.).min(100.) as f32)
            .ok_or(if first {
                Unavailable::Initializing
            } else if expired {
                Unavailable::BaselineExpired
            } else {
                Unavailable::TemporarilyUnavailable
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busiest_engine_combines_only_matching_process_deltas() {
        let mut engines = Engines::default();
        let adapter = "luid_0x00000000_0x00001234_phys_0";
        let row = |pid, engine, timestamp, running_time| Engine {
            name: format!("pid_{pid}_{adapter}_eng_{engine}_engtype_3D"),
            running_time,
            timestamp,
        };
        let baseline = vec![row(7, 0, 10, 1), row(8, 0, 10, 3), row(7, 1, 10, 4)];
        assert_eq!(
            engines.sample(baseline, adapter, 1000),
            Err(Unavailable::Initializing)
        );
        let current = vec![
            row(7, 0, 110, 21),
            row(8, 0, 110, 43),
            row(7, 1, 110, 54),
            row(9, 2, 110, 90),
        ];
        assert_eq!(engines.sample(current, adapter, 1000), Ok(60.));
        let reset = vec![row(7, 0, 210, 1)];
        assert_eq!(
            engines.sample(reset, adapter, 1000),
            Err(Unavailable::TemporarilyUnavailable)
        );
        assert_eq!(
            engines.sample(vec![row(7, 0, 31_000_000, 30)], adapter, 1000),
            Err(Unavailable::BaselineExpired)
        );
    }
}
