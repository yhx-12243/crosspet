use core::io::Seek;
use std::{
    fs::OpenOptions,
    io::{BufReader, BufWriter},
    time::SystemTime,
};

use axum::Extension;
use compact_str::CompactString;
use hashbrown::{HashMap, hash_map::Entry};
use http::StatusCode;
use rmcp::schemars;
use serde::{Deserialize, Serialize};

use crate::libs::{
    constants::{BYTES_EMPTY_STR, BYTES_NULL},
    dir,
    request::JsonReqult,
    response::JkmxJsonResponse,
    serde::SliceMap,
    util::get_millis,
    validate::check_id,
};

#[derive_const(Deserialize, Serialize)]
struct Model(u128, CompactString);

#[derive_const(Deserialize, schemars::JsonSchema)]
pub struct ModelRequest {
    /// 宿主名，记在 `<host>-models.json`；只能是 1～24 个字母、数字、`-`、`_`，否则返回 400。
    host: CompactString,
    /// 会话 id。不传就是空字符串，没有会话 id 的宿主共用这一条。
    #[serde(default)]
    sid: CompactString,
    /// 这次事件里的模型名。非空时记下（覆盖旧的）；不传或为空时只查不写。
    #[serde(default)]
    model: CompactString,
}

pub fn main(
    ModelRequest { host, sid, model }: ModelRequest,
    now: SystemTime,
) -> JkmxJsonResponse {
    const MODEL_KEEP: usize = 50;
    const MODEL_MAX: usize = 60;

    if !check_id(&host, 24) {
        return JkmxJsonResponse::Response(StatusCode::BAD_REQUEST, BYTES_NULL);
    }

    let target = dir::base_with::<"-models.json">(&host);

    let f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(target)?;
    f.lock()?;

    let mut models: HashMap<CompactString, Model> = serde_json::from_reader(BufReader::new(&f)).unwrap_or_default();
    let mut res = BYTES_EMPTY_STR;

    let entry = models.entry(sid);
    if let Entry::Occupied(ref entry) = entry {
        res = serde_json::to_vec(&entry.get().1)?.into();
    }

    if !model.is_empty() {
        entry.insert(Model(get_millis(now), model));

        (&f).rewind()?;
        if models.len() <= MODEL_MAX {
            serde_json::to_writer(BufWriter::new(&f), &models)?;
        } else {
            let mut models = models.into_iter().collect::<Vec<_>>();
            models.partial_sort_unstable_by(..MODEL_KEEP, |(_, Model(a, _)), (_, Model(b, _))| b.cmp(a));
            let models = SliceMap::from_slice(unsafe { models.get_unchecked(..MODEL_KEEP) });
            serde_json::to_writer(BufWriter::new(&f), models)?;
        }

        let pos = (&f).stream_position()?;
        f.set_len(pos)?;
    }

    JkmxJsonResponse::Response(StatusCode::OK, res)
}

pub async fn http(Extension(now): Extension<SystemTime>, req: JsonReqult<ModelRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || main(req?.0, now)).await?
}
