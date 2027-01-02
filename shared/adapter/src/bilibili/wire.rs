use std::collections::BTreeMap;
use md5::{Digest, Md5};
use url::form_urlencoded;

pub(crate) fn signed_query<'a>(
    params: impl IntoIterator<Item = (&'a str, String)>,
    keys: &[u8; 64],
    now: u64,
) -> BTreeMap<&'a str, String> {
    const ORDER: [usize; 32] = [
        46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19, 29,
        28, 14, 39, 12, 38, 41, 13,
    ];
    let mut params: BTreeMap<_, _> = params.into_iter().collect();
    params.insert("wts", now.to_string());
    let mut encoder = form_urlencoded::Serializer::new(String::new());
    for (name, value) in &params {
        let filtered = value.replace(['!', '\'', '(', ')', '*'], "");
        encoder.append_pair(name, &filtered);
    }
    let query = encoder.finish().replace('+', "%20").replace("%7E", "~");
    let mix = ORDER.map(|index| keys[index]);
    let mut digest = Md5::new_with_prefix(query);
    digest.update(mix);
    params.insert("w_rid", hex(&digest.finalize()));
    params
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    out
}

const HEADER_BYTES: usize = 16;

pub(crate) fn packet(operation: u32, version: u16, body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER_BYTES + body.len());
    bytes.extend(((HEADER_BYTES + body.len()) as u32).to_be_bytes());
    bytes.extend((HEADER_BYTES as u16).to_be_bytes());
    bytes.extend(version.to_be_bytes());
    bytes.extend(operation.to_be_bytes());
    bytes.extend(1u32.to_be_bytes());
    bytes.extend(body);
    bytes
}

pub(crate) struct Packet<'a> {
    pub(crate) version: u16,
    pub(crate) operation: u32,
    pub(crate) body: &'a [u8],
}

pub(crate) struct Packets<'a>(pub(crate) &'a [u8]);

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
