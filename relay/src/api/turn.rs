use core::{
    hash::{Hash, Hasher, SipHasher13},
    io::Seek,
    mem::replace,
    ptr,
};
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
use smallvec::SmallVec;

use crate::libs::{
    constants::{BYTES_NULL, BYTES_ZERO},
    dir,
    request::JsonReqult,
    response::JkmxJsonResponse,
    schemars::nullable_string,
    serde::{SliceMap, WithJson},
    util::get_millis,
    validate::check_id,
};

#[derive(Default)]
#[derive_const(Deserialize, Serialize)]
pub struct Turn {
    #[allow(clippy::struct_field_names)]
    turn: CompactString,
    done: bool,
    finished: SmallVec<[CompactString; 4]>,
    children: Option<HashMap<u64, Self>>,
    ts: u128,
}

#[derive_const(Deserialize, schemars::JsonSchema)]
pub struct Event {
    /// 子任务（子 agent）的 id，事件里的 `agent_id`。和 `tid` 一起区分同一会话里的不同子任务；主对话的事件没有。
    #[schemars(schema_with = "nullable_string", optional)]
    agent_id: Option<CompactString>,
    /// 子任务所属的主轮次，事件里的 `parent_turn_id`。给了、但不是这个会话当前的主轮次，子任务的事件就不演。
    #[schemars(schema_with = "nullable_string", optional)]
    parent_turn_id: Option<CompactString>,
    /// 子任务所属的最顶层主轮次，事件里的 `root_turn_id`（嵌套子任务时和 `parent_turn_id` 不同）。
    /// 没给 `parent_turn_id` 时用它当作子任务所属的主轮次。
    #[schemars(schema_with = "nullable_string", optional)]
    root_turn_id: Option<CompactString>,
    /// `SessionStart` 的来源，事件里的 `source`。`compact` / `resume`（不区分大小写）表示压缩上下文或恢复会话，
    /// 不算新的一轮，不会让当前主轮次结束。
    #[schemars(schema_with = "nullable_string", optional)]
    source: Option<CompactString>,
    /// 压缩上下文是怎么触发的，事件里的 `trigger`。`PostCompact` 带 `manual`（不区分大小写，手动 `/compact`）时这一轮就此结束，
    /// 后面不会再有 `Stop`；自动压缩发生在一轮中间，不结束。
    #[schemars(schema_with = "nullable_string", optional)]
    trigger: Option<CompactString>,
}

#[derive_const(Deserialize, schemars::JsonSchema)]
pub struct TurnGateRequest {
    /// 宿主名（钩子的第一个参数，比如 `gpt`），不是按模型换过之后的角色。账本记在 `<owner>-turns.json`；
    /// 只能是 1～24 个字母、数字、`-`、`_`，否则返回 400。
    owner: CompactString,
    /// 会话 id（事件里的 `session_id`），每个会话一份账本。
    sid: CompactString,
    /// 轮次 id（事件里的 `turn_id`）。子任务的事件是子任务自己的轮次 id。
    tid: CompactString,
    /// 事件名（`hook_event_name`），比如 `UserPromptSubmit`、`PreToolUse`、`Stop`。
    /// `Stop`、`StopFailure`、`StopCancelled`、`Interrupt`、`SessionEnd` 表示这一轮（或这个子任务）结束；子任务另外认 `SubagentStop`。
    name: CompactString,
    /// 是不是子任务的事件（钩子按事件里有没有 `agent_id` 判断）。
    child: bool,
    /// 原始事件里和判断有关的几个字段，其余字段忽略。
    event: Event,
}

fn hash_child(agent_id: Option<&str>, tid: &str) -> u64 {
    let mut p = SipHasher13::new();
    agent_id.hash(&mut p);
    p.write_str(tid);
    p.finish()
}

