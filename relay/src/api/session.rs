use core::io::Seek;
use std::{
    fs::{File, OpenOptions, read_dir},
    io::{BufReader, BufWriter},
    path::Path,
};

use compact_str::CompactString;
use hashbrown::{HashMap, hash_map::Entry};
use http::StatusCode;
use rmcp::schemars;
use serde::{Deserialize, Serialize};

use crate::libs::{
    constants::BYTES_NULL, dir, request::JsonReqult, response::JkmxJsonResponse, validate::check_id,
};

#[derive(Debug)]
#[derive_const(Deserialize, Serialize, schemars::JsonSchema)]
struct Phase {
    /// 压缩或子任务的开始、结束事件。
    event: CompactString,
    ts: f64,
    /// 同一张卡片可能跨轮次，保留事件发生时的轮次。
    #[serde(skip_serializing_if = "Option::is_none")]
    turn: Option<CompactString>,
}

#[derive(Debug)]
#[derive_const(Deserialize, Serialize, schemars::JsonSchema)]
pub struct State {
    /// 这个会话现在的姿态，比如 `thinking`、`running`、`happy`（取值见 `crosspet-hook.py`）。
    pose: CompactString,
    /// 触发这个姿态的事件名，比如 `PreToolUse`、`Stop`。
    event: CompactString,
    /// 正在用的工具名（小写），没有就是空字符串。
    #[serde(default)]
    tool: CompactString,
    /// 写入时间，Unix 秒（带小数）。也用来清掉 10 分钟（600 秒）没动静的会话。
    ts: f64,
    /// 异步选择框弹出的原始时间（Unix 秒）。同一轮后续更新没传时，保留到弹出后 5 秒。
    #[serde(rename = "asyncAskTs", skip_serializing_if = "Option::is_none")]
    async_ask_ts: Option<f64>,
    /// 哪个客户端（比如 `claude-cli`、`claude-desktop`、`codex`），多桌宠时按它分给对应的那只。
    /// 不传或为空时用外层的 `client`。
    #[serde(default)]
    client: CompactString,
    /// 接入来源。插件用它把会话卡与主状态配对。
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<CompactString>,
    #[serde(skip_serializing_if = "Option::is_none")]
    turn: Option<CompactString>,
    /// 子任务仍在工作时，不能据此判断主对话压缩结束。
    #[serde(skip_serializing_if = "Option::is_none")]
    child: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    recent: Vec<Phase>,
}

impl State {
    fn carry_async_ask(&mut self, previous: &Self) {
        const TURN_BOUNDARIES: [&str; 4] =
            ["Stop", "AfterAgent", "UserPromptSubmit", "BeforeAgent"];

        // 异步工具弹框就返回，桌宠轮询前可能已换了工具。只捎带原时间供提示音去重，不延长举牌动作。
        if self.async_ask_ts.is_none() && !TURN_BOUNDARIES.contains(&&*self.event) {
            self.async_ask_ts = previous
                .async_ask_ts
                .filter(|&asked| (0.0..5.0).contains(&(self.ts - asked)));
        }
    }

    fn trim_recent(&mut self, now: f64) {
        // 一次轮询之间可能有多个并行回调，按各自的发生时间保留最近 5 秒，最多 32 条。
        self.recent.retain(|r| now - r.ts < 5.);
        self.recent.sort_by(|a, b| a.ts.total_cmp(&b.ts));
        self.recent.drain(..self.recent.len().saturating_sub(32));
    }

    fn merge(&mut self, previous: Option<&mut Self>) {
        const COMPRESS_SUBAGENT: [&str; 4] =
            ["PreCompact", "PostCompact", "SubagentStart", "SubagentStop"];
        // Cursor 和 DeepSeek 直接用事件名，钩子和 mod 还会在 Stop 里捎带手动压缩的 PostCompact。
        if self.recent.is_empty() && COMPRESS_SUBAGENT.contains(&&*self.event) {
            self.recent.push(Phase {
                event: self.event.clone(), ts: self.ts, turn: self.turn.clone(),
            });
        }
        if let Some(old) = previous && self.client == old.client && self.source == old.source {
            self.carry_async_ask(old);
            self.recent.append(&mut old.recent);
        }
        self.trim_recent(self.ts);
    }
}

#[derive_const(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Change {
    /// 更新会话状态，短暂保留之前的 asyncAskTs 和 recent。
    State(State),
    /// 只往已有会话卡追加事件，不改主对话的姿态或活动时间。
    Phase(Phase),
}

#[derive_const(Deserialize, schemars::JsonSchema)]
pub struct SessionUpdateRequest {
    /// 角色 id（按模型换过之后的，比如 `deepseek`），写进 `<who>-sessions.json`；只能是 1～24 个字母、数字、`-`、`_`，否则返回 400。
    who: CompactString,
    /// 会话 id。
    sid: CompactString,
    #[serde(flatten)]
    change: Change,
    /// 哪个客户端；`state.client` 为空时补进去。
    client: CompactString,
}

#[derive_const(Deserialize, schemars::JsonSchema)]
pub struct SessionDropRequest {
    /// 角色 id，从 `<who>-sessions.json` 里删；只能是 1～24 个字母、数字、`-`、`_`，否则返回 400。
    who: CompactString,
    /// 要删的会话 id，不存在也算成功。
    sid: CompactString,
}

