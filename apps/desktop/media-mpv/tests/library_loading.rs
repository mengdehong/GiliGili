use std::{io, thread};

use media_core::playback::Backend;
use media_mpv::MpvBackend;

#[test]
fn backend_defers_loading_and_concurrent_warmups_retry_after_failure() -> io::Result<()> {
    let backend = MpvBackend::default();
    assert!(libmpv2_sys::library().is_none());

    let empty = tempfile::tempdir()?;
    let missing = empty.path().join("missing-libmpv");
    assert!(unsafe { libmpv2_sys::load(&missing) }.is_err());
    assert!(libmpv2_sys::library().is_none());

    thread::scope(|scope| {
        let other = scope.spawn(|| backend.warm_up());
        backend.warm_up()?;
        other.join().unwrap()
    })?;
    assert!(libmpv2_sys::library().is_some());
    assert_eq!(
        unsafe { libmpv2_sys::mpv_client_api_version() } >> 16,
        libmpv2::MPV_CLIENT_API_MAJOR
    );
    Ok(())
}