pub fn gate(req: TurnGateRequest, now: SystemTime) -> JkmxJsonResponse {
    const TURN_KEEP: u128 = 86_400_000;
    const TURN_END: [&str; 5] = ["Stop", "StopFailure", "StopCancelled", "Interrupt", "SessionEnd"];
    const FINISHED_KEEP: usize = 128;
    const FINISHED_MAX: usize = 160;

    if !check_id(&req.owner, 24) {
        return JkmxJsonResponse::Response(StatusCode::BAD_REQUEST, BYTES_NULL);
    }

    let target = dir::base_with::<"-turns.json">(&req.owner);
    let f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(target)?;
    f.lock()?;

    let mut turns: HashMap<CompactString, Turn> = serde_json::from_reader(BufReader::new(&f)).unwrap_or_default();
    let ts = get_millis(now);

    let entry = turns.entry(req.sid);
    let rec = entry.or_default();
    let mut allow = false;

    if req.child {
        let key = hash_child(req.event.agent_id.as_deref(), &req.tid);
        let children = rec.children.get_or_insert_default();
        let binding = children.entry(key).or_default();
        let explicit_parent = req.event.parent_turn_id.as_deref().or(req.event.root_turn_id.as_deref());
        let parent = if binding.turn.is_empty() {
            if let Some(p) = explicit_parent {
                p
            } else {
                &*rec.turn
            }
        } else {
            &*binding.turn
        };
        if let Some(p) = explicit_parent && *p != *rec.turn {}
        else {
            allow = !rec.done && !binding.done && *parent == *rec.turn;
        }
        binding.turn = CompactString::new(parent);
        if TURN_END.contains(&&*req.name) || *req.name == *"SubagentStop" {
            binding.done = true;
        }
    } else {
        let finished = &mut rec.finished;
        if !finished.contains(&req.tid) {
            allow = true;
            let event_source = req.event.source.as_deref();
            let metadata = *req.name == *"SessionStart" && event_source.is_some_and(|s| s.eq_ignore_ascii_case("compact") || s.eq_ignore_ascii_case("resume"));
            let mut finished_queue = None;
            if *req.tid != *rec.turn && !metadata {
                let turn = replace(&mut rec.turn, req.tid.clone());
                if !turn.is_empty() && !finished.contains(&turn) {
                    finished_queue = Some(turn);
                }
                rec.done = false;
            }
            let is_post_compact = *req.name == *"PostCompact" && req.event.trigger.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("manual"));
            let ends = TURN_END.contains(&&*req.name) || is_post_compact;
            if ends {
                rec.done = true;
                finished_queue = Some(req.tid.clone());
            }
            if let Some(turn) = finished_queue {
                finished.push(turn);
            }
            if finished.len() > FINISHED_MAX {
                let offset = finished.len() - FINISHED_KEEP;
                unsafe {
                    ptr::drop_in_place(finished.get_unchecked_mut(..offset));
                    ptr::copy(finished.as_ptr().add(offset), finished.as_mut_ptr(), FINISHED_KEEP);
                    finished.set_len(FINISHED_KEEP);
                }
            }
        }
    }

    let turn = if rec.turn.is_empty() {
        &*req.tid
    } else {
        &*rec.turn
    };
    let res = format!("[{allow},{}]", WithJson(turn));

    rec.ts = ts;
    turns.retain(|_, turn| ts <= turn.ts + TURN_KEEP);

    (&f).rewind()?;
    serde_json::to_writer(BufWriter::new(&f), &turns)?;

    let pos = (&f).stream_position()?;
    f.set_len(pos)?;

    JkmxJsonResponse::Response(StatusCode::OK, res.into())
}

#[derive_const(Deserialize, Serialize)]
struct Tool(u128, u64);

#[derive_const(Deserialize, schemars::JsonSchema)]
pub struct TurnToolsRequest {
    /// 宿主名（钩子的第一个参数），计数记在 `<host>-turn-tools.json`；只能是 1～24 个字母、数字、`-`、`_`，否则返回 400。
    host: CompactString,
    /// `[会话 id, 主轮次 id]`，主轮次 id 用 `turn_gate` 返回的那个（子任务的工具算进它所属的主轮次）。
    /// 没有轮次 id 的宿主传空字符串，同一个会话共用一份计数。
    turn_key: (CompactString, CompactString),
    /// `true`：把这一轮的计数清零（发消息、一轮结束时）；`false`：加一（每次用工具）。不管哪种，都返回改之前的计数。
    reset: bool,
}

fn hash(turn_sid: &str, effective_turn: &str) -> u64 {
    let mut p = SipHasher13::new();
    p.write_str(turn_sid);
    p.write_str(effective_turn);
    p.finish()
}

pub fn tools(req: TurnToolsRequest, now: SystemTime) -> JkmxJsonResponse {
    const TOOL_KEEP: usize = 256;
    const TOOL_MAX: usize = 320;

    let turn_key = hash(&req.turn_key.0, &req.turn_key.1);

    if !check_id(&req.host, 24) {
        return JkmxJsonResponse::Response(StatusCode::BAD_REQUEST, BYTES_NULL);
    }

    let target = dir::base_with::<"-turn-tools.json">(&req.host);
    let f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(target)?;
    f.lock()?;

    let mut tools: HashMap<u64, Tool> = serde_json::from_reader(BufReader::new(&f)).unwrap_or_default();
    let mut res = BYTES_ZERO;
    let mut res_n = 0;

    let entry = tools.entry(turn_key);
    if let Entry::Occupied(ref entry) = entry {
        res_n = entry.get().1;
        res = res_n.to_string().into();
    }

    entry.insert(Tool(get_millis(now), if req.reset { 0 } else { res_n + 1 }));

    (&f).rewind()?;
    if tools.len() <= TOOL_MAX {
        serde_json::to_writer(BufWriter::new(&f), &tools)?;
    } else {
        let mut tools = tools.into_iter().collect::<Vec<_>>();
        tools.partial_sort_unstable_by(..TOOL_KEEP, |(_, Tool(a, _)), (_, Tool(b, _))| b.cmp(a));
        let tools = SliceMap::from_slice(unsafe { tools.get_unchecked(..TOOL_KEEP) });
        serde_json::to_writer(BufWriter::new(&f), tools)?;
    }

    let pos = (&f).stream_position()?;
    f.set_len(pos)?;

    JkmxJsonResponse::Response(StatusCode::OK, res)
}

pub async fn gate_http(Extension(now): Extension<SystemTime>, req: JsonReqult<TurnGateRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || gate(req?.0, now)).await?
}

pub async fn tools_http(Extension(now): Extension<SystemTime>, req: JsonReqult<TurnToolsRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || tools(req?.0, now)).await?
}
