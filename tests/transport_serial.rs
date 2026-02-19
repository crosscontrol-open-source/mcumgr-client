// Copyright © 2023-2024 Vouch.io LLC

use mcumgr_client::{SerialSpecs, next_seq_id};
use std::collections::HashSet;

#[test]
fn test_next_seq_id() {
    let mut ids = HashSet::new();
    let initial_id = next_seq_id();
    ids.insert(initial_id);

    for _ in 0..std::u8::MAX {
        let id = next_seq_id();
        assert!(ids.insert(id), "Duplicate ID: {}", id);
    }

    // Check wrapping behavior
    let wrapped_id = next_seq_id();
    assert_eq!(
        wrapped_id, initial_id,
        "Wrapped ID does not match initial ID"
    );
}

#[test]
fn test_serial_specs_from_args() {
    let specs = SerialSpecs::from_args(
        "/dev/ttyUSB0".to_string(),
        60,
        200,
        4,
        128,
        512,
        115200,
    );
    
    assert_eq!(specs.device, "/dev/ttyUSB0");
    assert_eq!(specs.initial_timeout_s, 60);
    assert_eq!(specs.subsequent_timeout_ms, 200);
    assert_eq!(specs.nb_retry, 4);
    assert_eq!(specs.linelength, 128);
    assert_eq!(specs.mtu, 512);
    assert_eq!(specs.baudrate, 115200);
}
