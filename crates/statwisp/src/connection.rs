use statwisp_core::{Measurement, Unavailable};
use std::time::{Duration, Instant};

fn retry(reason: Unavailable) -> (Instant, Unavailable) {
    let delay = if reason == Unavailable::TemporarilyUnavailable {
        3
    } else {
        30
    };
    (Instant::now() + Duration::from_secs(delay), reason)
}

pub(super) struct Connection<T>(Option<Result<T, (Instant, Unavailable)>>);

impl<T> Default for Connection<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> Connection<T> {
    pub fn get(&mut self, open: impl FnOnce() -> Measurement<T>) -> Measurement<&mut T> {
        if matches!(self.0, Some(Err((at, _))) if Instant::now() >= at) {
            self.0 = None;
        }
        self.0
            .get_or_insert_with(|| open().map_err(retry))
            .as_mut()
            .map_err(|&mut (_, reason)| reason)
    }

    pub fn read<U>(
        &mut self,
        open: impl FnOnce() -> Measurement<T>,
        sample: impl FnOnce(&mut T) -> Measurement<U>,
    ) -> Measurement<U> {
        let result = sample(self.get(open)?);
        if let Err(reason) = result {
            self.0 = Some(Err(retry(reason)));
        }
        result
    }
}
