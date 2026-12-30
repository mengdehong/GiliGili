use std::{
    ffi::CString,
    ptr::{self, NonNull},
    sync::Arc,
};

use libmpv2::Mpv;
use libmpv2_sys as sys;

use super::{Wake, external_audio_selected};

const ATTACH_AUDIO: u64 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AttachState {
    Pending,
    Settling,
    Failed,
}

impl AttachState {
    fn on_command_reply(&mut self, error: i32) {
        *self = if error < 0 { Self::Failed } else { Self::Settling };
    }

    fn on_track_failure(&mut self) {
        *self = Self::Failed;
    }

    fn poll(
        self,
        external_selected: bool,
        input_rate: Option<i64>,
        output_rate: Option<i64>,
    ) -> Option<bool> {
        match self {
            Self::Pending => None,
            Self::Failed => Some(false),
            Self::Settling => (external_selected
                && input_rate.is_some_and(|rate| rate > 0)
                && output_rate.is_some_and(|rate| rate > 0))
            .then_some(true),
        }
    }
}

pub struct AudioAdd<'mpv> {
    client: NonNull<sys::mpv_handle>,
    state: AttachState,
    mpv: &'mpv Mpv,
    _wake: Arc<Wake>,
}

impl<'mpv> AudioAdd<'mpv> {
    pub fn start(mpv: &'mpv Mpv, wake: &Arc<Wake>, url: &str) -> Option<Self> {
        let url = CString::new(url).ok()?;
        let client = NonNull::new(unsafe { sys::mpv_create_client(mpv.ctx.as_ptr(), ptr::null()) })?;
        let mut command = Self {
            client,
            state: AttachState::Failed,
            mpv,
            _wake: wake.clone(),
        };
        unsafe {
            sys::mpv_set_wakeup_callback(client.as_ptr(), Some(Wake::on_events), wake.context());
        }
        let mut args = [c"audio-add".as_ptr(), url.as_ptr(), c"select".as_ptr(), ptr::null()];
        if unsafe { sys::mpv_command_async(client.as_ptr(), ATTACH_AUDIO, args.as_mut_ptr()) } >= 0 {
            command.state = AttachState::Pending;
            Some(command)
        } else {
            None
        }
    }

    pub fn poll(&mut self) -> Option<bool> {
        loop {
            let event = unsafe { *sys::mpv_wait_event(self.client.as_ptr(), 0.0) };
            match event.event_id {
                sys::mpv_event_id_MPV_EVENT_NONE => break,
                sys::mpv_event_id_MPV_EVENT_COMMAND_REPLY if event.reply_userdata == ATTACH_AUDIO => {
                    self.state.on_command_reply(event.error);
                }
                sys::mpv_event_id_MPV_EVENT_END_FILE | sys::mpv_event_id_MPV_EVENT_SHUTDOWN => {
                    self.state.on_track_failure();
                }
                _ => {}
            }
        }
        if !matches!(self.state, AttachState::Settling) {
            return self.state.poll(false, None, None);
        }
        self.state.poll(
            external_audio_selected(self.mpv),
            self.mpv.get_property::<i64>("audio-params/samplerate").ok(),
            self.mpv.get_property::<i64>("audio-out-params/samplerate").ok(),
        )
    }
}

impl Drop for AudioAdd<'_> {
    fn drop(&mut self) {
        unsafe {
            sys::mpv_set_wakeup_callback(self.client.as_ptr(), None, ptr::null_mut());
            if matches!(self.state, AttachState::Pending) {
                sys::mpv_abort_async_command(self.client.as_ptr(), ATTACH_AUDIO);
            }
            sys::mpv_destroy(self.client.as_ptr());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AttachState;

    #[test]
    fn delayed_track_selection_and_audio_output_settling_stay_pending_until_ready() {
        let mut state = AttachState::Pending;
        assert_eq!(state.poll(false, None, None), None);

        state.on_command_reply(0);
        assert_eq!(state.poll(false, None, None), None);
        assert_eq!(state.poll(true, Some(48_000), None), None);
        assert_eq!(state.poll(true, Some(48_000), Some(0)), None);
        assert_eq!(state.poll(true, Some(48_000), Some(48_000)), Some(true));
    }

    #[test]
    fn command_error_and_track_failure_report_failure_immediately() {
        let mut errored = AttachState::Pending;
        errored.on_command_reply(-1);
        assert_eq!(errored.poll(true, Some(48_000), Some(48_000)), Some(false));

        let mut ended = AttachState::Pending;
        ended.on_command_reply(0);
        assert_eq!(ended.poll(false, None, None), None);
        ended.on_track_failure();
        assert_eq!(ended.poll(true, Some(48_000), Some(48_000)), Some(false));
    }
}
