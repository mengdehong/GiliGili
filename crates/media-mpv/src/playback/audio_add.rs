use std::{
    ffi::CString,
    marker::PhantomData,
    ptr::{self, NonNull},
};

use libmpv2::Mpv;
use libmpv2_sys as sys;

const ATTACH_AUDIO: u64 = 1;

pub(super) struct AudioAdd<'mpv> {
    client: NonNull<sys::mpv_handle>,
    pending: bool,
    mpv: PhantomData<&'mpv Mpv>,
}

impl<'mpv> AudioAdd<'mpv> {
    pub(super) fn start(mpv: &'mpv Mpv, url: &str) -> Option<Self> {
        let url = CString::new(url).ok()?;
        let client =
            NonNull::new(unsafe { sys::mpv_create_client(mpv.ctx.as_ptr(), ptr::null()) })?;
        let mut command = Self {
            client,
            pending: false,
            mpv: PhantomData,
        };
        let mut args = [
            c"audio-add".as_ptr(),
            url.as_ptr(),
            c"select".as_ptr(),
            ptr::null(),
        ];
        command.pending = unsafe {
            sys::mpv_command_async(client.as_ptr(), ATTACH_AUDIO, args.as_mut_ptr()) >= 0
        };
        command.pending.then_some(command)
    }

    pub(super) fn poll(&mut self) -> Option<bool> {
        loop {
            let event = unsafe { *sys::mpv_wait_event(self.client.as_ptr(), 0.0) };
            match event.event_id {
                sys::mpv_event_id_MPV_EVENT_NONE => return None,
                sys::mpv_event_id_MPV_EVENT_COMMAND_REPLY
                    if event.reply_userdata == ATTACH_AUDIO =>
                {
                    self.pending = false;
                    return Some(event.error >= 0);
                }
                _ => {}
            }
        }
    }
}

impl Drop for AudioAdd<'_> {
    fn drop(&mut self) {
        unsafe {
            if self.pending {
                sys::mpv_abort_async_command(self.client.as_ptr(), ATTACH_AUDIO);
            }
            sys::mpv_destroy(self.client.as_ptr());
        }
    }
}
