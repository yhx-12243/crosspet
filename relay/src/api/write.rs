use core::io::Seek;
use std::{
    fs::{OpenOptions, create_dir_all},
    io::BufWriter,
};

use http::StatusCode;
use serde::Deserialize;
use serde_json::Value;
use soft_canonicalize::soft_canonicalize;

use crate::libs::{constants::BYTES_NULL, dir, request::JsonReqult, response::JkmxJsonResponse};

#[derive_const(Deserialize)]
pub struct WriteRequest {
    file: String,
    data: Value,
}

pub fn main(WriteRequest { file, data }: WriteRequest) -> JkmxJsonResponse {
    let target = dir::get(file.as_ref());
    let target = soft_canonicalize(&target)?;
    let Ok(next) = target.strip_prefix(dir::base()) else { return JkmxJsonResponse::Response(StatusCode::FORBIDDEN, BYTES_NULL) };
    if dir::is_reserved_file_name(next) {
        return JkmxJsonResponse::Response(StatusCode::FORBIDDEN, BYTES_NULL);
    }

    if let Some(parent) = target.parent() {
        create_dir_all(parent)?;
    }

    let mut f = OpenOptions::new().write(true).create(true).truncate(false).open(target)?;
    f.lock()?;

    serde_json::to_writer(BufWriter::new(&f), &data)?;

    let pos = f.stream_position()?;
    f.set_len(pos)?;

    JkmxJsonResponse::Response(StatusCode::OK, BYTES_NULL)
}

pub async fn http(req: JsonReqult<WriteRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || main(req?.0)).await?
}
