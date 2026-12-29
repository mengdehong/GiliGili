use std::{
    collections::{HashSet, VecDeque},
    io::Read,
    num::NonZeroU64,
    str::FromStr,
    sync::Mutex,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use app_core::live_events::{
    DanmakuMedal, DanmakuReport, DanmakuSender, Events, LiveDanmaku, LiveEvent, LiveEvents, SuperChat,
};
use app_core::network::{Priority, ReadScope};
use async_channel::{Receiver, Sender};
use flate2::read::ZlibDecoder;
use futures_util::{SinkExt, StreamExt, stream::FuturesUnordered};
use http::{HeaderValue, header};
use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use tokio::{
    net::TcpStream,
    runtime,
    time::{Instant, interval, sleep, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async_with_config,
    tungstenite::{Message, client::IntoClientRequest, protocol::WebSocketConfig},
};
use url::Host;

use super::{
    Api, LIVE_API, LIVE_SITE, RequestError, USER_AGENT,
    danmaku::picture_url,
    dynamics::read::response::{ident as positive, number, text as nonempty},
};

const AUTH: u32 = 7;
const AUTH_REPLY: u32 = 8;
const HEARTBEAT: u32 = 2;
const HEARTBEAT_REPLY: u32 = 3;
const NOTIFICATION: u32 = 5;
const HEADER_BYTES: usize = 16;
const MAX_FRAME_BYTES: usize = 1024 * 1024;
const MAX_INFLATED_BYTES: usize = 4 * 1024 * 1024;
const SOCKET_TIMEOUT: Duration = Duration::from_secs(8);
const CONNECT_STAGGER: Duration = Duration::from_millis(600);
const MAX_CONCURRENT_CONNECTS: usize = 4;
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
const MIN_RETRY_DELAY: Duration = Duration::from_secs(2);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);
const SEEN_DANMAKU_IDS: usize = 256;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
impl LiveEvents for Api {
    fn live_events(
        &self,
        room: NonZeroU64,
        user: Option<NonZeroU64>,
        cookie: Option<HeaderValue>,
    ) -> Receiver<Events> {
        let (sender, receiver) = async_channel::bounded(128);
        #[cfg(feature = "memory-soak")]
        if matches!(self.transport.replay, Some(super::soak::Replay::Offline)) {
            static OPEN: Mutex<Vec<async_channel::Sender<Events>>> = Mutex::new(Vec::new());
            let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
            open.retain(|tx| !tx.is_closed());
            open.push(sender);
            return receiver;
        }
        #[cfg(feature = "memory-soak")]
        if matches!(self.transport.replay, Some(super::soak::Replay::Screenshots)) {
            for (index, text) in
                ["画面清晰", "颜色正常，声音也同步", "这是测试信号吗？", "下一站去看灯塔"]
                    .into_iter()
                    .enumerate()
            {
                let packet = serde_json::json!({
                    "cmd": "DANMU_MSG",
                    "info": [[], text, [index + 1, format!("观测员 {:02}", index + 1)]],
                });
                if let Some(event) = notification(packet.to_string().as_bytes()) {
                    let _ = sender.try_send(Ok(event));
                }
            }
            return receiver;
        }
        let stream = EventStream {
            api: self.clone(),
            room,
            user,
            cookie,
            sender: sender.clone(),
            reads: ReadScope::default(),
            seen_ids: Mutex::new(VecDeque::with_capacity(SEEN_DANMAKU_IDS)),
        };
        let started = thread::Builder::new()
            .name("bilibili-live-events".into())
            .spawn(move || {
                let Ok(runtime) = runtime::Builder::new_current_thread().enable_all().build() else {
                    let _ = stream.sender.try_send(Err(unavailable_worker()));
                    return;
                };
                runtime.block_on(async {
                    tokio::select! {
                        _ = stream.sender.closed() => {}
                        _ = async {
                            tokio::join!(
                                stream.load_history(),
                                stream.load_super_chats(),
                                stream.reconnect()
                            )
                        } => {}
                    }
                });
                runtime.shutdown_background();
            });
        if started.is_err() {
            let _ = sender.try_send(Err(unavailable_worker()));
        }
        receiver
    }
}

struct EventStream {
    api: Api,
    room: NonZeroU64,
    user: Option<NonZeroU64>,
    cookie: Option<HeaderValue>,
    sender: Sender<Events>,
    reads: ReadScope,
    seen_ids: Mutex<VecDeque<String>>,
}

impl EventStream {
    fn accept_danmaku(&self, id: Option<&str>) -> bool {
        let Some(id) = id.filter(|id| !id.is_empty()) else {
            return true;
        };
        let Ok(mut seen) = self.seen_ids.lock() else {
            return true;
        };
        if seen.iter().any(|existing| existing == id) {
            return false;
        }
        if seen.len() == SEEN_DANMAKU_IDS {
            seen.pop_front();
        }
        seen.push_back(id.to_owned());
        true
    }

    async fn load_history(&self) {
        let api = self.api.clone();
        let room = self.room.to_string();
        let cookie = self.cookie.clone();
        let context = self.reads.context(Priority::Interactive);
        let history = tokio::task::spawn_blocking(move || {
            context.run(|| {
                api.authenticated_get::<HistoryResponse>(
                    LIVE_API,
                    "/xlive/web-room/v1/dM/gethistory",
                    &format!("{LIVE_SITE}/{room}"),
                    &[("roomid", &room), ("room_type", "0")],
                    cookie.as_ref(),
                )
            })
        })
        .await;
        let Ok(Ok(history)) = history else { return };
        for raw in history.room.into_iter().flatten() {
            let Some(message) = history_danmaku(&raw) else {
                continue;
            };
            if !self.accept_danmaku(message.id.as_deref()) {
                continue;
            }
            if self
                .sender
                .send(Ok(LiveEvent::HistoryDanmaku(Box::new(message))))
                .await
                .is_err()
            {
                break;
            }
        }
    }

    async fn load_super_chats(&self) {
        let api = self.api.clone();
        let room = self.room.to_string();
        let cookie = self.cookie.clone();
        let context = self.reads.context(Priority::Interactive);
        let list = tokio::task::spawn_blocking(move || {
            context.run(|| {
                api.authenticated_get::<SuperChatList>(
                    LIVE_API,
                    "/av/v1/SuperChat/getMessageList",
                    &format!("{LIVE_SITE}/{room}"),
                    &[("room_id", &room)],
                    cookie.as_ref(),
                )
            })
        })
        .await;
        let Ok(Ok(list)) = list else { return };
        let now = SystemTime::now();
        for chat in list
            .list
            .into_iter()
            .flatten()
            .filter_map(|chat| super_chat(&chat))
            .filter(|chat| chat.expires_at > now)
        {
            if self.sender.send(Ok(LiveEvent::SuperChat(chat))).await.is_err() {
                break;
            }
        }
    }

    async fn reconnect(&self) {
        let mut delay = MIN_RETRY_DELAY;
        loop {
            let error = match self.connect().await {
                Ok(mut socket) => {
                    delay = MIN_RETRY_DELAY;
                    self.listen(&mut socket).await
                }
                Err(error) => error,
            };
            let permanent = !error.can_auto_retry();
            if self.sender.send(Err(error)).await.is_err() || permanent {
                return;
            }
            sleep(delay).await;
            delay = (delay * 2).min(MAX_RETRY_DELAY);
        }
    }

    async fn connect(&self) -> Result<Socket, RequestError> {
        let api = self.api.clone();
        let room = self.room;
        let cookie = self.cookie.clone();
        let context = self.reads.context(Priority::Interactive);
        let info = tokio::task::spawn_blocking(move || {
            context.run(|| {
                if context.cancelled() {
                    return Err(RequestError::Unavailable("请求已取消。".into()));
                }
                let signed = api.sign_wbi_query(
                    [("id", room.to_string()), ("web_location", "444.8".into())],
                    cookie.as_ref(),
                )?;
                let query: Vec<_> = signed.iter().map(|(key, value)| (*key, value.as_str())).collect();
                api.authenticated_get::<EventInfo>(
                    LIVE_API,
                    "/xlive/web-room/v1/index/getDanmuInfo",
                    &format!("{LIVE_SITE}/{room}"),
                    &query,
                    cookie.as_ref(),
                )
            })
        })
        .await
        .map_err(|_| unavailable_worker())??;
        let auth = serde_json::to_vec(&Auth {
            roomid: room,
            uid: self.user.map_or(0, NonZeroU64::get),
            protover: 2,
            platform: "web",
            auth_type: 2,
            key: &info.token,
        })
        .map_err(|_| RequestError::Unavailable("无法构造直播弹幕认证数据。".into()))?;

        let mut seen = HashSet::new();
        let addresses: Vec<_> = info
            .host_list
            .into_iter()
            .filter_map(EventHost::address)
            .filter(|address| seen.insert(address.clone()))
            .collect();
        let (socket, payload) = connect_any(addresses, &auth, CONNECT_STAGGER, SOCKET_TIMEOUT)
            .await
            .ok_or_else(|| RequestError::Retryable("暂时无法连接直播弹幕。".into()))?;
        let _ = self.sender.try_send(Ok(LiveEvent::Connected));
        self.receive(&payload).await;
        Ok(socket)
    }

    async fn listen(&self, socket: &mut Socket) -> RequestError {
        let mut heartbeat = interval(HEARTBEAT_INTERVAL);
        let mut last_reply = Instant::now();
        loop {
            tokio::select! {
                _ = heartbeat.tick() => {
                    if last_reply.elapsed() >= HEARTBEAT_INTERVAL * 2
                        || !matches!(timeout(SOCKET_TIMEOUT, socket.send(packet(HEARTBEAT, &[]))).await, Ok(Ok(())))
                    {
                        break;
                    }
                }
                message = socket.next() => match message {
                    Some(Ok(Message::Binary(payload))) => {
                        if self.receive(&payload).await {
                            last_reply = Instant::now();
                        }
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    _ => {}
                }
            }
        }
        RequestError::Retryable("直播弹幕连接已断开，正在重连。".into())
    }

    async fn receive(&self, bytes: &[u8]) -> bool {
        let mut heartbeat = false;
        for signal in signals(bytes) {
            match signal {
                Signal::Heartbeat | Signal::Notification(LiveEvent::Connected) => heartbeat = true,
                Signal::Notification(LiveEvent::Danmaku(message)) => {
                    if self.accept_danmaku(message.id.as_deref()) {
                        let _ = self.sender.try_send(Ok(LiveEvent::Danmaku(message)));
                    }
                }
                Signal::Notification(LiveEvent::HistoryDanmaku(message)) => {
                    if self.accept_danmaku(message.id.as_deref()) {
                        let _ = self.sender.try_send(Ok(LiveEvent::HistoryDanmaku(message)));
                    }
                }
                Signal::Notification(event @ LiveEvent::SuperChat(_)) => {
                    if self.sender.send(Ok(event)).await.is_err() {
                        break;
                    }
                }
            }
        }
        heartbeat
    }
}

fn unavailable_worker() -> RequestError {
    RequestError::Unavailable("无法启动直播弹幕连接。".into())
}

async fn connect_any(
    addresses: Vec<String>,
    auth: &[u8],
    stagger_delay: Duration,
    attempt_timeout: Duration,
) -> Option<(Socket, tokio_tungstenite::tungstenite::Bytes)> {
    let mut pending = addresses.into_iter().peekable();
    let first = pending.next()?;
    let mut in_flight = FuturesUnordered::new();
    in_flight.push(timeout(attempt_timeout, authenticate_socket(first, auth)));
    let mut stagger = std::pin::pin!(sleep(stagger_delay));

    loop {
        if in_flight.is_empty() {
            let next = pending.next()?;
            in_flight.push(timeout(attempt_timeout, authenticate_socket(next, auth)));
            stagger.as_mut().reset(Instant::now() + stagger_delay);
        }
        let can_stagger = pending.peek().is_some() && in_flight.len() < MAX_CONCURRENT_CONNECTS;
        tokio::select! {
            biased;
            Some(outcome) = in_flight.next() => {
                if let Ok(Some(connected)) = outcome {
                    drop(in_flight);
                    return Some(connected);
                }
                if in_flight.len() < MAX_CONCURRENT_CONNECTS
                    && let Some(next) = pending.next()
                {
                    in_flight.push(timeout(attempt_timeout, authenticate_socket(next, auth)));
                    stagger.as_mut().reset(Instant::now() + stagger_delay);
                }
            }
            _ = &mut stagger, if can_stagger => {
                if let Some(next) = pending.next() {
                    in_flight.push(timeout(attempt_timeout, authenticate_socket(next, auth)));
                    stagger.as_mut().reset(Instant::now() + stagger_delay);
                }
            }
        }
    }
}

async fn authenticate_socket(
    address: String,
    auth: &[u8],
) -> Option<(Socket, tokio_tungstenite::tungstenite::Bytes)> {
    let mut request = address.into_client_request().ok()?;
    request
        .headers_mut()
        .insert(header::ORIGIN, HeaderValue::from_static(LIVE_SITE));
    request
        .headers_mut()
        .insert(header::USER_AGENT, HeaderValue::from_static(USER_AGENT));
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME_BYTES))
        .max_frame_size(Some(MAX_FRAME_BYTES));
    let (mut socket, _) = connect_async_with_config(request, Some(config), false).await.ok()?;
    socket.send(packet(AUTH, auth)).await.ok()?;
    while let Some(Ok(message)) = socket.next().await {
        match message {
            Message::Binary(payload) => {
                let reply = Packets(&payload)
                    .find(|packet| matches!((packet.version, packet.operation), (0 | 1, AUTH_REPLY)));
                let Some(reply) = reply else { continue };
                if serde_json::from_slice::<AuthReply>(reply.body).ok()?.code != 0 {
                    return None;
                }
                return Some((socket, payload));
            }
            Message::Close(_) => return None,
            _ => {}
        }
    }
    None
}

