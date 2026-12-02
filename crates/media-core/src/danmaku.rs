use std::time::Instant;

const MAX_EXTRAPOLATION: f64 = 0.15;

#[derive(Default)]
pub struct Clock {
    sample: Option<Sample>,
}

struct Sample {
    position: f64,
    observed: Instant,
    playing: bool,
    rate: f64,
}

impl Clock {
    pub fn reset(&mut self) {
        self.sample = None;
    }

    pub fn position(
        &mut self,
        position: f64,
        playing: bool,
        rate: f64,
        now: Instant,
    ) -> (f64, bool) {
        let observed = match &self.sample {
            Some(sample)
                if (sample.position, sample.playing, sample.rate) == (position, playing, rate) =>
            {
                sample.observed
            }
            _ => {
                self.sample = Some(Sample {
                    position,
                    observed: now,
                    playing,
                    rate,
                });
                now
            }
        };
        let elapsed = now.duration_since(observed).as_secs_f64();
        let moving = playing && elapsed < MAX_EXTRAPOLATION;
        let position = if playing {
            position + elapsed.min(MAX_EXTRAPOLATION) * rate
        } else {
            position
        };
        (position, moving)
    }
}
