use core::ptr::copy_nonoverlapping;
use std::{
    io::{self, Read, Write},
    time::SystemTime,
};

use http::StatusCode;
use serde::Deserialize;

use crate::libs::{error::serialize_err, response::JkmxJsonResponse};

fn input() -> io::Result<Box<[u8]>> {
    #[cfg(feature = "build-std")]
    let mut stdin = io::stdin_raw();
    #[cfg(not(feature = "build-std"))]
    let mut stdin = io::stdin().lock();

    let mut b4 = [0u8; 4];
    stdin.read_exact(&mut b4)?;
    let n = u32::from_le_bytes(b4) as usize;
    let mut buf = Box::new_uninit_slice(n);
    let mut b = io::BorrowedBuf::<u8>::from(&mut *buf);
    stdin.read_buf_exact(b.unfilled())?;
    Ok(unsafe { buf.assume_init() })
}

fn output(prefix: &[u8], res: &[u8]) -> io::Result<()> {
    #[cfg(feature = "build-std")]
    let mut stdout = io::stdout_raw();
    #[cfg(not(feature = "build-std"))]
    let mut stdout = io::stdout().lock();

    let n = res.len() + prefix.len() + 1;
    stdout.write_all(n.wrapping_cast::<u32>().to_le_bytes().as_slice())?;
    stdout.write_all(prefix)?;
    stdout.write_all(res)?;
    let _ = stdout.write(b"}")?;
    Ok(())
}

#[derive_const(Deserialize)]
#[serde(tag = "type")]
enum Request {
    Write(super::write::WriteRequest),
    DeepseekUpdate(super::deepseek::DeepseekUpdateRequest),
    Ledger(super::ledger::LedgerRequest),
    SessionUpdate(super::session::SessionUpdateRequest),
    SessionDrop(super::session::SessionDropRequest),
    Model(super::model::ModelRequest),
    TurnGate(super::turn::TurnGateRequest),
    TurnTools(super::turn::TurnToolsRequest),
    Prev(super::prev::PrevRequest),
}

pub fn main_inner() -> JkmxJsonResponse {
    let now = SystemTime::now();
    let bytes = input()?;
    match serde_json::from_slice(&bytes)? {
        Request::Write(req) => super::write::main(req),
        Request::DeepseekUpdate(req) => super::deepseek::main(req, now),
        Request::Ledger(req) => super::ledger::main(req, now),
        Request::SessionUpdate(req) => super::session::update(req),
        Request::SessionDrop(req) => super::session::𝑑𝑟𝑜𝑝(req),
        Request::Model(req) => super::model::main(req, now),
        Request::TurnGate(req) => super::turn::gate(req, now),
        Request::TurnTools(req) => super::turn::tools(req, now),
        Request::Prev(req) => super::prev::main(req),
    }
}

pub fn main() {
    let mut buf = *b"{\"code\":\0\0\0,\"result\":";

    let (code, body, prefix) = match main_inner() {
        JkmxJsonResponse::Response(c, b) => (
            c, b,
            if c == StatusCode::OK {
                buf.as_mut_slice()
            } else {
                unsafe {
                    copy_nonoverlapping(b"error\":".as_ptr(), buf.as_mut_ptr().add(13), 7);
                    buf.get_unchecked_mut(..20)
                }
            },
        ),
        JkmxJsonResponse::Error(c, e) => unsafe {
            copy_nonoverlapping(b"error\":".as_ptr(), buf.as_mut_ptr().add(13), 7);
            (c, serialize_err(&*e).into(), buf.get_unchecked_mut(..20))
        },
    };

    unsafe {
        copy_nonoverlapping(code.as_str().as_ptr(), prefix.as_mut_ptr().add(8).cast(), 3);
    }

    if let Err(e) = output(prefix, &body) {
        tracing::error!(target: "chrome-native", "Failed to write output: {e}");
    }
}
