#![no_main]

use libfuzzer_sys::fuzz_target;
use tuna_system_core::OsRelease;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let os_release = OsRelease::parse(text);
        let _ = os_release.display_name();
        let _ = os_release.display_version();
    }
});
