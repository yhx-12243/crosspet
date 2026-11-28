use core::io::Seek;
use std::{
    fs::{OpenOptions, create_dir_all},
    io::BufWriter,
};

use compact_str::CompactString;
use http::StatusCode;
use rmcp::schemars;
use serde::Deserialize;
use serde_json::Value;
use soft_canonicalize::soft_canonicalize;

use crate::libs::{
    constants::BYTES_NULL, dir, request::JsonReqult, response::JkmxJsonResponse,
};

#[derive_const(Deserialize, schemars::JsonSchema)]
pub struct WriteRequest {
    /// 要写的文件，相对状态目录（`~/.crosspet`）的路径，比如 `gpt-state.json`、`seen-gpt`。
    /// 解析后跑到状态目录外面，或者是 `relay.sock`、`sessions.lock`，返回 403；中间缺的目录会建好。
    file: CompactString,
    /// 要写进去的 JSON，整个文件替换成它。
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

#[test]
fn f() {
    let schema = schemars::schema_for!(WriteRequest);
    println!("{}", schema.as_value());
}