#[derive(Deserialize)]
struct EventInfo {
    token: String,
    host_list: Vec<EventHost>,
}

#[derive(Deserialize)]
struct EventHost {
    host: Option<String>,
    wss_port: Option<u16>,
}

impl EventHost {
    fn address(self) -> Option<String> {
        let host = self.host?;
        let Host::Domain(host) = Host::parse(&host).ok()? else {
            return None;
        };
        let subdomain = host.strip_suffix(".chat.bilibili.com")?;
        if subdomain.is_empty() || subdomain.split('.').any(str::is_empty) {
            return None;
        }
        let port = self.wss_port.filter(|port| *port != 0)?;
        Some(format!("wss://{host}:{port}/sub"))
    }
}

#[derive(Serialize)]
struct Auth<'a> {
    roomid: NonZeroU64,
    uid: u64,
    protover: u16,
    platform: &'static str,
    #[serde(rename = "type")]
    auth_type: u8,
    key: &'a str,
}

#[derive(Deserialize)]
struct AuthReply {
    code: i32,
}

#[derive(Deserialize)]
struct SuperChatList {
    list: Option<Vec<Box<RawValue>>>,
}

#[derive(Deserialize)]
struct HistoryResponse {
    room: Option<Vec<Value>>,
}

fn history_danmaku(item: &Value) -> Option<LiveDanmaku> {
    let text = item.get("text")?.as_str()?.to_owned();
    let uid = positive(&item["uid"]);
    let sender = uid.map(|uid| DanmakuSender {
        uid,
        name: nonempty(&item["nickname"]).unwrap_or_default().into(),
    });
    let medal = match &item["medal"] {
        Value::Array(parts) => Some(DanmakuMedal {
            name: nonempty(parts.get(1)?)?.into(),
            level: number(parts.first()?)?,
            lit: parts
                .get(11)
                .is_some_and(|v| number(v) == Some(1) || v.as_bool() == Some(true)),
        }),
        Value::Object(_) => Some(DanmakuMedal {
            name: nonempty(&item["medal"]["name"])?.into(),
            level: number(&item["medal"]["level"])?,
            lit: number(&item["medal"]["is_light"]) == Some(1)
                || item["medal"]["is_light"].as_bool() == Some(true),
        }),
        _ => None,
    };
    let id = nonempty(&item["id_str"]).map(str::to_owned);
    let check = &item["check_info"];
    let report = (|| {
        sender.as_ref()?;
        Some(DanmakuReport {
            id: id.clone()?,
            signature: nonempty(&check["ct"])?.into(),
            timestamp: positive(&check["ts"])?.get(),
            kind: number(&item["dm_type"]).unwrap_or(0),
        })
    })();
    let reply_to = positive(&item["reply_mid"]).map(|uid| DanmakuSender {
        uid,
        name: nonempty(&item["reply_uname"]).unwrap_or_default().into(),
    });
    let image = super::comments::emote_sources(&item["emoticon"]).find_map(picture_url);
    let emotes = item["emots"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(label, value)| {
            (!label.is_empty()).then_some(())?;
            Some((label.clone(), super::comments::emote_sources(value).find_map(picture_url)?))
        })
        .collect::<Vec<_>>();
    if text.trim().is_empty() && image.is_none() {
        return None;
    }
    Some(LiveDanmaku {
        text,
        sender,
        medal,
        image,
        emotes,
        id,
        reply_to,
        report,
    })
}

