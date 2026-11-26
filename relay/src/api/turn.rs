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
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::libs::{
    constants::{BYTES_NULL, BYTES_ZERO},
    dir,
    request::JsonReqult,
    response::JkmxJsonResponse,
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

#[derive_const(Deserialize)]
pub struct Event {
    agent_id: Option<CompactString>,
    parent_turn_id: Option<CompactString>,
    root_turn_id: Option<CompactString>,
    source: Option<CompactString>,
    trigger: Option<CompactString>,
}

#[derive_const(Deserialize)]
pub struct TurnGateRequest {
    owner: CompactString,
    sid: CompactString,
    tid: CompactString,
    name: CompactString,
    child: bool,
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
    let mut f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(target)?;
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
        let explicit_parent = req.event.parent_turn_id.as_deref().or(req.event.agent_id.as_deref());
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
            let event_source = req.event.source.as_deref();
            let metadata = *req.name == *"SessionStart" && event_source.is_some_and(|s| s.eq_ignore_ascii_case("compact") || s.eq_ignore_ascii_case("resume"));
            let mut finished_queue = None;
            if *req.tid != *rec.turn && !metadata {
                let turn = replace(&mut rec.turn, req.tid.clone());
                if !finished.contains(&rec.turn) {
                    finished_queue = Some(turn);
                }
                rec.done = false;
            }
            let is_post_compact = *req.name == *"PostCompact" || req.event.trigger.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("manual"));
            let ends = TURN_END.contains(&&*req.name) || is_post_compact;
            if ends {
                rec.done = true;
                if let Some(turn) = finished_queue {
                    finished.push(turn);
                }
                finished.push(req.tid.clone());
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
    turns.retain(|_, turn| ts - turn.ts <= TURN_KEEP);

    f.rewind()?;
    serde_json::to_writer(BufWriter::new(&f), &turns)?;

    let pos = f.stream_position()?;
    f.set_len(pos)?;

    JkmxJsonResponse::Response(StatusCode::OK, res.into())
}

#[derive_const(Deserialize, Serialize)]
struct Tool(u128, u64);

#[derive_const(Deserialize)]
pub struct TurnToolsRequest {
    host: CompactString,
    turn_key: (CompactString, CompactString),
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
    let mut f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(target)?;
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

    f.rewind()?;
    if tools.len() <= TOOL_MAX {
        serde_json::to_writer(BufWriter::new(&f), &tools)?;
    } else {
        let mut tools = tools.into_iter().collect::<Vec<_>>();
        tools.partial_sort_unstable_by(..TOOL_KEEP, |(_, Tool(a, _)), (_, Tool(b, _))| b.cmp(a));
        let tools = SliceMap::from_slice(unsafe { tools.get_unchecked(..TOOL_KEEP) });
        serde_json::to_writer(BufWriter::new(&f), tools)?;
    }

    let pos = f.stream_position()?;
    f.set_len(pos)?;

    JkmxJsonResponse::Response(StatusCode::OK, res)
}

pub async fn gate_http(Extension(now): Extension<SystemTime>, req: JsonReqult<TurnGateRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || gate(req?.0, now)).await?
}

pub async fn tools_http(Extension(now): Extension<SystemTime>, req: JsonReqult<TurnToolsRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || tools(req?.0, now)).await?
}
