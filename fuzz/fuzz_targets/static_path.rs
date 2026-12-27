#![no_main]

use libfuzzer_sys::fuzz_target;
use std::path::Path;

fuzz_target!(|data: &[u8]| {
    if let Ok(input) = std::str::from_utf8(data) {
        let _ = yav_server::static_files::resolve_static_path(Path::new("public"), input);
        let _ = yav_server::static_files::parse_range_header(input, 4096);
    }
});