#[derive(Deserialize)]
struct WireSuperChat {
    id: WireNumber<NonZeroU64>,
    end_time: WireNumber<u64>,
    price: u32,
    message: String,
    user_info: SuperChatUser,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WireNumber<T> {
    Number(T),
    Text(String),
}

impl<T: FromStr> WireNumber<T> {
    fn into_number(self) -> Option<T> {
        match self {
            Self::Number(value) => Some(value),
            Self::Text(value) => value.parse().ok(),
        }
    }
}

#[derive(Deserialize)]
struct SuperChatUser {
    uname: String,
}

fn super_chat(data: &RawValue) -> Option<SuperChat> {
    let wire: WireSuperChat = serde_json::from_str(data.get()).ok()?;
    Some(SuperChat {
        id: wire.id.into_number()?,
        author: wire.user_info.uname,
        message: wire.message,
        price: wire.price,
        expires_at: UNIX_EPOCH.checked_add(Duration::from_secs(wire.end_time.into_number()?))?,
    })
}

#[derive(Deserialize)]
struct WireNotification<'a> {
    cmd: &'a str,
    #[serde(borrow)]
    info: Option<Vec<&'a RawValue>>,
    #[serde(borrow)]
    data: Option<&'a RawValue>,
}

fn notification(body: &[u8]) -> Option<LiveEvent> {
    let wire: WireNotification<'_> = serde_json::from_slice(body).ok()?;
    match wire.cmd.split(':').next()? {
        "DANMU_MSG" => danmaku(&wire.info?).map(Box::new).map(LiveEvent::Danmaku),
        "SUPER_CHAT_MESSAGE" => super_chat(wire.data?).map(LiveEvent::SuperChat),
        _ => None,
    }
}

