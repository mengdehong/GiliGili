#[cfg(any(test, not(target_arch = "wasm32")))]
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(not(target_arch = "wasm32"))]
pub use std::time::Instant;

pub fn now() -> Instant {
    Instant::now()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn system_now() -> SystemTime {
    SystemTime::now()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn unix_ms() -> f64 {
    epoch_ms(system_now())
}

#[cfg(any(test, not(target_arch = "wasm32")))]
fn epoch_ms(at: SystemTime) -> f64 {
    let to_ms = |d: Duration| (d.as_secs() as f64) * 1000.0 + f64::from(d.subsec_nanos()) / 1_000_000.0;
    match at.duration_since(UNIX_EPOCH) {
        Ok(since) => to_ms(since),
        Err(before) => -to_ms(before.duration()),
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::{
        ops::{Add, AddAssign, Sub, SubAssign},
        sync::{Mutex, PoisonError},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    fn zero_ms() -> f64 {
        0.0
    }

    static CLOCK: Mutex<(fn() -> f64, fn() -> f64)> = Mutex::new((zero_ms, zero_ms));

    pub fn set_clock(now_ms: fn() -> f64, unix_ms: fn() -> f64) {
        let mut guard = CLOCK.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = (now_ms, unix_ms);
    }

    fn read_now_ms() -> f64 {
        let now_ms = CLOCK.lock().unwrap_or_else(PoisonError::into_inner).0;
        now_ms()
    }

    pub fn unix_ms() -> f64 {
        let unix_fn = CLOCK.lock().unwrap_or_else(PoisonError::into_inner).1;
        let ms = unix_fn();
        if ms.is_finite() { ms } else { 0.0 }
    }

    pub fn system_now() -> SystemTime {
        let ms = unix_ms();
        if !ms.is_finite() || ms == 0.0 {
            return UNIX_EPOCH;
        }
        if ms > 0.0 {
            let delta = Duration::try_from_secs_f64(ms / 1000.0).unwrap_or(Duration::ZERO);
            UNIX_EPOCH.checked_add(delta).unwrap_or(UNIX_EPOCH)
        } else {
            let delta = Duration::try_from_secs_f64((-ms) / 1000.0).unwrap_or(Duration::ZERO);
            UNIX_EPOCH.checked_sub(delta).unwrap_or(UNIX_EPOCH)
        }
    }

    fn ms_to_duration(ms: f64) -> Duration {
        if !ms.is_finite() || ms <= 0.0 {
            return Duration::ZERO;
        }
        Duration::try_from_secs_f64(ms / 1000.0).unwrap_or(Duration::MAX)
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Instant(Duration);

    impl Instant {
        pub fn now() -> Self {
            Self(ms_to_duration(read_now_ms()))
        }

        pub fn duration_since(&self, earlier: Self) -> Duration {
            self.0.saturating_sub(earlier.0)
        }

        pub fn saturating_duration_since(&self, earlier: Self) -> Duration {
            self.0.saturating_sub(earlier.0)
        }

        pub fn checked_duration_since(&self, earlier: Self) -> Option<Duration> {
            self.0.checked_sub(earlier.0)
        }

        pub fn elapsed(&self) -> Duration {
            Self::now().duration_since(*self)
        }

        pub fn checked_add(&self, duration: Duration) -> Option<Self> {
            self.0.checked_add(duration).map(Self)
        }

        pub fn checked_sub(&self, duration: Duration) -> Option<Self> {
            self.0.checked_sub(duration).map(Self)
        }
    }

    impl Add<Duration> for Instant {
        type Output = Self;

        fn add(self, rhs: Duration) -> Self {
            Self(self.0.saturating_add(rhs))
        }
    }

    impl AddAssign<Duration> for Instant {
        fn add_assign(&mut self, rhs: Duration) {
            self.0 = self.0.saturating_add(rhs);
        }
    }

    impl Sub<Duration> for Instant {
        type Output = Self;

        fn sub(self, rhs: Duration) -> Self {
            Self(self.0.saturating_sub(rhs))
        }
    }

    impl SubAssign<Duration> for Instant {
        fn sub_assign(&mut self, rhs: Duration) {
            self.0 = self.0.saturating_sub(rhs);
        }
    }

    impl Sub<Instant> for Instant {
        type Output = Duration;

        fn sub(self, rhs: Instant) -> Duration {
            self.0.saturating_sub(rhs.0)
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use self::wasm::{Instant, set_clock, system_now, unix_ms};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monotonic_and_wall_clocks_preserve_ordering_and_arithmetic() {
        let start = now();
        let later = start + Duration::from_millis(250);
        assert!(later > start);
        assert_eq!(later.duration_since(start), Duration::from_millis(250));
        assert_eq!(later.saturating_duration_since(start), Duration::from_millis(250));
        assert_eq!(start.saturating_duration_since(later), Duration::ZERO);
        assert_eq!(later - start, Duration::from_millis(250));
        assert_eq!(later - Duration::from_millis(100), start + Duration::from_millis(150));
        assert_eq!(start.checked_add(Duration::from_millis(250)), Some(later));
        assert_eq!(later.checked_sub(Duration::from_millis(250)), Some(start));
        assert!(start.elapsed() < Duration::from_secs(5));

        let mut cursor = start;
        cursor += Duration::from_millis(40);
        cursor -= Duration::from_millis(15);
        assert_eq!(cursor - start, Duration::from_millis(25));

        assert_eq!(epoch_ms(UNIX_EPOCH), 0.0);
        assert_eq!(epoch_ms(UNIX_EPOCH + Duration::from_millis(1_500)), 1_500.0);
        assert_eq!(epoch_ms(UNIX_EPOCH - Duration::from_millis(1_500)), -1_500.0);

        #[cfg(not(target_arch = "wasm32"))]
        {
            assert!(unix_ms() > 1.0e12);
            assert!(system_now().duration_since(UNIX_EPOCH).is_ok());
        }
    }
}
