use core::io::Seek;
use std::{
    fs::{OpenOptions, read_dir},
    io::{BufReader, BufWriter},
    path::Path,
};

use compact_str::CompactString;
use hashbrown::HashMap;
use http::StatusCode;
use serde::{Deserialize, Serialize};

use crate::libs::{
    constants::BYTES_NULL, dir, request::JsonReqult, response::JkmxJsonResponse, validate::check_id,
};

#[derive(Debug)]
#[derive_const(Deserialize, Serialize)]
pub struct State {
    pose: CompactString,
    event: CompactString,
    tool: CompactString,
    ts: f64,
    #[serde(default)]
    client: CompactString,
}

#[derive_const(Deserialize)]
pub struct SessionUpdateRequest {
    who: CompactString,
    sid: CompactString,
    state: State,
    client: CompactString,
}

#[derive_const(Deserialize)]
pub struct SessionDropRequest {
    who: CompactString,
    sid: CompactString,
}

pub fn update(SessionUpdateRequest { who, sid, mut state, client }: SessionUpdateRequest) -> JkmxJsonResponse {
    const SESSION_KEEP: f64 = 600.;

    if !check_id(&who, 24) {
        return JkmxJsonResponse::Response(StatusCode::BAD_REQUEST, BYTES_NULL);
    }

    if state.client.is_empty() {
        state.client = client;
    }

    let lock_fn = dir::get(Path::new("sessions.lock"));
    let lock_f = OpenOptions::new().write(true).create(true).truncate(false).open(lock_fn)?;
    lock_f.lock()?;

    let target = dir::base_with::<"-sessions.json">(&who);

    let mut f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(target)?;
    f.lock()?;

    let mut sessions: HashMap<CompactString, State> = serde_json::from_reader(BufReader::new(&f)).unwrap_or_default();
    sessions.retain(|_, st| state.ts - st.ts <= SESSION_KEEP);
    let entry = sessions.entry(sid).insert(state);
    let sid = entry.key();
    let sid = CompactString::const_new(
        unsafe { &*core::ptr::from_raw_parts::<str>(sid.as_ptr(), sid.len()) }
    );

    f.rewind()?;
    serde_json::to_writer(BufWriter::new(&f), &sessions)?;

    let pos = f.stream_position()?;
    f.set_len(pos)?;
    drop(f);

    for f in read_dir(dir::base())? {
        #[cfg(feature = "build-std")]
        let mut s = {
            use std::os::unix::fs::DirEntryExt2;
            let mut f = f?;
            let p = core::ptr::from_mut(f.file_name_mut()).cast::<Box<[u8]>>();
            core::mem::take(unsafe { &mut *p }).into_vec()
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

    let mut f = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(target)?;
    f.lock()?;

    let mut sessions: HashMap<CompactString, State> = serde_json::from_reader(BufReader::new(&f)).unwrap_or_default();
    sessions.remove(&*sid);

    f.rewind()?;
    serde_json::to_writer(BufWriter::new(&f), &sessions)?;

    let pos = f.stream_position()?;
    f.set_len(pos)?;

    JkmxJsonResponse::Response(StatusCode::OK, BYTES_NULL)
}

pub async fn update_http(req: JsonReqult<SessionUpdateRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || -> JkmxJsonResponse { update(req?.0) }).await?
}

pub async fn drop_http(req: JsonReqult<SessionDropRequest>) -> JkmxJsonResponse {
    tokio::task::spawn_blocking(move || 𝑑𝑟𝑜𝑝(req?.0)).await?
}
