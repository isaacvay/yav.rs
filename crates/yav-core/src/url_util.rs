//! Shared, audited URL percent-encoding and percent-decoding utilities.
//!
//! Consolidates the duplicate `percent_decode` helpers previously spread across
//! `yav-router`, `yav-server`, and `yav-cli` into a single tested source of truth.

use std::fmt::Write;

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Strictly percent-decode a URL component or path.
///
/// Unlike lossy decoding, returns `None` on malformed `%XX` escapes or invalid UTF-8.
/// `+` is preserved literally (use [`percent_decode`] for `application/x-www-form-urlencoded` queries).
#[must_use]
pub fn percent_decode_strict(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Lossy percent-decoding converting `%XX` sequences to bytes and `+` to space.
///
/// Invalid escape sequences are preserved verbatim.
#[must_use]
pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                if i + 2 < bytes.len() {
                    if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                        out.push((hi << 4) | lo);
                        i += 3;
                        continue;
                    }
                }
                out.push(b'%');
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Decode a percent-encoded URL path segment.
///
/// Preserves literal `+` (not converted to space) and refuses to decode encoded
/// path separators `%2F` (`/`) and `%5C` (`\`) or NUL (`%00`) to prevent directory traversal.
#[must_use]
pub fn percent_decode_path_segment(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                let decoded = (hi << 4) | lo;
                if decoded == b'/' || decoded == b'\\' || decoded == 0 {
                    out.extend_from_slice(&bytes[i..i + 3]);
                } else {
                    out.push(decoded);
                }
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Percent-decode keeping literal `+` and preserving stray invalid `%` sequences verbatim.
/// Returns `None` if decoded bytes are not valid UTF-8.
#[must_use]
pub fn percent_decode_literal_plus_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

/// Lossy variant of [`percent_decode_literal_plus_utf8`] that replaces invalid UTF-8 sequences.
#[must_use]
pub fn percent_decode_literal_plus_lossy(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Percent-decode a URL path rejecting invalid UTF-8 and control characters (including NUL).
#[must_use]
pub fn decode_url_path_safe(path: &str) -> Option<String> {
    let decoded = percent_decode_literal_plus_utf8(path)?;
    if decoded.chars().any(char::is_control) {
        return None;
    }
    Some(decoded)
}

/// Percent-encode a URL path segment using RFC 3986 unreserved and sub-delim characters.
/// When `allow_slash` is `true`, `/` is preserved for catch-all routes.
#[must_use]
pub fn percent_encode(input: &str, allow_slash: bool) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'.'
                    | b'_'
                    | b'~'
                    | b'!'
                    | b'$'
                    | b'&'
                    | b'\''
                    | b'('
                    | b')'
                    | b'*'
                    | b'+'
                    | b','
                    | b';'
                    | b'='
            )
            || (allow_slash && b == b'/')
        {
            out.push(b as char);
        } else {
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_percent_decode_variants() {
        assert_eq!(percent_decode("hello%20world+ok"), "hello world ok");
        assert_eq!(percent_decode("bad%ZZ"), "bad%ZZ");
        assert_eq!(
            percent_decode_strict("hello%20world+ok").as_deref(),
            Some("hello world+ok")
        );
        assert_eq!(percent_decode_strict("bad%2"), None);
        assert_eq!(percent_decode_strict("bad%ZZ"), None);
        assert_eq!(
            percent_decode_path_segment("a%2Fb%5Cc%00+d"),
            "a%2Fb%5Cc%00+d"
        );
        assert_eq!(
            decode_url_path_safe("/ok%20path").as_deref(),
            Some("/ok path")
        );
        assert_eq!(decode_url_path_safe("/bad%00path"), None);
        assert_eq!(percent_encode("a b/c", false), "a%20b%2Fc");
        assert_eq!(percent_encode("a b/c", true), "a%20b/c");
    }
}
