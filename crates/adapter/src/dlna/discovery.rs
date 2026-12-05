use std::{
    collections::BTreeMap,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    thread,
    time::{Duration, Instant},
};

use if_addrs::{IfAddr, Ifv4Addr};
use roxmltree::{Document, Node};
use socket2::{Domain, Protocol, Socket, Type};
use url::{Host, Url};

use super::{AV_TRANSPORT, Device, REQUEST_TIMEOUT, lan_client, read_xml};

const SEARCH_GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);
const SEARCH_WINDOW: Duration = Duration::from_millis(2300);
const MAX_DESCRIPTIONS: usize = 24;

pub(crate) fn discover() -> Result<Vec<Device>, String> {
    let interfaces: BTreeMap<_, _> = if_addrs::get_if_addrs()
        .map_err(|error| format!("无法读取局域网接口（{error}）。"))?
        .into_iter()
        .filter(|interface| {
            interface.is_oper_up() && !interface.is_p2p() && !interface.is_loopback()
        })
        .filter_map(|interface| match interface.addr {
            IfAddr::V4(address) => Some((address.ip, address)),
            IfAddr::V6(_) => None,
        })
        .collect();
    let mut searches = Vec::new();
    let mut failure = None;
    for interface in interfaces.into_values() {
        match search_socket(interface.ip, SEARCH_GROUP) {
            Ok(socket) => searches.push((socket, interface)),
            Err(error) => failure = Some(error),
        }
    }
    if searches.is_empty() {
        return Err(match failure {
            Some(error) => format!("无法启动 DLNA 设备发现（{error}）。"),
            None => "没有可用于 DLNA 设备发现的 IPv4 局域网接口。".into(),
        });
    }
    scan(&searches, SEARCH_WINDOW)
}

pub(super) fn scan(
    searches: &[(UdpSocket, Ifv4Addr)],
    window: Duration,
) -> Result<Vec<Device>, String> {
    let found = listen(searches, window);
    thread::scope(|scope| {
        let descriptions: Vec<_> = found
            .into_values()
            .map(|announcement| scope.spawn(move || describe(&announcement)))
            .collect();
        let mut devices = BTreeMap::new();
        let mut failed = false;
        for response in descriptions {
            match response.join() {
                Ok(Ok(found)) => {
                    for device in found {
                        devices.entry(device.id.clone()).or_insert(device);
                    }
                }
                _ => failed = true,
            }
        }
        if devices.is_empty() && failed {
            return Err("无法读取局域网投屏设备的信息。".into());
        }
        let mut devices: Vec<_> = devices.into_values().collect();
        devices.sort_by(|a, b| (&a.name, a.address).cmp(&(&b.name, b.address)));
        Ok(devices)
    })
}

struct Announcement {
    location: Url,
    address: Ipv4Addr,
    local: Ipv4Addr,
}

pub(super) fn search_socket(local: Ipv4Addr, group: SocketAddrV4) -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.bind(&SocketAddrV4::new(local, 0).into())?;
    socket.set_multicast_if_v4(&local)?;
    socket.set_multicast_ttl_v4(2)?;
    socket.set_nonblocking(true)?;
    for target in [
        "urn:schemas-upnp-org:device:MediaRenderer:1".to_owned(),
        format!("{AV_TRANSPORT}1"),
    ] {
        let query = format!(
            "M-SEARCH * HTTP/1.1\r\nHOST: {group}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {target}\r\n\r\n"
        );
        socket.send_to(query.as_bytes(), &group.into())?;
    }
    Ok(socket.into())
}

fn listen(searches: &[(UdpSocket, Ifv4Addr)], window: Duration) -> BTreeMap<String, Announcement> {
    let deadline = Instant::now() + window;
    let mut announcements = BTreeMap::new();
    let mut buffer = [0; 8192];
    while Instant::now() < deadline && announcements.len() < MAX_DESCRIPTIONS {
        for (socket, interface) in searches {
            for _ in 0..MAX_DESCRIPTIONS {
                let Ok((size, SocketAddr::V4(peer))) = socket.recv_from(&mut buffer) else {
                    break;
                };
                let peer = *peer.ip();
                let mask = u32::from(interface.netmask);
                if u32::from(peer) & mask != u32::from(interface.ip) & mask {
                    continue;
                }
                let Some(location) = parse_reply(&buffer[..size], peer) else {
                    continue;
                };
                announcements
                    .entry(location.to_string())
                    .or_insert(Announcement {
                        location,
                        address: peer,
                        local: interface.ip,
                    });
                if announcements.len() == MAX_DESCRIPTIONS {
                    return announcements;
                }
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    announcements
}

fn parse_reply(bytes: &[u8], peer: Ipv4Addr) -> Option<Url> {
    let mut lines = std::str::from_utf8(bytes).ok()?.lines();
    let mut status = lines.next()?.split_ascii_whitespace();
    if !status.next()?.starts_with("HTTP/1.") || status.next()? != "200" {
        return None;
    }
    let location = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.eq_ignore_ascii_case("location"))?
        .1;
    local_url(Url::parse(location.trim()).ok()?, peer)
}

fn local_url(url: Url, peer: Ipv4Addr) -> Option<Url> {
    (url.scheme() == "http"
        && url.host() == Some(Host::Ipv4(peer))
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

fn describe(announcement: &Announcement) -> Result<Vec<Device>, String> {
    let response = lan_client()
        .map_err(|_| "无法连接投屏设备。")?
        .get(announcement.location.clone())
        .timeout(REQUEST_TIMEOUT)
        .send()
        .map_err(|_| "无法连接投屏设备。")?;
    if !response.status().is_success() {
        return Err("投屏设备返回了无效的描述。".into());
    }
    let xml = read_xml(response, 512 * 1024).map_err(|_| "无法读取投屏设备的描述。")?;
    parse_description(&xml, announcement).ok_or_else(|| "投屏设备描述无效。".into())
}

fn parse_description(xml: &str, announcement: &Announcement) -> Option<Vec<Device>> {
    let description = Document::parse(xml).ok()?;
    let base = match text(description.root_element(), "URLBase") {
        Some(base) => local_url(Url::parse(base).ok()?, announcement.address)?,
        None => announcement.location.clone(),
    };
    Some(
        description
            .descendants()
            .filter(|node| node.has_tag_name("device"))
            .filter_map(|device| {
                let services = device
                    .children()
                    .find(|node| node.has_tag_name("serviceList"))?;
                let (service, control_url) = services
                    .children()
                    .filter(|node| node.has_tag_name("service"))
                    .filter_map(|node| {
                        let service = text(node, "serviceType")?;
                        let version = service.strip_prefix(AV_TRANSPORT)?.parse::<u32>().ok()?;
                        if version == 0 {
                            return None;
                        }
                        let path = text(node, "controlURL")?;
                        let url = local_url(base.join(path).ok()?, announcement.address)?;
                        Some((version, service, url))
                    })
                    .max_by_key(|(version, _, _)| *version)
                    .map(|(_, service, url)| (service, url))?;
                Some(Device {
                    name: text(device, "friendlyName")?.to_owned(),
                    address: IpAddr::V4(announcement.address),
                    id: text(device, "UDN")?.to_ascii_lowercase(),
                    local: announcement.local,
                    control_url,
                    service: service.to_owned(),
                })
            })
            .collect(),
    )
}

fn text<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.children()
        .find(|node| node.has_tag_name(name))?
        .text()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}
