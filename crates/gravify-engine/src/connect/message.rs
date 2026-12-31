//! What the dealer sends and how it is packed. Behavior: `docs/spec/devices.md` section 9.

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use serde_json::Value;
use std::io::Read;
use std::sync::Arc;

/// Nothing Spotify sends comes near this. It keeps a broken message from filling the memory.
const LARGEST: u64 = 16 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    Json(Value),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub uri: String,
    pub payload: Option<Payload>,
}

/// Something the dealer waits for an answer to.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub key: String,
    pub ident: String,
    pub payload: Option<Payload>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Frame {
    /// The first message of a connection carries its id.
    Connection(Arc<str>),
    Message(Message),
    Request(Request),
    Pong,
    Other,
}

pub fn parse(text: &str) -> Frame {
    let Ok(v) = serde_json::from_str::<Value>(text) else { return Frame::Other };
    let text = |key: &str| v.get(key).and_then(Value::as_str);
    match text("type") {
        Some("pong") => Frame::Pong,
        Some("message") => {
            let uri = text("uri").unwrap_or_default();
            if let Some(id) = connection_id(uri, &v) {
                return Frame::Connection(id);
            }
            let parts = v.get("payloads").and_then(Value::as_array).map_or(&[][..], |p| p);
            Frame::Message(Message { uri: uri.into(), payload: unpack(parts, is_gzip(&v)) })
        }
        Some("request") => {
            let Some(key) = text("key") else { return Frame::Other };
            let payload = match v.get("payload") {
                Some(Value::Object(o)) if o.contains_key("compressed") => unpack(&[o["compressed"].clone()], true),
                Some(Value::Null) | None => None,
                Some(other) => unpack(std::slice::from_ref(other), is_gzip(&v)),
            };
            let ident = text("message_ident").unwrap_or_default().into();
            Frame::Request(Request { key: key.into(), ident, payload })
        }
        _ => Frame::Other,
    }
}

pub fn reply(key: &str, ok: bool) -> String {
    serde_json::json!({ "type": "reply", "key": key, "payload": { "success": ok } }).to_string()
}

fn header<'a>(frame: &'a Value, name: &str) -> Option<&'a str> {
    let headers = frame.get("headers")?.as_object()?;
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name))?.1.as_str()
}

fn is_gzip(frame: &Value) -> bool {
    header(frame, "Transfer-Encoding").is_some_and(|e| e.eq_ignore_ascii_case("gzip"))
}

fn connection_id(uri: &str, frame: &Value) -> Option<Arc<str>> {
    let (_, in_uri) = uri.strip_prefix("hm://pusher/")?.split_once("/connections/")?;
    match header(frame, "Spotify-Connection-Id") {
        Some(id) => Some(id.into()),
        None => Some(undo_percent(in_uri).into()),
    }
}

fn undo_percent(text: &str) -> String {
    let (mut out, mut rest) = (Vec::new(), text.as_bytes());
    while let Some((&b, tail)) = rest.split_first() {
        let code = tail.get(..2).filter(|_| b == b'%');
        let byte = code.and_then(|c| std::str::from_utf8(c).ok()).and_then(|c| u8::from_str_radix(c, 16).ok());
        out.push(byte.unwrap_or(b));
        rest = if byte.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Payloads are JSON as it is, or text in base64 that may be compressed. A long one can come in several parts.
fn unpack(parts: &[Value], gzip: bool) -> Option<Payload> {
    let first = parts.first()?;
    if !first.is_string() {
        return Some(Payload::Json(first.clone()));
    }
    let mut bytes = Vec::new();
    for part in parts.iter().filter_map(Value::as_str) {
        match BASE64.decode(part) {
            Ok(b) => bytes.extend(b),
            Err(_) => bytes.extend(part.as_bytes()),
        }
    }
    if gzip || bytes.starts_with(&[0x1f, 0x8b]) {
        let mut plain = Vec::new();
        flate2::read::GzDecoder::new(&bytes[..]).take(LARGEST).read_to_end(&mut plain).ok()?;
        bytes = plain;
    }
    let looks_like_json = matches!(bytes.iter().find(|b| !b.is_ascii_whitespace()), Some(b'{' | b'['));
    match looks_like_json.then(|| serde_json::from_slice(&bytes)) {
        Some(Ok(v)) => Some(Payload::Json(v)),
        _ => Some(Payload::Bytes(bytes)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn gzip(text: &str) -> String {
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(text.as_bytes()).unwrap();
        BASE64.encode(z.finish().unwrap())
    }

    fn payload(frame: Value) -> Option<Payload> {
        match parse(&frame.to_string()) {
            Frame::Message(m) => m.payload,
            Frame::Request(r) => r.payload,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_connection_id_is_in_the_header_or_else_in_the_address() {
        let uri = "hm://pusher/v1/connections/abc%2Bd%3D";
        let with = json!({"type": "message", "uri": uri, "headers": {"Spotify-Connection-Id": "from-header"}});
        assert_eq!(parse(&with.to_string()), Frame::Connection("from-header".into()));
        let without = json!({"type": "message", "uri": uri});
        assert_eq!(parse(&without.to_string()), Frame::Connection("abc+d=".into()));
    }

    #[test]
    fn payloads_come_plain_packed_and_in_parts() {
        let want = Some(Payload::Json(json!({"a": 1})));
        assert_eq!(payload(json!({"type": "message", "uri": "u", "payloads": [{"a": 1}]})), want);
        let packed = gzip(r#"{"a":1}"#);
        let headers = json!({"transfer-encoding": "gzip"});
        assert_eq!(payload(json!({"type": "message", "uri": "u", "headers": headers, "payloads": [packed]})), want);
        let whole = r#"{"a":1}"#;
        let parts = [BASE64.encode(&whole[..3]), BASE64.encode(&whole[3..])];
        assert_eq!(payload(json!({"type": "message", "uri": "u", "payloads": parts})), want);
        assert_eq!(payload(json!({"type": "message", "uri": "u"})), None);
        let proto = payload(json!({"type": "message", "uri": "u", "payloads": [BASE64.encode([8, 7])]}));
        assert_eq!(proto, Some(Payload::Bytes(vec![8, 7])));
    }

    #[test]
    fn a_request_is_unpacked_and_answered_with_its_key() {
        let frame = json!({
            "type": "request", "key": "k/1", "message_ident": "hm://connect-state/v1/player/command",
            "payload": {"compressed": gzip(r#"{"command":{"endpoint":"pause"}}"#)}
        });
        let Frame::Request(r) = parse(&frame.to_string()) else { panic!() };
        assert_eq!(r.payload, Some(Payload::Json(json!({"command": {"endpoint": "pause"}}))));
        let answer: Value = serde_json::from_str(&reply(&r.key, true)).unwrap();
        assert_eq!(answer, json!({"type": "reply", "key": "k/1", "payload": {"success": true}}));
    }

    #[test]
    fn nonsense_does_no_harm() {
        for text in ["", "[]", "{}", r#"{"type":"request"}"#, r#"{"type":"message","uri":"hm://pusher/x"}"#] {
            assert!(!matches!(parse(text), Frame::Connection(_) | Frame::Request(_)), "{text}");
        }
        assert_eq!(undo_percent("%zz%4"), "%zz%4");
        let broken =
            json!({"type": "message", "uri": "u", "headers": {"Transfer-Encoding": "gzip"}, "payloads": ["AAAA"]});
        assert_eq!(payload(broken), None);
    }
}
