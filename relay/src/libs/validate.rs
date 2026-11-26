pub const fn check_id_u8(ch: u8) -> bool {
    matches!(ch, b'-' | b'0'..=b'9' | b'A'..=b'Z' | b'_' | b'a'..=b'z')
}

pub fn check_id_bytes(id: &[u8], n: usize) -> bool {
    !id.is_empty() && id.len() <= n && id.iter().all(|&b| check_id_u8(b))
}

#[inline(always)]
pub fn check_id(id: &str, n: usize) -> bool {
    check_id_bytes(id.as_bytes(), n)
}