fn danmaku(info: &[&RawValue]) -> Option<LiveDanmaku> {
    let text: String = serde_json::from_str(info.get(1)?.get()).ok()?;
    let header = info
        .first()
        .and_then(|raw| serde_json::from_str::<Value>(raw.get()).ok())
        .unwrap_or_default();
    let body = &header[15];
    let user = &body["user"];
    let legacy_user = info
        .get(2)
        .and_then(|raw| serde_json::from_str::<Value>(raw.get()).ok())
        .unwrap_or_default();
    let uid = positive(&user["uid"]);
    let legacy_uid = positive(&legacy_user[0]);
    let sender = uid.or(legacy_uid).map(|uid| {
        let legacy_name = (legacy_uid == Some(uid)).then(|| nonempty(&legacy_user[1])).flatten();
        DanmakuSender {
            uid,
            name: nonempty(&user["base"]["name"])
                .or(legacy_name)
                .unwrap_or_default()
                .into(),
        }
    });
    let medal = (|| {
        let medal = &user["medal"];
        Some(DanmakuMedal {
            name: nonempty(&medal["name"])?.into(),
            level: number(&medal["level"])?,
            lit: number(&medal["is_light"]) == Some(1) || medal["is_light"].as_bool() == Some(true),
        })
    })()
    .or_else(|| {
        let legacy: Value = serde_json::from_str(info.get(3)?.get()).ok()?;
        Some(DanmakuMedal {
            name: nonempty(&legacy[1])?.into(),
            level: number(&legacy[0])?,
            lit: false,
        })
    });
    let extra = match &body["extra"] {
        Value::String(json) => serde_json::from_str(json).unwrap_or_default(),
        Value::Object(_) => body["extra"].clone(),
        _ => Value::Null,
    };
    let check = info
        .get(9)
        .and_then(|raw| serde_json::from_str::<Value>(raw.get()).ok())
        .unwrap_or_default();
    let id = nonempty(&extra["id_str"]).map(str::to_owned);
    let report = (|| {
        sender.as_ref()?;
        Some(DanmakuReport {
            id: id.clone()?,
            signature: nonempty(&check["ct"])?.into(),
            timestamp: positive(&check["ts"])?.get(),
            kind: number(&extra["dm_type"])?,
        })
    })();
    let reply_to = positive(&extra["reply_mid"]).map(|uid| DanmakuSender {
        uid,
        name: nonempty(&extra["reply_uname"]).unwrap_or_default().into(),
    });
    let image = super::comments::emote_sources(&header[13]).find_map(picture_url);
    let emotes = extra["emots"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(label, value)| {
            (!label.is_empty()).then_some(())?;
            Some((label.clone(), super::comments::emote_sources(value).find_map(picture_url)?))
        })
        .collect::<Vec<_>>();
    if text.trim().is_empty() && image.is_none() {
        return None;
    }
    Some(LiveDanmaku {
        text,
        sender,
        medal,
        image,
        emotes,
        id,
        reply_to,
        report,
    })
}

