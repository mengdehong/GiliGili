mod discovery;

#[cfg(test)]
mod tests;

use std::{
    net::{IpAddr, Ipv4Addr},
    time::Duration,
};

use giligili::bilibili::streams::Media;
use quick_xml::escape::escape;
use roxmltree::Document;
use ureq::Agent;
use url::Url;

pub(crate) use discovery::discover;
use crate::cast_relay::{CONTENT_FEATURES, MIME_TYPE, Relay, cdn_agent};

const SOAP_NAMESPACE: &str = "http://schemas.xmlsoap.org/soap/envelope/";
const AV_TRANSPORT: &str = "urn:schemas-upnp-org:service:AVTransport:";

#[derive(Clone, Debug)]
pub(crate) struct Device {
    pub(crate) name: String,
    pub(crate) address: IpAddr,
    id: String,
    local: Ipv4Addr,
    control_url: Url,
    service: String,
}

impl PartialEq for Device {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Device {}

pub(crate) struct Session {
    device: Device,
    relay: Relay,
}

impl Session {
    pub(crate) fn start(device: Device, media: Media, title: &str) -> Result<Self, String> {
        let relay = Relay::start(device.local.into(), device.address, media, cdn_agent())?;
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

    pub(crate) fn device(&self) -> &Device {
        &self.device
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
        let service = &self.service;
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="{SOAP_NAMESPACE}" s:encodingStyle="http://schemas.xmlsoap.org/soap/encoding/"><s:Body><u:{action} xmlns:u="{service}"><InstanceID>0</InstanceID>{args}</u:{action}></s:Body></s:Envelope>"#,
        );
        let mut response = lan_agent()
            .post(self.control_url.as_str())
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header("SOAPACTION", format!(r#""{service}#{action}""#))
            .send(body)
            .map_err(|_| format!("投屏设备未响应 {action}。"))?;
        let status = response.status();
        let text = response
            .body_mut()
            .with_config()
            .limit(64 * 1024)
            .read_to_string()
            .map_err(|_| format!("无法读取投屏设备的 {action} 响应。"))?;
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
            return Err(format!(
                "投屏设备拒绝 {action}（HTTP {}）。",
                status.as_u16()
            ));
        }
        Ok(())
    }
}

fn lan_agent() -> Agent {
    Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(4)))
        .build()
        .new_agent()
}
