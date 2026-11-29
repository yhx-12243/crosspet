use core::{
    ascii::Char,
    hash::{Hasher, SipHasher13},
    io::{Seek, SeekFrom, Write},
};
use std::{
    fs::OpenOptions,
    io::{BufReader, BufWriter},
    time::SystemTime,
};

use axum::Extension;
use compact_str::CompactString;
use http::StatusCode;
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{Deserializer as JDeserializer, Serializer as JSerializer};

use crate::libs::{
    constants::BYTES_NULL,
    dir,
    request::JsonReqult,
    response::JkmxJsonResponse,
    schemars::nullable_string,
    serde::{de_fixed_ascii_str, ser_fixed_ascii_str},
    util::{get_millis, hex_digit},
    validate::check_id,
};

#[derive_const(Deserialize, schemars::JsonSchema)]
pub struct LedgerRequest {
    /// 接入名（比如 `codex`、`claude-hooks`），记在事件目录（Application Support/CrossPet/events）的 `<name>.jsonl`；
    /// 只能是 1～24 个字母、数字、`-`、`_`，否则返回 400。
    name: CompactString,
    /// 事件名。
    ev: CompactString,
    /// 工具名，没有就是空字符串。
    tool: CompactString,
    /// 会话 id。不落盘原文，只记它哈希后的 8 位十六进制。
    sid: CompactString,
    /// 处理结果：`shown`（演了）、`dropped`（被丢掉）、`error`（出错）。
    result: CompactString,
    /// 补充说明：演了什么（比如 `deepseek happy`），或者被哪条规则丢掉（比如 `turn-finished`）。
    detail: CompactString,
    /// 事件带不带轮次 id（`turn_id`）。不传当作 `false`。
    #[serde(default)]
    turn: bool,
    /// 哪个客户端（比如 `claude-cli`、`codex`），不传或为 `null` 就不记这一项。
    #[schemars(schema_with = "nullable_string", optional)]
    client: Option<CompactString>,
}

#[derive_const(Deserialize, Serialize)]
pub struct LedgerEntry {
    t: u128,
    ev: CompactString,
    tool: CompactString,
    #[serde(deserialize_with = "de_fixed_ascii_str", serialize_with = "ser_fixed_ascii_str")]
    sid: [Char; 8],
    result: CompactString,
    detail: CompactString,
    turn: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    client: Option<CompactString>,
}

fn hash(sid: &[u8]) -> [Char; 8] {
    let mut p = SipHasher13::new();
    p.write(sid);
    let hash = p.finish().wrapping_cast::<u32>();
    core::array::from_fn(|i| hex_digit((hash >> (i * 4) & 0xF).wrapping_cast()))
}

pub fn main(req: LedgerRequest, now: SystemTime) -> JkmxJsonResponse {
    const LEDGER_KEEP: usize = 200;
    const LEDGER_MAX: usize = 240;

    if !check_id(&req.name, 24) {
        return JkmxJsonResponse::Response(StatusCode::BAD_REQUEST, BYTES_NULL);
    }

    let target = dir::gev(&req.name);

    let f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(target)?;
    f.lock()?;

    let ledger = LedgerEntry {
        t: get_millis(now),
        ev: req.ev,
        tool: req.tool,
        sid: hash(req.sid.as_bytes()),
        result: req.result,
        detail: req.detail,
        turn: req.turn,
        client: req.client,
    };
    let mut ls = Vec::with_capacity(LEDGER_MAX);
    {
        let rdr = BufReader::new(&f);
        let mut de = JDeserializer::from_reader(rdr);
        while let Ok(l) = LedgerEntry::deserialize(&mut de) {
            ls.push(l);
        }
    }
    if ls.len() <= LEDGER_MAX {
        (&f).seek(SeekFrom::End(0))?;
        serde_json::to_writer(BufWriter::new(&f), &ledger)?;
        let _ = (&f).write(b"\n")?;
    } else {
        (&f).rewind()?;
        {
            let wtr = BufWriter::new(&f);
            let mut ser = JSerializer::new(wtr);
            for entry in unsafe { ls.get_unchecked(ls.len() - LEDGER_KEEP..) } {
                entry.serialize(&mut ser)?;
                let _ = ser.as_inner().0.write(b"\n")?;
            }
            ledger.serialize(&mut ser)?;
            let _ = ser.as_inner().0.write(b"\n")?;
        }
        let pos = (&f).stream_position()?;
        f.set_len(pos)?;
    }

    JkmxJsonResponse::Response(StatusCode::OK, BYTES_NULL)
}

pub async fn http(Extension(now): Extension<SystemTime>, req: JsonReqult<LedgerRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || main(req?.0, now)).await?
}
