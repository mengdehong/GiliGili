use std::io::{Read, Write};

use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, bufread::GzDecoder, write::GzEncoder};
use prost::Message;
use ureq::http::{HeaderValue, header};

use super::{ConversationId, MessagesClient, session_type, timestamp, unavailable};
use crate::bilibili::{
    RequestError, api_error, http_error,
    network::{BODY_LIMIT, ResponseRead},
};

const APP_UA: &str = "Mozilla/5.0 BiliDroid/8.43.0 (bbcallen@gmail.com) os/android model/android mobi_app/android build/8430300 channel/master innerVer/8430300 osVer/15 network/2";
const HD_UA: &str = "Mozilla/5.0 BiliDroid/2.0.1 (bbcallen@gmail.com) os/android model/android_hd mobi_app/android_hd build/2001100 channel/master innerVer/2001100 osVer/15 network/2";
const HD_APP: &str = "android_hd";
const HD_BUILD: i32 = 2_001_100;
const IM_INTERFACE: &str = "bilibili.im.interface.v1.ImInterface";
const GRPC_GZIP_THRESHOLD: usize = 64;
const REPLY_REQUIRED: i32 = 21_047;

impl MessagesClient {
    pub(super) fn send_album_share(
        &self,
        recipient: ConversationId,
        kind: i32,
        content: String,
    ) -> Result<(), RequestError> {
        let ConversationId::Direct(uid) = recipient else {
            return Err(unavailable("请选择一位用户分享图文。"));
        };
        let sender_uid = i64::try_from(self.session.account().mid.get())
            .map_err(|_| unavailable("当前账号编号无效。"))?;
        let receiver_id = i64::try_from(uid.get()).map_err(|_| unavailable("收件人编号无效。"))?;
        let timestamp =
            i64::try_from(timestamp()).map_err(|_| unavailable("无法读取当前时间。"))?;
        let response: SendResponse = self.im_rpc(
            IM_INTERFACE,
            "SendMsg",
            SendRequest {
                message: Some(SendMessage {
                    sender_uid,
                    receiver_type: session_type(recipient).into(),
                    receiver_id,
                    kind,
                    content,
                    timestamp,
                    status: Some(0),
                    new_face_version: 1,
                }),
                device: uuid::Uuid::new_v4().to_string(),
            },
        )?;
        if response.key == 0 {
            return Err(RequestError::InvalidResponse(
                "哔哩哔哩未返回已发送消息的编号。".into(),
            ));
        }
        Ok(())
    }

    pub(super) fn im_rpc<T: Message + Default>(
        &self,
        service: &str,
        action: &str,
        request: impl Message,
    ) -> Result<T, RequestError> {
        let key = self.session.access_key().ok_or_else(|| {
            RequestError::SignIn("当前登录缺少 App 凭据，请重新扫码登录主账号。".into())
        })?;
        let authorization = sensitive_header(&format!("identify_v1 {key}"))?;

        let hd = service == IM_INTERFACE;
        let body = request.encode_to_vec();
        let gzip = hd && body.len() > GRPC_GZIP_THRESHOLD;
        let frame = request_frame(body, gzip)?;

        let mut request = self
            .api
            .transport
            .grpc_post(format!("https://app.bilibili.com/{service}/{action}"))
            .header(header::AUTHORIZATION, authorization)
            .header("te", "trailers")
            .header("env", "prod")
            .header("x-bili-aurora-zone", "sh001");
        if hd {
            let buvid = self
                .buvid
                .as_ref()
                .map(|id| id.as_str())
                .or_else(|| self.session.cookies().get("buvid3"));
            let metadata = HdMetadata {
                access_key: key.to_owned(),
                app: HD_APP.into(),
                device: "android".into(),
                build: HD_BUILD,
                channel: "master".into(),
                buvid: buvid.unwrap_or_default().into(),
                platform: "android".into(),
            };
            let metadata = sensitive_header(&STANDARD.encode(metadata.encode_to_vec()))?;
            request = request
                .header(header::USER_AGENT, HD_UA)
                .header("app-key", HD_APP)
                .header("x-bili-metadata-bin", metadata);
            if let Some(buvid) = buvid {
                request = request.header("buvid", sensitive_header(buvid)?);
            }
        } else {
            request = request
                .header(header::USER_AGENT, APP_UA)
                .header("app-key", "android64");
        }
        if gzip {
            request = request.header("grpc-encoding", "gzip");
        }
        let mut response = request.send(frame).map_err(http_error)?;
        let get_header = |name| {
            response
                .headers()
                .get(name)
                .and_then(|value| value.to_str().ok())
        };
        if get_header("grpc-status") != Some("0") {
            let code = get_header("bili-status-code")
                .and_then(|code| code.parse::<i32>().ok())
                .filter(|code| *code != 0);
            let message = get_header("grpc-message")
                .filter(|msg| !msg.is_empty())
                .map(str::to_owned);
            return Err(match code {
                Some(REPLY_REQUIRED) => unavailable("对方回复或关注你后，才可继续发送私信。"),
                Some(code) => api_error(code, message),
                None => RequestError::Retryable("哔哩哔哩未返回会话请求结果。".into()),
            });
        }

        let bytes = response.read_bytes(BODY_LIMIT).map_err(http_error)?;
        if bytes.is_empty() {
            return Ok(T::default());
        }
        let invalid_response =
            || RequestError::Retryable("哔哩哔哩返回了无法读取的会话请求结果。".into());
        let (header, data) = bytes
            .split_first_chunk::<5>()
            .filter(|(header, data)| {
                u32::from_be_bytes([header[1], header[2], header[3], header[4]]) as usize
                    == data.len()
            })
            .ok_or_else(invalid_response)?;
        match header[0] {
            0 => T::decode(data),
            1 => {
                let mut decoded = Vec::new();
                GzDecoder::new(data)
                    .take(BODY_LIMIT + 1)
                    .read_to_end(&mut decoded)
                    .map_err(|_| invalid_response())?;
                if decoded.len() as u64 > BODY_LIMIT {
                    return Err(invalid_response());
                }
                T::decode(decoded.as_slice())
            }
            _ => return Err(invalid_response()),
        }
        .map_err(|_| invalid_response())
    }
}

