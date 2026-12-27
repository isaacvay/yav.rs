#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(input) = std::str::from_utf8(data) {
        let strict = yav_core::sanitize_html_strict(input);
        assert!(!strict.to_ascii_lowercase().contains("<script"));

        let html5 = yav_build::sanitize_html5(input);
        assert!(!html5.to_ascii_lowercase().contains("<script"));
    }
});
