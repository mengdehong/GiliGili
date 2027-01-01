mod discovery;

#[cfg(test)]
mod tests;

use std::{
    io::{self, Read},
    net::{IpAddr, Ipv4Addr},
    sync::OnceLock,
    time::Duration,
};

use media_core::source::Media;
use quick_xml::escape::escape;
use reqwest::{
    blocking::{Client, Response},
    redirect::Policy,
};
use roxmltree::Document;
use url::Url;

use crate::cast_relay::{CONTENT_FEATURES, MIME_TYPE, Relay, cdn_client};
pub(crate) use discovery::discover;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(4);
const SOAP_NAMESPACE: &str = "http://schemas.xmlsoap.org/soap/envelope/";
const AV_TRANSPORT: &str = "urn:schemas-upnp-org:service:AVTransport:";
const RENDERING_CONTROL: &str = "urn:schemas-upnp-org:service:RenderingControl:";

#[derive(Clone, Debug)]
pub(crate) struct Device {
    pub(crate) name: String,
    pub(crate) address: IpAddr,
    pub(crate) id: String,
    local: Ipv4Addr,
    control_url: Url,
    service: String,
    rendering_control_url: Option<Url>,
    rendering_service: Option<String>,
}

pub(crate) struct Session {
    device: Device,
    relay: Relay,
}

impl Session {
    pub(crate) fn start(device: Device, media: Media, title: &str) -> Result<Self, String> {
        let relay = Relay::start(device.local.into(), device.address, media, cdn_client()?)?;
        Self::play(device, relay, title)
    }

    fn play(device: Device, relay: Relay, title: &str) -> Result<Self, String> {
        let session = Self { device, relay };
        let metadata = format!(
            r#"<DIDL-Lite xmlns="urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:upnp="urn:schemas-upnp-org:metadata-1-0/upnp/"><item id="0" parentID="-1" restricted="1"><dc:title>{}</dc:title><upnp:class>object.item.videoItem</upnp:class><res protocolInfo="http-get:*:{MIME_TYPE}:{CONTENT_FEATURES}">{}</res></item></DIDL-Lite>"#,
            escape(title),
            escape(session.relay.uri()),
        );
        let args = format!(
            "<CurrentURI>{}</CurrentURI><CurrentURIMetaData>{}</CurrentURIMetaData>",
            escape(session.relay.uri()),
            escape(metadata),
        );
        session.device.action("SetAVTransportURI", &args)?;
        if let Err(error) = session.device.action("Play", "<Speed>1</Speed>") {
            let _ = session.stop();
            return Err(error);
        }
        Ok(session)
    }

    pub(crate) fn play_resume(&self) -> Result<(), String> {
        self.device.action("Play", "<Speed>1</Speed>")
    }

    pub(crate) fn pause(&self) -> Result<(), String> {
        self.device.action("Pause", "")
    }

    pub(crate) fn seek(&self, position: f64) -> Result<(), String> {
        let secs = if position.is_finite() && position > 0. {
            position.floor() as u64
        } else {
            0
        };
        let target = format!("{:02}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60);
        self.device
            .action("Seek", &format!("<Unit>REL_TIME</Unit><Target>{target}</Target>"))
    }

    pub(crate) fn set_volume(&self, volume: u8) -> Result<(), String> {
        let (Some(url), Some(service)) =
            (&self.device.rendering_control_url, &self.device.rendering_service)
        else {
            return Err("当前 DLNA 设备不支持音量控制。".into());
        };
        self.device.soap(
            url,
            service,
            "SetVolume",
            &format!("<Channel>Master</Channel><DesiredVolume>{}</DesiredVolume>", volume.min(100)),
        )
    }

    pub(crate) fn stop(&self) -> Result<(), String> {
        if self.relay.close() {
            self.device.action("Stop", "")?;
        }
        Ok(())
    }
}

impl Device {
    fn action(&self, action: &str, args: &str) -> Result<(), String> {
        self.soap(&self.control_url, &self.service, action, args)
    }

    fn soap(&self, url: &Url, service: &str, action: &str, args: &str) -> Result<(), String> {
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="{SOAP_NAMESPACE}" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body><u:{action} xmlns:u="{service}"><InstanceID>0</InstanceID>{args}</u:{action}></s:Body></s:Envelope>"#,
        );
        let response = lan_client()
            .map_err(|_| format!("投屏设备未响应 {action}。"))?
            .post(url.clone())
            .timeout(REQUEST_TIMEOUT)
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header("SOAPACTION", format!(r#""{service}#{action}""#))
            .body(body)
            .send()
            .map_err(|_| format!("投屏设备未响应 {action}。"))?;
        let status = response.status();
        let text =
            read_xml(response, 64 * 1024).map_err(|_| format!("无法读取投屏设备的 {action} 响应。"))?;
        if let Ok(document) = Document::parse(&text)
            && let Some(fault) = document
                .descendants()
                .find(|node| node.has_tag_name((SOAP_NAMESPACE, "Fault")))
        {
            let code = fault
                .descendants()
                .find(|node| node.has_tag_name("errorCode"))
                .and_then(|node| node.text())
                .and_then(|code| code.trim().parse::<u16>().ok());
            return Err(match code {
                Some(code) => format!("投屏设备拒绝 {action}（UPnP {code}）。"),
                None => format!("投屏设备拒绝 {action}。"),
            });
        }
        if !status.is_success() {
            return Err(format!("投屏设备拒绝 {action}（HTTP {}）。", status.as_u16()));
        }
        Ok(())
    }
}

fn lan_client() -> Result<&'static Client, ()> {
    static CLIENT: OnceLock<Result<Client, reqwest::Error>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            crate::ensure_tls_provider();
            Client::builder()
                .http1_only()
                .no_proxy()
                .redirect(Policy::none())
                .referer(false)
                .retry(reqwest::retry::never())
                .pool_idle_timeout(Duration::from_secs(15))
                .pool_max_idle_per_host(3)
                .build()
        })
        .as_ref()
        .map_err(|_| ())
}

fn read_xml(response: Response, limit: usize) -> io::Result<String> {
    let mut xml = String::new();
    response.take(limit as u64 + 1).read_to_string(&mut xml)?;
    if xml.len() > limit {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    Ok(xml)
}