fn packet(operation: u32, body: &[u8]) -> Message {
    let mut bytes = Vec::with_capacity(HEADER_BYTES + body.len());
    bytes.extend(((HEADER_BYTES + body.len()) as u32).to_be_bytes());
    bytes.extend((HEADER_BYTES as u16).to_be_bytes());
    bytes.extend(1u16.to_be_bytes());
    bytes.extend(operation.to_be_bytes());
    bytes.extend(1u32.to_be_bytes());
    bytes.extend(body);
    Message::binary(bytes)
}

struct Packet<'a> {
    version: u16,
    operation: u32,
    body: &'a [u8],
}

struct Packets<'a>(&'a [u8]);

impl<'a> Iterator for Packets<'a> {
    type Item = Packet<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let bytes = std::mem::take(&mut self.0);
        let header = bytes.first_chunk::<HEADER_BYTES>()?;
        let total = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let header_len = u16::from_be_bytes([header[4], header[5]]) as usize;
        if header_len < HEADER_BYTES {
            return None;
        }
        let body = bytes.get(header_len..total)?;
        self.0 = &bytes[total..];
        Some(Packet {
            version: u16::from_be_bytes([header[6], header[7]]),
            operation: u32::from_be_bytes([header[8], header[9], header[10], header[11]]),
            body,
        })
    }
}

enum Signal {
    Heartbeat,
    Notification(LiveEvent),
}

impl Packet<'_> {
    fn signal(self) -> Option<Signal> {
        match (self.version, self.operation) {
            (0 | 1, HEARTBEAT_REPLY) => Some(Signal::Heartbeat),
            (0 | 1, NOTIFICATION) => notification(self.body).map(Signal::Notification),
            _ => None,
        }
    }
}

