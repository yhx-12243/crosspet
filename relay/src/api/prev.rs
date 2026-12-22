use std::fs::File;

use compact_str::CompactString;
use http::StatusCode;
use rmcp::schemars;
use serde::{Deserialize, de::IgnoredAny};

use crate::libs::{
    constants::BYTES_NULL, dir, request::JsonReqult, response::JkmxJsonResponse, validate::check_id,
};

extern crate alloc;

#[derive_const(Deserialize, schemars::JsonSchema)]
pub struct PrevRequest {
    /// 角色 id（按模型换过之后的，比如 `deepseek`）；只能是 1～24 个字母、数字、`-`、`_`，否则返回 400。
    character: CompactString,
    /// 哪个客户端（比如 `claude-cli`、`claude-desktop`）。给了就读按客户端的那份 `<character>@<client>-state.json`
    /// （Claude 桌面和终端同时干活时，主文件里可能是另一边刚写的），不会退回主文件；
    /// 不传、为空或不是 1～24 个字母、数字、`-`、`_` 时读主文件 `<character>-state.json`。
    #[serde(default)]
    client: CompactString,
    /// 为 true 时只查这个客户端仍在工作的最新会话。没有则返回 null。
    #[serde(default)]
    active: bool,
}

pub fn main(PrevRequest { character, client, active }: PrevRequest) -> JkmxJsonResponse {
    if !check_id(&character, 24) {
        return JkmxJsonResponse::Response(StatusCode::BAD_REQUEST, BYTES_NULL);
    }
    if active {
        if !check_id(&client, 24) {
            return JkmxJsonResponse::Response(StatusCode::BAD_REQUEST, BYTES_NULL);
        }
        return super::session::active(&character, &client);
    }

    let mut target = dir::base().to_path_buf();
    if !client.is_empty() && check_id(&client, 24) {
        target.reserve(character.len() + client.len() + 12);
        target.push(&*character);
        let o = target.as_mut_os_string();
        o.push("@");
        o.push(&*client);
        o.push("-state.json");
    } else {
        target.reserve(character.len() + 11);
        target.push(&*character);
        target.as_mut_os_string().push("-state.json");
    }

    let f = File::open(target)?;
    f.lock_shared()?;

    let size = f.metadata().map(|m| usize::try_from(m.len()).unwrap_or(usize::MAX))?;
    let mut bytes = Vec::with_capacity(size);
    alloc::io::default_read_to_end(&mut &f, &mut bytes, Some(size))?;

    let IgnoredAny = serde_json::from_slice(&bytes)?;

    JkmxJsonResponse::Response(StatusCode::OK, bytes.into())
}

pub async fn http(req: JsonReqult<PrevRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || main(req?.0)).await?
}
