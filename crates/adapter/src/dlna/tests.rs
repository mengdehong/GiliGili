use std::{
    convert::Infallible,
    net::{IpAddr, Ipv4Addr, SocketAddrV4, TcpListener, TcpStream, UdpSocket},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use http_body_util::{BodyExt, Full};
use hyper::{
    Request, Response, StatusCode,
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use media_core::source::MediaCandidate;

use crate::bilibili::USER_AGENT;

use super::{AV_TRANSPORT, Media, Relay, Session, Url, discovery};

const LOOPBACK: Ipv4Addr = Ipv4Addr::LOCALHOST;
const REFERER: &str = "https://www.bilibili.com/video/BV1xx411c7mD";
const TITLE: &str = "夜景 <玻璃> & 水";
const ACTIONS: [&str; 3] = ["SetAVTransportURI", "Play", "Stop"];

#[test]
fn renderer_discovers_and_plays_media_through_the_session_relay() {
    let (fixture, events, shutdown) = http_fixture();
    let responder = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
    let group = Ipv4Addr::new(239, 255, 255, 250);
    responder.join_multicast_v4(&group, &LOOPBACK).unwrap();
    responder
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let group = SocketAddrV4::new(group, responder.local_addr().unwrap().port());
    let socket = discovery::search_socket(LOOPBACK, group).unwrap();
    for (index, target) in [
        "urn:schemas-upnp-org:device:MediaRenderer:1".to_owned(),
        format!("{AV_TRANSPORT}1"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut request = [0; 512];
        let (size, peer) = responder.recv_from(&mut request).unwrap();
        assert_eq!(peer.ip(), IpAddr::from(LOOPBACK));
        let request = std::str::from_utf8(&request[..size]).unwrap();
        assert!(request.starts_with("M-SEARCH * HTTP/1.1\r\n"));
        assert!(request.contains(&format!("ST: {target}\r\n")));
        let response =
            format!("HTTP/1.1 200 OK\r\nLocation: {fixture}/device.xml?reply={index}\r\n\r\n");
        responder.send_to(response.as_bytes(), peer).unwrap();
    }
    let interface = if_addrs::Ifv4Addr {
        ip: LOOPBACK,
        netmask: Ipv4Addr::new(255, 0, 0, 0),
        prefixlen: 8,
        broadcast: None,
    };
    let found = discovery::scan(&[(socket, interface)], Duration::from_millis(100)).unwrap();
    assert_eq!(found.len(), 1);
    let device = &found[0];
    assert_eq!(device.name, "本地电视");
    assert_eq!(device.address, IpAddr::from(LOOPBACK));

    let media = Media {
        referer: REFERER.into(),
        candidates: ["unavailable", "media.mp4"]
            .into_iter()
            .map(|path| MediaCandidate {
                url: format!("{fixture}/{path}?sign=fixture-only"),
                audio: None,
            })
            .collect(),
    };
    let agent = ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .user_agent(USER_AGENT)
        .timeout_global(Some(Duration::from_secs(2)))
        .build()
        .new_agent();
    let relay = Relay::start(
        device.local.into(),
        device.address,
        media.clone(),
        agent.clone(),
    )
    .unwrap();
    let uri = relay.uri().to_owned();
    let session = Session::play(device.clone(), relay, TITLE).unwrap();
    assert_eq!(session.device.id, device.id);
    let (action, body) = events.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(action, ACTIONS[0]);
    assert!(!body.contains("fixture-only"));
    let document = roxmltree::Document::parse(&body).unwrap();
    let field = |name| {
        document
            .descendants()
            .find(|node| node.has_tag_name(name))
            .unwrap()
            .text()
            .unwrap()
    };
    assert_eq!(field("CurrentURI"), uri);
    let metadata = roxmltree::Document::parse(field("CurrentURIMetaData")).unwrap();
    assert_eq!(
        metadata
            .descendants()
            .find(|node| node.has_tag_name("title"))
            .unwrap()
            .text(),
        Some(TITLE)
    );
    assert_eq!(
        events.recv_timeout(Duration::from_secs(1)).unwrap().0,
        ACTIONS[1]
    );

    let head = agent.head(&uri).call().unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    assert_eq!(head.headers()["content-length"], "6");
    let ranged_head = agent
        .head(&uri)
        .header("Range", "bytes=2-4")
        .call()
        .unwrap();
    assert_eq!(ranged_head.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(ranged_head.headers()["content-range"], "bytes 2-4/6");
    let refused_head = agent
        .head(&uri)
        .header("Range", "bytes=10-12")
        .call()
        .unwrap();
    assert_eq!(refused_head.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(refused_head.headers()["content-range"], "bytes */6");
    let mut get = agent.get(&uri).header("Range", "bytes=2-4").call().unwrap();
    assert_eq!(get.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(get.headers()["content-range"], "bytes 2-4/6");
    assert_eq!(get.headers()["content-length"], "3");
    assert_eq!(get.body_mut().read_to_string().unwrap(), "cde");
    let refused = agent
        .get(&uri)
        .header("Range", "bytes=10-12")
        .call()
        .unwrap();
    assert_eq!(refused.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(refused.headers()["content-range"], "bytes */6");
    let wrong_path = Url::parse(&uri).unwrap().join("wrong.mp4").unwrap();
    assert_eq!(
        agent.get(wrong_path.as_str()).call().unwrap().status(),
        StatusCode::NOT_FOUND
    );

    session.stop().unwrap();
    assert_eq!(
        events.recv_timeout(Duration::from_secs(1)).unwrap().0,
        ACTIONS[2]
    );
    assert_listener_closed(&uri);
    let other_peer = super::Device {
        address: IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2)),
        ..device.clone()
    };
    let new_relay = Relay::start(
        other_peer.local.into(),
        other_peer.address,
        media,
        agent.clone(),
    )
    .unwrap();
    let new_uri = new_relay.uri().to_owned();
    assert!(agent.get(&new_uri).call().is_err());
    drop(new_relay);
    assert_listener_closed(&new_uri);
    assert!(events.try_recv().is_err());
    shutdown.send(()).unwrap();
}

fn assert_listener_closed(uri: &str) {
    let address = Url::parse(uri).unwrap().socket_addrs(|| None).unwrap()[0];
    let deadline = Instant::now() + Duration::from_secs(1);
    while TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok() {
        assert!(Instant::now() < deadline, "relay still listening");
        thread::sleep(Duration::from_millis(10));
    }
}

fn http_fixture() -> (
    String,
    mpsc::Receiver<(String, String)>,
    tokio::sync::oneshot::Sender<()>,
) {
    let listener = TcpListener::bind((LOOPBACK, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (send, events) = mpsc::channel();
    let (shutdown, closed) = tokio::sync::oneshot::channel();
    thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            tokio::pin!(closed);
            loop {
                tokio::select! {
                    _ = &mut closed => return,
                    incoming = listener.accept() => {
                        let send = send.clone();
                        tokio::spawn(async move {
                            let (socket, _) = incoming.unwrap();
                            let _ = http1::Builder::new().keep_alive(false).serve_connection(
                                TokioIo::new(socket), service_fn(|request| fixture_reply(request, send.clone())),
                            ).await;
                        });
                    }
                }
            }
        });
    });
    (base, events, shutdown)
}

async fn fixture_reply(
    request: Request<Incoming>,
    send: mpsc::Sender<(String, String)>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let response = match request.uri().path() {
        "/device.xml" => {
            let xml = format!(
                r#"<root xmlns="urn:schemas-upnp-org:device-1-0"><device><friendlyName>本地电视</friendlyName><UDN>uuid:local-renderer</UDN><serviceList><service><serviceType>{AV_TRANSPORT}2</serviceType><controlURL>_urn:schemas-upnp-org:service:AVTransport:2</controlURL></service></serviceList></device></root>"#
            );
            Response::new(Full::new(xml.into()))
        }
        "/_urn:schemas-upnp-org:service:AVTransport:2" => {
            let action = request.headers()["soapaction"]
                .to_str()
                .unwrap()
                .strip_prefix(&format!(r#""{AV_TRANSPORT}2#"#))
                .unwrap()
                .strip_suffix('"')
                .unwrap()
                .to_owned();
            let body = request.into_body().collect().await.unwrap().to_bytes();
            send.send((action, String::from_utf8(body.to_vec()).unwrap()))
                .unwrap();
            Response::new(Full::default())
        }
        "/unavailable" => http_reply(403, None, ""),
        "/media.mp4" => {
            assert_eq!(request.uri().query(), Some("sign=fixture-only"));
            assert_eq!(request.headers()["referer"], REFERER);
            assert_eq!(request.headers()["user-agent"], USER_AGENT);
            assert_eq!(request.headers()["accept-encoding"], "identity");
            if request.method() == hyper::Method::HEAD {
                http_reply(405, None, "")
            } else {
                match request
                    .headers()
                    .get("range")
                    .map(|value| value.to_str().unwrap())
                {
                    Some("bytes=0-0") => http_reply(206, Some("bytes 0-0/6"), "a"),
                    Some("bytes=2-4") => http_reply(206, Some("bytes 2-4/6"), "cde"),
                    Some(_) => http_reply(416, Some("bytes */6"), ""),
                    None => http_reply(200, None, "abcdef"),
                }
            }
        }
        _ => http_reply(404, None, ""),
    };
    Ok(response)
}

fn http_reply(
    status: u16,
    range: Option<&'static str>,
    data: &'static str,
) -> Response<Full<Bytes>> {
    let mut response = Response::builder().status(status);
    if let Some(range) = range {
        response = response.header("Content-Range", range);
    }
    response
        .body(Full::new(Bytes::from_static(data.as_bytes())))
        .unwrap()
}
