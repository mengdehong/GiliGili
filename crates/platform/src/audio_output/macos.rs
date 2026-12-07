use std::{ptr::NonNull, time::Duration};

use async_channel::Sender;
use block2::RcBlock;
use dispatch2::DispatchQueue;
use gpui_kit::{App, Task};
use objc2_core_audio::*;

const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;
const HEADPHONES_DATA_SOURCE: u32 = u32::from_be_bytes(*b"hdpn");

fn address(
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    }
}

fn value(
    id: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Option<u32> {
    let mut size = size_of::<u32>() as u32;
    let mut value = 0u32;
    let mut address = address(selector, scope);
    let status = unsafe {
        AudioObjectGetPropertyData(
            id,
            NonNull::from(&mut address),
            0,
            std::ptr::null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    (status == 0 && size == size_of::<u32>() as u32).then_some(value)
}

struct Listener {
    id: AudioObjectID,
    address: AudioObjectPropertyAddress,
    block: RcBlock<dyn Fn(u32, NonNull<AudioObjectPropertyAddress>)>,
}

impl Listener {
    fn new(
        id: AudioObjectID,
        selector: AudioObjectPropertySelector,
        scope: AudioObjectPropertyScope,
        changed: &Sender<()>,
    ) -> Option<Self> {
        let mut address = address(selector, scope);
        let changed = changed.clone();
        let block: RcBlock<dyn Fn(u32, NonNull<AudioObjectPropertyAddress>)> =
            RcBlock::new(move |_, _| {
                let _ = changed.try_send(());
            });
        let status = unsafe {
            AudioObjectAddPropertyListenerBlock(
                id,
                NonNull::from(&mut address),
                Some(DispatchQueue::main()),
                RcBlock::as_ptr(&block),
            )
        };
        (status == 0).then(|| Self { id, address, block })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe {
            AudioObjectRemovePropertyListenerBlock(
                self.id,
                NonNull::from(&mut self.address),
                Some(DispatchQueue::main()),
                RcBlock::as_ptr(&self.block),
            );
        }
    }
}

#[derive(Clone, Copy)]
struct Output {
    id: AudioObjectID,
    jack_connected: bool,
    headphones_selected: bool,
}

impl Output {
    fn current() -> Option<Self> {
        let id = value(
            SYSTEM,
            kAudioHardwarePropertyDefaultOutputDevice,
            kAudioObjectPropertyScopeGlobal,
        )
        .filter(|&id| id != kAudioObjectUnknown as AudioObjectID)?;
        if value(
            id,
            kAudioDevicePropertyDeviceIsAlive,
            kAudioObjectPropertyScopeGlobal,
        ) == Some(0)
        {
            return None;
        }
        Some(Self {
            id,
            jack_connected: value(
                id,
                kAudioDevicePropertyJackIsConnected,
                kAudioObjectPropertyScopeOutput,
            ) == Some(1),
            headphones_selected: value(
                id,
                kAudioDevicePropertyDataSource,
                kAudioObjectPropertyScopeOutput,
            ) == Some(HEADPHONES_DATA_SOURCE),
        })
    }

    fn disconnected(self, next: Option<Self>) -> bool {
        if let Some(next) = next
            && next.id == self.id
        {
            return self.jack_connected && !next.jack_connected
                || self.headphones_selected && !next.headphones_selected;
        }
        value(
            self.id,
            kAudioDevicePropertyDeviceIsAlive,
            kAudioObjectPropertyScopeGlobal,
        ) != Some(1)
            || self.jack_connected
                && value(
                    self.id,
                    kAudioDevicePropertyJackIsConnected,
                    kAudioObjectPropertyScopeOutput,
                ) == Some(0)
            || self.headphones_selected
                && value(
                    self.id,
                    kAudioDevicePropertyDataSource,
                    kAudioObjectPropertyScopeOutput,
                )
                .is_some_and(|source| source != HEADPHONES_DATA_SOURCE)
    }

    fn listeners(self, changed: &Sender<()>) -> impl Iterator<Item = Listener> {
        [
            (
                kAudioDevicePropertyDeviceIsAlive,
                kAudioObjectPropertyScopeGlobal,
            ),
            (
                kAudioDevicePropertyDataSource,
                kAudioObjectPropertyScopeOutput,
            ),
            (
                kAudioDevicePropertyJackIsConnected,
                kAudioObjectPropertyScopeOutput,
            ),
        ]
        .into_iter()
        .filter_map(move |(selector, scope)| Listener::new(self.id, selector, scope, changed))
    }
}

pub(super) fn watch(cx: &App, disconnected: impl Fn() + 'static) -> Task<()> {
    cx.spawn(async move |cx| {
        let (send, changed) = async_channel::bounded(1);
        let system = [
            kAudioHardwarePropertyDefaultOutputDevice,
            kAudioHardwarePropertyDevices,
        ]
        .into_iter()
        .filter_map(|selector| {
            Listener::new(SYSTEM, selector, kAudioObjectPropertyScopeGlobal, &send)
        })
        .collect::<Vec<_>>();
        if system.is_empty() {
            eprintln!("无法监听系统音频输出设备变更。");
            return;
        }
        let mut output = Output::current();
        let mut listeners = output
            .into_iter()
            .flat_map(|output| output.listeners(&send))
            .collect::<Vec<_>>();
        while changed.recv().await.is_ok() {
            let mut next = Output::current();
            if next.is_none() && output.is_some_and(|old| !old.disconnected(None)) {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                next = Output::current();
                if next.is_none() && output.is_some_and(|old| !old.disconnected(None)) {
                    continue;
                }
            }
            if output.is_some_and(|old| old.disconnected(next)) {
                disconnected();
            }
            if output.map(|old| old.id) != next.map(|new| new.id) {
                listeners.clear();
                listeners.extend(next.into_iter().flat_map(|output| output.listeners(&send)));
            }
            output = next;
        }
    })
}
