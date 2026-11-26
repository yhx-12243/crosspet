use core::mem;
use std::{
    fs::HomeDirs,
    os::darwin::fs::HomeDirsExt,
    path::{Path, PathBuf},
    sync::OnceLock,
};

struct Dirs {
    base: &'static Path,
    events: &'static Path,
}

static DIRS: OnceLock<Dirs> = OnceLock::new();

#[inline]
pub fn base() -> &'static Path {
    unsafe { DIRS.get_unchecked() }.base
}

#[inline]
pub fn events() -> &'static Path {
    unsafe { DIRS.get_unchecked() }.events
}

#[inline]
pub fn get(sub: &Path) -> PathBuf {
    base().join(sub)
}

#[inline]
pub fn base_with<const SUFFIX: &'static str>(who: &str) -> PathBuf {
    let mut p = base().to_path_buf();
    p.reserve(who.len() + SUFFIX.len());
    p.push(who);
    p.as_mut_os_string().push(SUFFIX);
    p
}

#[inline]
pub fn gev(name: &str) -> PathBuf {
    let mut p = events().to_path_buf();
    p.reserve(name.len() + 6);
    p.push(name);
    p.as_mut_os_string().push(".jsonl");
    p
}

#[inline]
pub fn is_reserved_file_name(path: &Path) -> bool {
    const RESERVED_NAMES: [&[u8]; 2] = [b"relay.sock", b"sessions.lock"];
    RESERVED_NAMES.contains(&path.as_os_str().as_encoded_bytes())
}

pub fn init(base: &Path) {
    let state = HomeDirs::sysdir().unwrap();
    #[cfg(feature = "build-std")]
    let mut events = state.data.unwrap();
    #[cfg(not(feature = "build-std"))]
    let mut events = state.data_home().unwrap().to_path_buf();
    events.push("CrossPet/events/");

    let dirs = Dirs {
        base: unsafe { mem::transmute::<&Path, &'static Path>(base) },
        events: events.leak(),
    };

    DIRS.get_or_init(|| dirs);
}
