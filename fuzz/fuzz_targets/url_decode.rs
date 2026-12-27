#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(input) = std::str::from_utf8(data) {
        let _ = yav_core::url_util::percent_decode(input);
        if let Some(safe) = yav_core::escape_url(input) {
            assert!(!safe.to_ascii_lowercase().starts_with("javascript:"));
        }
    }
});
