//! A transport that answers from a script, and just enough protobuf to look into requests.
#![allow(dead_code)]

use async_trait::async_trait;
use gravify_api::{ApiError, SpotifyClient, Transport, TransportRequest, TransportResponse};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub const SPCLIENT: &str = "https://spclient.wg.spotify.com";

/// Gives the prepared answers one after the other and keeps the requests.
#[derive(Default)]
pub struct Script {
    answers: Mutex<VecDeque<(u16, Vec<u8>)>>,
    asked: Mutex<Vec<TransportRequest>>,
}

#[async_trait]
impl Transport for Script {
    async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
        self.asked.lock().unwrap().push(request);
        let (status, body) = self.answers.lock().unwrap().pop_front().expect("one request too many");
        Ok(TransportResponse { status, content_type: None, headers: Vec::new(), body })
    }
}

pub fn script(answers: impl IntoIterator<Item = (u16, Vec<u8>)>) -> (SpotifyClient, Arc<Script>) {
    let script = Arc::new(Script { answers: Mutex::new(answers.into_iter().collect()), ..Default::default() });
    (SpotifyClient::new(script.clone()), script)
}

impl Script {
    pub fn asked(&self) -> Vec<TransportRequest> {
        assert!(self.answers.lock().unwrap().is_empty(), "an answer was not asked for");
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

pub fn json_body(v: Value) -> (u16, Vec<u8>) {
    (200, serde_json::to_vec(&v).unwrap())
}

pub fn header<'a>(request: &'a TransportRequest, name: &str) -> Vec<&'a str> {
    request.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str()).collect()
}

pub fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v > 0x7f {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

pub fn num(out: &mut Vec<u8>, field: u64, v: u64) {
    varint(out, field << 3);
    varint(out, v);
}

pub fn text(out: &mut Vec<u8>, field: u64, v: impl AsRef<[u8]>) {
    varint(out, field << 3 | 2);
    varint(out, v.as_ref().len() as u64);
    out.extend_from_slice(v.as_ref());
}

#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    Num(u64, u64),
    Bytes(u64, Vec<u8>),
}

pub fn read(mut data: &[u8]) -> Vec<Field> {
    fn varint(data: &mut &[u8]) -> u64 {
        let end = data.iter().position(|b| b & 0x80 == 0).unwrap() + 1;
        let (now, rest) = data.split_at(end);
        *data = rest;
        now.iter().rev().fold(0, |v, b| v << 7 | u64::from(b & 0x7f))
    }
    let mut out = Vec::new();
    while !data.is_empty() {
        let tag = varint(&mut data);
        let value = varint(&mut data);
        match tag & 7 {
            0 => out.push(Field::Num(tag >> 3, value)),
            2 => {
                let (now, rest) = data.split_at(value as usize);
                data = rest;
                out.push(Field::Bytes(tag >> 3, now.to_vec()));
            }
            other => panic!("wire type {other}"),
        }
    }
    out
}

pub fn bytes(field: u64, text: &str) -> Field {
    Field::Bytes(field, text.as_bytes().to_vec())
}