// 结束一条对话后，Cursor 仍要演另一条正在工作的对话，姿态和轮次必须来自同一张卡。
pub(super) fn active(who: &str, client: &str) -> JkmxJsonResponse {
    let f = match File::open(dir::base_with::<"-sessions.json">(who)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return JkmxJsonResponse::Response(StatusCode::OK, BYTES_NULL);
        }
        file => file?,
    };
    f.lock_shared()?;
    let cards: HashMap<CompactString, State> = serde_json::from_reader(BufReader::new(&f))?;
    let active = cards.iter()
        .filter(|(_, s)| s.client == client
            && !matches!(s.pose.as_str(), "idle" | "happy" | "proud" | "oops" | "surprised" | "sleeping"))
        .max_by(|(_, a), (_, b)| a.ts.total_cmp(&b.ts));
    JkmxJsonResponse::Response(StatusCode::OK, serde_json::to_vec(&active)?.into())
}

pub fn update(SessionUpdateRequest { who, sid, change, client }: SessionUpdateRequest) -> JkmxJsonResponse {
    const SESSION_KEEP: f64 = 600.;

    if !check_id(&who, 24) {
        return JkmxJsonResponse::Response(StatusCode::BAD_REQUEST, BYTES_NULL);
    }

    let lock_fn = dir::get(Path::new("sessions.lock"));
    let lock_f = OpenOptions::new().write(true).create(true).truncate(false).open(lock_fn)?;
    lock_f.lock()?;

    let target = dir::base_with::<"-sessions.json">(&who);

    let f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(target)?;
    f.lock()?;

    let mut sessions: HashMap<CompactString, State> = serde_json::from_reader(BufReader::new(&f)).unwrap_or_default();
    let (phase_only, sid) = match change {
        Change::State(mut state) => {
            if state.client.is_empty() {
                state.client = client;
            }
            sessions.retain(|_, st| state.ts - st.ts <= SESSION_KEEP);
            let entry = sessions.entry(sid);
            let entry = match entry {
                Entry::Occupied(mut previous) => {
                    let prev = previous.get_mut();
                    state.merge(Some(prev));
                    *prev = state;
                    previous
                }
                Entry::Vacant(vacant) => {
                    state.merge(None);
                    vacant.insert_entry(state)
                }
            };
            (false, core::ptr::from_ref(&**entry.key()))
        }
        Change::Phase(phase) => {
            let Some(card) = sessions.get_mut(&sid) else {
                return JkmxJsonResponse::Response(StatusCode::OK, BYTES_NULL);
            };
            if card.client != client || phase.ts - card.ts > SESSION_KEEP {
                return JkmxJsonResponse::Response(StatusCode::OK, BYTES_NULL);
            }
            let now = phase.ts.max(card.ts);
            card.recent.push(phase);
            card.trim_recent(now);
            (true, core::ptr::from_ref(&*sid))
        }
    };
    let sid = CompactString::const_new(unsafe { &*sid });

    (&f).rewind()?;
    serde_json::to_writer(BufWriter::new(&f), &sessions)?;

    let pos = (&f).stream_position()?;
    f.set_len(pos)?;
    drop(f);

    // 后台子任务可能在换模型后才结束，不能据此把新角色的卡片删掉。
    if phase_only {
        return JkmxJsonResponse::Response(StatusCode::OK, BYTES_NULL);
    }

    for f in read_dir(dir::base())? {
        #[cfg(feature = "build-std")]
        let mut s = {
            use core::{mem::replace, ptr};
            use std::os::unix::fs::DirEntryExt2;
            let mut f = f?;
            let p = ptr::from_mut(f.file_name_mut()).cast::<Box<[u8]>>();
            let p = unsafe { &mut *p };
            let e = ptr::slice_from_raw_parts_mut(unsafe { p.as_mut_ptr().add(p.len() - 1) }, 0);
            let mut v = replace(p, unsafe { Box::from_raw(e) }).into_vec();
            v.pop();
            v
        };
        #[cfg(not(feature = "build-std"))]
        let mut s = f?.file_name().into_encoded_bytes();
        let Some(n) = s.len().checked_sub(14) else { continue };
        if *unsafe { s.get_unchecked(n..) } == *b"-sessions.json" {
            unsafe { s.set_len(n) };
            if *s != *who.as_bytes() {
                let who = CompactString::from(unsafe { String::from_utf8_unchecked(s) });
                let res = 𝑑𝑟𝑜𝑝(SessionDropRequest { who, sid: sid.clone() });
                match res {
                    JkmxJsonResponse::Response(StatusCode::OK, _) => (),
                    r => return r,
                }
            }
        }
    }

    JkmxJsonResponse::Response(StatusCode::OK, BYTES_NULL)
}

pub fn 𝑑𝑟𝑜𝑝(SessionDropRequest { who, sid }: SessionDropRequest) -> JkmxJsonResponse {
    if !check_id(&who, 24) {
        return JkmxJsonResponse::Response(StatusCode::BAD_REQUEST, BYTES_NULL);
    }

    let target = dir::base_with::<"-sessions.json">(&who);

    let f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(target)?;
    f.lock()?;

    let mut sessions: HashMap<CompactString, State> = serde_json::from_reader(BufReader::new(&f)).unwrap_or_default();
    sessions.remove(&*sid);

    (&f).rewind()?;
    serde_json::to_writer(BufWriter::new(&f), &sessions)?;

    let pos = (&f).stream_position()?;
    f.set_len(pos)?;

    JkmxJsonResponse::Response(StatusCode::OK, BYTES_NULL)
}

pub async fn update_http(req: JsonReqult<SessionUpdateRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || -> JkmxJsonResponse { update(req?.0) }).await?
}

pub async fn drop_http(req: JsonReqult<SessionDropRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || 𝑑𝑟𝑜𝑝(req?.0)).await?
}
