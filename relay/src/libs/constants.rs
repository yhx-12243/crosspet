#![allow(clippy::declare_interior_mutable_const)]

use bytes::Bytes;
use http::header::{HeaderName, HeaderValue};

pub const BYTES_NULL: Bytes = Bytes::from_static(b"null");
pub const BYTES_EMPTY_STR: Bytes = Bytes::from_static(b"\"\"");
pub const BYTES_ZERO: Bytes = Bytes::from_static(b"0");
pub const REMOTE_ADDR: HeaderName = HeaderName::from_static("009f34034b761c32384fde345378c488efc18c59");
pub const APPLICATION_JSON_UTF_8: HeaderValue = HeaderValue::from_static("application/json; charset=utf-8");
