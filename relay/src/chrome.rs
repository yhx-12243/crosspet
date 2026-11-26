use core::ptr::copy_nonoverlapping;
use std::{
    io::{self, Read, Write},
    time::SystemTime,
};

use serde::Deserialize;

use crate::{
    api,
    libs::{error::serialize_err, response::JkmxJsonResponse},
};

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
    Write(api::write::WriteRequest),
    Ledger(api::ledger::LedgerRequest),
    SessionUpdate(api::session::SessionUpdateRequest),
    SessionDrop(api::session::SessionDropRequest),
    Model(api::model::ModelRequest),
    TurnGate(api::turn::TurnGateRequest),
    TurnTools(api::turn::TurnToolsRequest),
}

pub fn main_inner() -> JkmxJsonResponse {
    let now = SystemTime::now();
    let bytes = input()?;
    match serde_json::from_slice(&bytes)? {
        Request::Write(req) => api::write::main(req),
        Request::Ledger(req) => api::ledger::main(req, now),
        Request::SessionUpdate(req) => api::session::update(req),
        Request::SessionDrop(req) => api::session::𝑑𝑟𝑜𝑝(req),
        Request::Model(req) => api::model::main(req, now),
        Request::TurnGate(req) => api::turn::gate(req, now),
        Request::TurnTools(req) => api::turn::tools(req, now),
    }
}

pub fn main() {
    let mut buf = *b"{\"code\":\0\0\0,\"result\":";

    let (code, body, prefix) = match main_inner() {
        JkmxJsonResponse::Response(c, b) => (c, b, buf.as_mut_slice()),
        JkmxJsonResponse::Error(c, e) => unsafe {
            copy_nonoverlapping(b"error\":".as_ptr(), buf.as_mut_ptr().add(13), 7);
            (c, serialize_err(&*e).into(), buf.get_unchecked_mut(..20))
        }
    };

    unsafe {
        copy_nonoverlapping(
            code.as_str().as_ptr(),
            prefix.as_mut_ptr().add(8).cast(),
            3,
        );
    }

    if let Err(e) = output(prefix, &body) {
        tracing::error!(target: "chrome-native", "Failed to write output: {e}");
    }
}