fn signals(bytes: &[u8]) -> Vec<Signal> {
    let mut signals = Vec::new();
    let mut remaining = MAX_INFLATED_BYTES;
    for packet in Packets(bytes) {
        if (packet.version, packet.operation) == (2, NOTIFICATION) {
            let mut inflated = Vec::new();
            let decoded = ZlibDecoder::new(packet.body)
                .take(remaining as u64 + 1)
                .read_to_end(&mut inflated);
            if inflated.len() > remaining {
                break;
            }
            remaining -= inflated.len();
            if decoded.is_ok() {
                signals.extend(Packets(&inflated).filter_map(Packet::signal));
            }
        } else {
            signals.extend(packet.signal());
        }
    }
    signals
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use flate2::{Compression, write::ZlibEncoder};

    use super::*;

    #[test]
    fn decodes_danmaku_and_super_chat_in_a_compressed_batch() {
        let danmaku =
            packet(NOTIFICATION, br#"{"cmd":"DANMU_MSG:4:0:2:2:2:0","info":[[],"hello",[123]]}"#);
        let mut settings = vec![Value::Null; 16];
        settings[13] = serde_json::json!({"url":"//i0.hdslb.com/emoticon.png"});
        settings[15] = serde_json::json!({
            "user": {"uid":123,"base":{"name":"viewer"},"medal":{"name":"Fan","level":17,"is_light":1}},
            "extra":r#"{"id_str":"1234567890","dm_type":1,"reply_mid":42,"reply_uname":"host"}"#,
        });
        let mut info = vec![Value::Null; 10];
        info[0] = Value::Array(settings);
        info[1] = Value::String("hello host".into());
        info[9] = serde_json::json!({"ts":1700000000,"ct":"server-signature"});
        let rich = packet(
            NOTIFICATION,
            serde_json::json!({"cmd":"DANMU_MSG","info":info})
                .to_string()
                .as_bytes(),
        );
        let chat = packet(
            NOTIFICATION,
            br#"{"cmd":"SUPER_CHAT_MESSAGE","data":{"id":"23","end_time":1700000000,"price":30,"message":"thanks","user_info":{"uname":"viewer"}}}"#,
        );
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&danmaku.into_data()).unwrap();
        encoder.write_all(&rich.into_data()).unwrap();
        encoder.write_all(&chat.into_data()).unwrap();
        let mut compressed = packet(NOTIFICATION, &encoder.finish().unwrap()).into_data().to_vec();
        compressed[7] = 2;
        compressed.extend(packet(HEARTBEAT_REPLY, &[0; 4]).into_data());

        let events = signals(&compressed);
        assert!(matches!(
            events.as_slice(),
            [
                Signal::Notification(LiveEvent::Danmaku(danmaku)),
                Signal::Notification(LiveEvent::Danmaku(rich)),
                Signal::Notification(LiveEvent::SuperChat(chat)),
                Signal::Heartbeat
            ] if danmaku.text == "hello"
                && danmaku.report.is_none()
                && rich.sender == Some(DanmakuSender { uid: NonZeroU64::new(123).unwrap(), name: "viewer".into() })
                && rich.medal == Some(DanmakuMedal { name: "Fan".into(), level: 17, lit: true })
                && rich.image.as_ref().is_some_and(|image| image.as_str() == "https://i0.hdslb.com/emoticon.png")
                && rich.reply_to == Some(DanmakuSender { uid: NonZeroU64::new(42).unwrap(), name: "host".into() })
                && rich.report == Some(DanmakuReport { id: "1234567890".into(), signature: "server-signature".into(), timestamp: 1_700_000_000, kind: 1 })
                && chat == &SuperChat {
                id: NonZeroU64::new(23).unwrap(),
                author: "viewer".into(),
                message: "thanks".into(),
                price: 30,
                expires_at: UNIX_EPOCH + Duration::from_secs(1_700_000_000)
            }
        ));
    }

    #[test]
    fn decodes_history_danmaku_entries_with_medal_and_emotes() {
        let entry = serde_json::json!({
            "text": "刚刚[赞]",
            "uid": 99,
            "nickname": "观众",
            "medal": [12, "星光", "主播", 0, 0, "", 0, 0, 0, 0, 0, 1],
            "id_str": "hist-1",
            "dm_type": 0,
            "check_info": {"ts": 1700000001, "ct": "sig"},
            "emots": {"[赞]": {"url": "//i0.hdslb.com/zan.png","gif_url":"//i0.hdslb.com/zan.gif"}}
        });
        let msg = history_danmaku(&entry).unwrap();
        assert_eq!(msg.text, "刚刚[赞]");
        assert_eq!(
            msg.sender,
            Some(DanmakuSender {
                uid: NonZeroU64::new(99).unwrap(),
                name: "观众".into(),
            })
        );
        assert_eq!(msg.medal, Some(DanmakuMedal { name: "星光".into(), level: 12, lit: true }));
        assert_eq!(msg.id.as_deref(), Some("hist-1"));
        assert_eq!(msg.emotes.len(), 1);
        assert_eq!(msg.emotes[0].0, "[赞]");
        assert_eq!(msg.emotes[0].1.as_str(), "https://i0.hdslb.com/zan.gif");
    }

    #[test]
    fn skips_a_truncated_packet_after_valid_events() {
        let mut bytes = packet(HEARTBEAT_REPLY, &[]).into_data().to_vec();
        bytes.extend(
            &packet(NOTIFICATION, br#"{"cmd":"DANMU_MSG","info":[[],"hello"]}"#).into_data()[..16],
        );
        assert!(matches!(signals(&bytes).as_slice(), [Signal::Heartbeat]));
    }

    #[test]
    fn restricts_websocket_connections_to_bilibili_chat_hosts() {
        let address = |host, port| {
            EventHost {
                host: Some(String::from(host)),
                wss_port: Some(port),
            }
            .address()
        };
        assert_eq!(
            address("broadcastlv.chat.bilibili.com", 2245).as_deref(),
            Some("wss://broadcastlv.chat.bilibili.com:2245/sub")
        );
        for host in [
            "bilibili.com",
            "chat.bilibili.com",
            "chat.bilibili.com.example.org",
            "example.org@broadcastlv.chat.bilibili.com",
        ] {
            assert_eq!(address(host, 2245), None);
        }
        assert_eq!(address("broadcastlv.chat.bilibili.com", 0), None);
    }

    #[test]
    fn staggered_connect_fails_over_without_leaking_sockets() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        use tokio::{io::AsyncReadExt, net::TcpListener};

        let rt = runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let active_blackholes = Arc::new(AtomicUsize::new(0));
            let spawn_blackhole = |counter: Arc<AtomicUsize>| async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                tokio::spawn(async move {
                    loop {
                        let Ok((mut socket, _)) = listener.accept().await else {
                            break;
                        };
                        let counter = counter.clone();
                        tokio::spawn(async move {
                            counter.fetch_add(1, Ordering::SeqCst);
                            let mut buf = [0u8; 32];
                            while matches!(socket.read(&mut buf).await, Ok(n) if n > 0) {}
                            counter.fetch_sub(1, Ordering::SeqCst);
                        });
                    }
                });
                format!("ws://{addr}/sub")
            };

            let bh1 = spawn_blackhole(active_blackholes.clone()).await;
            let bh2 = spawn_blackhole(active_blackholes.clone()).await;

            let ff_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let ff_addr = ff_listener.local_addr().unwrap();
            tokio::spawn(async move {
                while let Ok((socket, _)) = ff_listener.accept().await {
                    drop(socket);
                }
            });
            let fast_fail = format!("ws://{ff_addr}/sub");

            let healthy_hits = Arc::new(AtomicUsize::new(0));
            let spawn_healthy = |hits: Arc<AtomicUsize>| async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                tokio::spawn(async move {
                    loop {
                        let Ok((stream, _)) = listener.accept().await else {
                            break;
                        };
                        let hits = hits.clone();
                        tokio::spawn(async move {
                            hits.fetch_add(1, Ordering::SeqCst);
                            let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
                                return;
                            };
                            if let Some(Ok(Message::Binary(_))) = ws.next().await {
                                let _ = ws.send(packet(AUTH_REPLY, br#"{"code":0}"#)).await;
                                while let Some(Ok(_)) = ws.next().await {}
                            }
                        });
                    }
                });
                format!("ws://{addr}/sub")
            };

            let ok1 = spawn_healthy(healthy_hits.clone()).await;
            let ok2 = spawn_healthy(healthy_hits.clone()).await;
            let auth = br#"{"roomid":1,"uid":0,"protover":2,"platform":"web","type":2,"key":"k"}"#;
            let stagger = Duration::from_millis(40);
            let attempt_timeout = Duration::from_secs(4);

            let first = connect_any(vec![ok1.clone(), ok2], auth, stagger, attempt_timeout).await;
            assert!(first.is_some());
            assert_eq!(healthy_hits.load(Ordering::SeqCst), 1);

            let started = Instant::now();
            let failover =
                connect_any(vec![bh1.clone(), bh2.clone(), ok1.clone()], auth, stagger, attempt_timeout)
                    .await;
            assert!(failover.is_some());
            assert!(started.elapsed() < Duration::from_secs(1));
            drop(failover);
            sleep(Duration::from_millis(50)).await;
            assert_eq!(active_blackholes.load(Ordering::SeqCst), 0);

            let started = Instant::now();
            let fast =
                connect_any(vec![fast_fail, ok1], auth, Duration::from_secs(2), attempt_timeout).await;
            assert!(fast.is_some());
            assert!(started.elapsed() < Duration::from_millis(500));

            let cancelled = timeout(
                Duration::from_millis(120),
                connect_any(vec![bh1, bh2], auth, stagger, attempt_timeout),
            )
            .await;
            assert!(cancelled.is_err());
            sleep(Duration::from_millis(50)).await;
            assert_eq!(active_blackholes.load(Ordering::SeqCst), 0);
        });
    }

    #[test]
    fn zlib_bomb_stops_at_inflated_budget() {
        let payload = vec![0u8; MAX_INFLATED_BYTES + 64 * 1024];
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(&payload).unwrap();
        let mut frame = packet(NOTIFICATION, &encoder.finish().unwrap()).into_data().to_vec();
        frame[7] = 2;
        frame.extend(packet(HEARTBEAT_REPLY, &[]).into_data());
        assert!(signals(&frame).is_empty());
    }

    mod property_tests {
        use super::*;
        use proptest::prelude::*;
        use url::Url;

        fn frame_strategy() -> impl Strategy<Value = Vec<u8>> {
            let crafted = (
                0u32..=256u32,
                0u16..=40u16,
                prop_oneof![Just(0u16), Just(1u16), Just(2u16), Just(3u16)],
                prop_oneof![
                    Just(HEARTBEAT),
                    Just(HEARTBEAT_REPLY),
                    Just(NOTIFICATION),
                    Just(AUTH_REPLY),
                    Just(99u32)
                ],
                prop::collection::vec(any::<u8>(), 0..=128),
                any::<bool>(),
            )
                .prop_map(
                    |(total, header_len, version, operation, body, use_actual_len)| {
                        let total = if use_actual_len {
                            (usize::from(header_len) + body.len()) as u32
                        } else {
                            total
                        };
                        let mut out = Vec::with_capacity(16 + body.len());
                        out.extend(total.to_be_bytes());
                        out.extend(header_len.to_be_bytes());
                        out.extend(version.to_be_bytes());
                        out.extend(operation.to_be_bytes());
                        out.extend(1u32.to_be_bytes());
                        out.extend(body);
                        out
                    },
                );
            prop_oneof![
                prop::collection::vec(any::<u8>(), 0..=512),
                prop::collection::vec(crafted, 1..=4).prop_map(|parts| parts.concat()),
            ]
        }

        fn event_host_strategy() -> impl Strategy<Value = (Option<String>, Option<u16>)> {
            let host = prop::option::of(prop_oneof![
                Just("broadcastlv.chat.bilibili.com".to_owned()),
                Just("tx-bj-live-comet-01.chat.bilibili.com".to_owned()),
                Just("a.b.chat.bilibili.com".to_owned()),
                Just("chat.bilibili.com".to_owned()),
                Just(".chat.bilibili.com".to_owned()),
                Just("a..b.chat.bilibili.com".to_owned()),
                Just("127.0.0.1".to_owned()),
                Just("[::1]".to_owned()),
                Just("broadcastlv.chat.bilibili.com.evil.example".to_owned()),
                Just("user@broadcastlv.chat.bilibili.com".to_owned()),
                "[a-z0-9.-]{0,16}\\.chat\\.bilibili\\.com",
                ".*",
            ]);
            let port = prop::option::of(prop_oneof![Just(0u16), 1u16..=u16::MAX]);
            (host, port)
        }

        proptest! {
            #![proptest_config(ProptestConfig {
                cases: 128,
                failure_persistence: None,
                ..ProptestConfig::default()
            })]

            #[test]
            fn signals_never_panics_on_arbitrary_or_malformed_frames(bytes in frame_strategy()) {
                let _ = signals(&bytes);
            }

            #[test]
            fn event_host_address_enforces_strict_bilibili_wss_boundary(
                (host, wss_port) in event_host_strategy(),
            ) {
                let original_port = wss_port;
                let address = EventHost { host, wss_port }.address();
                if original_port == Some(0) || original_port.is_none() {
                    prop_assert_eq!(address, None);
                    return Ok(());
                }
                if let Some(addr) = address {
                    prop_assert!(addr.starts_with("wss://"));
                    prop_assert!(addr.ends_with("/sub"));
                    let parsed = Url::parse(&addr).unwrap();
                    prop_assert_eq!(parsed.scheme(), "wss");
                    prop_assert!(parsed.username().is_empty());
                    prop_assert!(parsed.password().is_none());
                    prop_assert!(parsed.port().is_some_and(|p| p != 0));
                    match parsed.host() {
                        Some(Host::Domain(domain)) => {
                            let sub = domain.strip_suffix(".chat.bilibili.com");
                            prop_assert!(sub.is_some_and(|s| !s.is_empty() && !s.split('.').any(str::is_empty)));
                        }
                        _ => prop_assert!(false, "expected domain host"),
                    }
                }
            }
        }
    }
}
