//! MessagePack (binary, default) and JSON (debug) encodings (plan §3.2: `rmp-serde` with
//! named fields, so MessagePack maps carry the same keys as JSON).

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::enums::Encoding;
use crate::error::CodecError;

/// Encodes as MessagePack with field names (`to_vec_named`).
pub fn to_msgpack<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, CodecError> {
    Ok(rmp_serde::to_vec_named(value)?)
}

/// Decodes MessagePack.
pub fn from_msgpack<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, CodecError> {
    Ok(rmp_serde::from_slice(bytes)?)
}

/// Encodes as compact JSON.
pub fn to_json<T: Serialize + ?Sized>(value: &T) -> Result<String, CodecError> {
    Ok(serde_json::to_string(value)?)
}

/// Decodes JSON.
pub fn from_json<T: DeserializeOwned>(text: &str) -> Result<T, CodecError> {
    Ok(serde_json::from_str(text)?)
}

/// A frame ready for the socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireBytes {
    Binary(Vec<u8>),
    Text(String),
}

/// Encodes a frame in the connection's encoding.
pub fn encode<T: Serialize + ?Sized>(
    value: &T,
    encoding: Encoding,
) -> Result<WireBytes, CodecError> {
    Ok(match encoding {
        Encoding::MsgPack => WireBytes::Binary(to_msgpack(value)?),
        Encoding::Json => WireBytes::Text(to_json(value)?),
    })
}
