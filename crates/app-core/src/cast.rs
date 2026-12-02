use std::{
    net::{IpAddr, SocketAddr},
    num::NonZeroU64,
    sync::Arc,
};

use crate::{RequestError, links::Bvid, pgc::PlaybackEpisode};
use http::HeaderValue;
use media_core::source::Media;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Dlna,
    Chromecast,
}

#[derive(Clone, PartialEq, Eq)]
pub enum DeviceId {
    Dlna(String),
    Chromecast(SocketAddr),
}

#[derive(Clone)]
pub struct Device {
    id: DeviceId,
    pub name: String,
    pub address: IpAddr,
    receiver: Arc<dyn Receiver>,
}

impl Device {
    pub fn new(
        id: DeviceId,
        name: String,
        address: IpAddr,
        receiver: impl Receiver + 'static,
    ) -> Self {
        Self {
            id,
            name,
            address,
            receiver: Arc::new(receiver),
        }
    }

    pub fn protocol(&self) -> Protocol {
        match self.id {
            DeviceId::Dlna(_) => Protocol::Dlna,
            DeviceId::Chromecast(_) => Protocol::Chromecast,
        }
    }

    pub fn start(self, media: Media, title: &str, position: f64) -> Result<Session, String> {
        let playback = self.receiver.start(media, title, position)?;
        Ok(Session {
            device: self,
            playback,
        })
    }
}

impl PartialEq for Device {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Device {}

pub struct Session {
    device: Device,
    playback: Box<dyn ReceiverPlayback>,
}

impl Session {
    pub fn device(&self) -> &Device {
        &self.device
    }

    pub fn stop(self) -> Result<(), String> {
        self.playback.stop()
    }
}

pub trait Receiver: Send + Sync {
    fn start(
        &self,
        media: Media,
        title: &str,
        position: f64,
    ) -> Result<Box<dyn ReceiverPlayback>, String>;
}

pub trait ReceiverPlayback: Send {
    fn stop(self: Box<Self>) -> Result<(), String>;
}

pub trait Casting {
    fn cast_media(
        &self,
        bvid: &Bvid,
        cid: NonZeroU64,
        episode: Option<PlaybackEpisode>,
        quality: u32,
        cookie: Option<&HeaderValue>,
    ) -> Result<Media, RequestError>;

    fn discover_cast_devices(&self, protocol: Protocol) -> Result<Vec<Device>, String>;
}
