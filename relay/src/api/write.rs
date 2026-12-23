use core::io::Seek;
use std::{
    fs::{File, OpenOptions, create_dir_all},
    io::{self, BufWriter, Write},
};

use compact_str::CompactString;
use http::StatusCode;
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use soft_canonicalize::soft_canonicalize;

use crate::libs::{constants::BYTES_NULL, dir, request::JsonReqult, response::JkmxJsonResponse};

#[derive_const(Deserialize, schemars::JsonSchema)]
pub struct WriteRequest {
    /// 要写的文件，相对状态目录（`~/.crosspet`）的路径，比如 `gpt-state.json`、`seen-gpt`。
    /// 解析后跑到状态目录外面，或者是 `relay.sock`、`sessions.lock`，返回 403；中间缺的目录会建好。
    file: CompactString,
    /// 要写进去的 JSON，整个文件替换成它。
    data: Value,
}

pub fn main(WriteRequest { file, data }: WriteRequest) -> JkmxJsonResponse {
    locked(&file, false, |_| Ok(Some(data)))
}

// 局部更新和整份替换共用路径检查和同一把文件锁。返回 None 时不改内容和修改时间。
pub(super) fn locked<T: Serialize>(
    file: &str,
    read: bool,
    change: impl FnOnce(&File) -> io::Result<Option<T>>,
) -> JkmxJsonResponse {
    let target = dir::get(file.as_ref());
    let target = soft_canonicalize(&target)?;
    let Ok(next) = target.strip_prefix(dir::base()) else { return JkmxJsonResponse::Response(StatusCode::FORBIDDEN, BYTES_NULL) };
    if dir::is_reserved_file_name(next) {
        return JkmxJsonResponse::Response(StatusCode::FORBIDDEN, BYTES_NULL);
    }

    if let Some(parent) = target.parent() {
        create_dir_all(parent)?;
    }

    let f = OpenOptions::new().read(read).write(true).create(true).truncate(false).open(target)?;
    f.lock()?;

    let Some(data) = change(&f)? else {
        return JkmxJsonResponse::Response(StatusCode::OK, BYTES_NULL);
    };
    if read {
        (&f).rewind()?;
    }
    let mut writer = BufWriter::new(&f);
    serde_json::to_writer(&mut writer, &data)?;
    writer.flush()?;

    let pos = (&f).stream_position()?;
    f.set_len(pos)?;

    JkmxJsonResponse::Response(StatusCode::OK, BYTES_NULL)
}

pub async fn http(req: JsonReqult<WriteRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || main(req?.0)).await?
}