fn sensitive_header(value: &str) -> Result<HeaderValue, RequestError> {
    let mut value =
        HeaderValue::from_str(value).map_err(|_| unavailable("登录凭据无效，请重新登录。"))?;
    value.set_sensitive(true);
    Ok(value)
}

fn request_frame(mut body: Vec<u8>, gzip: bool) -> Result<Vec<u8>, RequestError> {
    if gzip {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        body = encoder
            .write_all(&body)
            .and_then(|_| encoder.finish())
            .map_err(|_| RequestError::Retryable("无法编码会话请求。".into()))?;
    }
    let mut frame = Vec::with_capacity(5 + body.len());
    frame.push(u8::from(gzip));
    frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

#[derive(Message)]
struct HdMetadata {
    #[prost(string, tag = "1")]
    access_key: String,
    #[prost(string, tag = "2")]
    app: String,
    #[prost(string, tag = "3")]
    device: String,
    #[prost(int32, tag = "4")]
    build: i32,
    #[prost(string, tag = "5")]
    channel: String,
    #[prost(string, tag = "6")]
    buvid: String,
    #[prost(string, tag = "7")]
    platform: String,
}

#[derive(Message)]
struct SendRequest {
    #[prost(message, optional, tag = "1")]
    message: Option<SendMessage>,
    #[prost(string, tag = "5")]
    device: String,
}

#[derive(Message)]
struct SendMessage {
    #[prost(int64, tag = "1")]
    sender_uid: i64,
    #[prost(int32, tag = "2")]
    receiver_type: i32,
    #[prost(int64, tag = "3")]
    receiver_id: i64,
    #[prost(int32, tag = "5")]
    kind: i32,
    #[prost(string, tag = "6")]
    content: String,
    #[prost(int64, tag = "8")]
    timestamp: i64,
    #[prost(int32, optional, tag = "12")]
    status: Option<i32>,
    #[prost(int32, tag = "16")]
    new_face_version: i32,
}

#[derive(Message)]
struct SendResponse {
    #[prost(int64, tag = "1")]
    key: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_request_frame_carries_the_protobuf_body() {
        let body = vec![b'x'; GRPC_GZIP_THRESHOLD + 1];
        let frame = request_frame(body.clone(), true).unwrap();
        let (header, compressed) = frame.split_first_chunk::<5>().unwrap();
        assert_eq!(header[0], 1);
        assert_eq!(
            u32::from_be_bytes(header[1..].try_into().unwrap()) as usize,
            compressed.len()
        );
        let mut received = Vec::new();
        GzDecoder::new(compressed)
            .read_to_end(&mut received)
            .unwrap();
        assert_eq!(received, body);
    }

    #[test]
    fn send_message_uses_the_im_interface_wire_fields() {
        let request = SendRequest {
            message: Some(SendMessage {
                sender_uid: 11,
                receiver_type: 1,
                receiver_id: 22,
                kind: 7,
                content: "{}".into(),
                timestamp: 33,
                status: Some(0),
                new_face_version: 1,
            }),
            device: "d".into(),
        };
        assert_eq!(
            request.encode_to_vec(),
            [
                0x0a, 0x13, 0x08, 11, 0x10, 1, 0x18, 22, 0x28, 7, 0x32, 2, b'{', b'}', 0x40, 33,
                0x60, 0, 0x80, 0x01, 1, 0x2a, 1, b'd',
            ]
        );
    }
}
