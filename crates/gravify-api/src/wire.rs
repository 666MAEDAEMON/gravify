//! Minimal Protocol Buffers wire encoder and decoder for the few messages that have no JSON form.

use crate::error::ApiError;

#[derive(Debug, Clone, Copy)]
pub struct WireField<'a> {
    pub number: u32,
    pub wire_type: u8,
    pub varint: u64,
    pub bytes: &'a [u8],
}

pub fn write_varint(buf: &mut Vec<u8>, mut value: u64) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            buf.push(byte);
            break;
        }
        buf.push(byte | 0x80);
    }
}

pub fn write_tag(buf: &mut Vec<u8>, field_number: u32, wire_type: u8) {
    write_varint(buf, ((field_number as u64) << 3) | (wire_type as u64));
}

pub fn write_varint_field(buf: &mut Vec<u8>, field_number: u32, value: u64) {
    write_tag(buf, field_number, 0);
    write_varint(buf, value);
}

pub fn write_bytes_field(buf: &mut Vec<u8>, field_number: u32, data: &[u8]) {
    write_tag(buf, field_number, 2);
    write_varint(buf, data.len() as u64);
    buf.extend_from_slice(data);
}

pub fn write_string_field(buf: &mut Vec<u8>, field_number: u32, text: &str) {
    write_bytes_field(buf, field_number, text.as_bytes());
}

pub fn write_fixed64_field(buf: &mut Vec<u8>, field_number: u32, value: u64) {
    write_tag(buf, field_number, 1);
    buf.extend_from_slice(&value.to_le_bytes());
}

fn read_varint(input: &[u8], pos: &mut usize) -> Result<u64, ApiError> {
    let mut value = 0u64;
    let mut shift = 0u32;
    loop {
        if *pos >= input.len() {
            return Err(ApiError::Decode("truncated protobuf varint".into()));
        }
        let byte = input[*pos];
        *pos += 1;
        if shift == 63 && byte > 1 {
            return Err(ApiError::Decode("protobuf varint overflow".into()));
        }
        value |= ((byte & 0x7f) as u64)
            .checked_shl(shift)
            .ok_or_else(|| ApiError::Decode("protobuf varint overflow".into()))?;
        if (byte & 0x80) == 0 {
            return Ok(value);
        }
        shift += 7;
        if shift >= 64 {
            return Err(ApiError::Decode("protobuf varint too long".into()));
        }
    }
}

pub fn decode_fields(input: &[u8]) -> Result<Vec<WireField<'_>>, ApiError> {
    Ok(decode_fields_with_raw(input)?.into_iter().map(|(f, _)| f).collect())
}

/// Decodes protobuf wire fields while returning each field's exact original tag+value byte slice.
pub fn decode_fields_with_raw(input: &[u8]) -> Result<Vec<(WireField<'_>, &'_ [u8])>, ApiError> {
    let mut fields = Vec::new();
    let mut pos = 0;
    while pos < input.len() {
        let start = pos;
        let tag = read_varint(input, &mut pos)?;
        if tag > u32::MAX as u64 {
            return Err(ApiError::Decode("protobuf tag overflow".into()));
        }
        let number = (tag >> 3) as u32;
        let wire_type = (tag & 0x07) as u8;
        if number == 0 {
            return Err(ApiError::Decode("protobuf field number 0".into()));
        }
        match wire_type {
            0 => {
                let varint = read_varint(input, &mut pos)?;
                fields.push((WireField { number, wire_type, varint, bytes: &[] }, &input[start..pos]));
            }
            1 => {
                if pos + 8 > input.len() {
                    return Err(ApiError::Decode("truncated 64-bit protobuf field".into()));
                }
                let bytes = &input[pos..pos + 8];
                pos += 8;
                fields.push((WireField { number, wire_type, varint: 0, bytes }, &input[start..pos]));
            }
            2 => {
                let len = usize::try_from(read_varint(input, &mut pos)?)
                    .map_err(|_| ApiError::Decode("protobuf length overflow".into()))?;
                if pos.checked_add(len).is_none_or(|end| end > input.len()) {
                    return Err(ApiError::Decode("truncated length-delimited protobuf field".into()));
                }
                let bytes = &input[pos..pos + len];
                pos += len;
                fields.push((WireField { number, wire_type, varint: 0, bytes }, &input[start..pos]));
            }
            5 => {
                if pos + 4 > input.len() {
                    return Err(ApiError::Decode("truncated 32-bit protobuf field".into()));
                }
                let bytes = &input[pos..pos + 4];
                pos += 4;
                fields.push((WireField { number, wire_type, varint: 0, bytes }, &input[start..pos]));
            }
            other => {
                return Err(ApiError::Decode(format!("unsupported protobuf wire type {other}")));
            }
        }
    }
    Ok(fields)
}

pub fn first_varint(fields: &[WireField<'_>], number: u32) -> Option<u64> {
    fields.iter().find(|f| f.number == number && f.wire_type == 0).map(|f| f.varint)
}

pub fn first_bytes<'a>(fields: &[WireField<'a>], number: u32) -> Option<&'a [u8]> {
    fields.iter().find(|f| f.number == number && f.wire_type == 2).map(|f| f.bytes)
}

pub fn first_string(fields: &[WireField<'_>], number: u32) -> String {
    first_bytes(fields, number).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
}
