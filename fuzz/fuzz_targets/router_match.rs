#![no_main]

use libfuzzer_sys::fuzz_target;
use std::sync::OnceLock;
use yav_router::{Route, RouteTable};

static TABLE: OnceLock<RouteTable> = OnceLock::new();

fuzz_target!(|data: &[u8]| {
    let table = TABLE.get_or_init(|| {
        let mut t = RouteTable::new();
        t.add(Route::get("/", "index"));
        t.add(Route::get("/users/:id", "user"));
        t.add(Route::get("/docs/*slug", "docs"));
        t.add(Route::get("/shop/:cat", "shop"));
        t
    });
    if let Ok(path) = std::str::from_utf8(data) {
        let _ = table.resolve("GET", path);
    }
});
