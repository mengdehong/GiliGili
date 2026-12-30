#[cfg(target_arch = "wasm32")]
pub use media_core::time::set_clock;
pub use media_core::time::{Instant, now, system_now, unix_ms};
pub use web_time::{Instant as FrameInstant, SystemTime};
