#![no_main]

use libfuzzer_sys::fuzz_target;
use tuna_system_core::{BootcHost, SystemState};

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data)
        && let Ok(host) = BootcHost::parse(text)
    {
        let _ = SystemState::from_host(&host);
    }
});
