// Copyright © 2024 CrossControl AB
// SPDX-License-Identifier: Apache-2.0

use mcumgr_client::I2CSpecs;

#[test]
fn test_i2c_specs_from_args_with_empty_device() {
    let specs = I2CSpecs::from_args(
        String::new(),
        0x60,
        60,
        200,
        4,
        128,
        512,
    );
    
    assert_eq!(specs.device, "/dev/i2c-1");
    assert_eq!(specs.address, 0x60);
    assert_eq!(specs.initial_timeout_s, 60);
    assert_eq!(specs.subsequent_timeout_ms, 200);
    assert_eq!(specs.nb_retry, 4);
    assert_eq!(specs.linelength, 128);
    assert_eq!(specs.mtu, 512);
}

#[test]
fn test_i2c_specs_from_args_with_device() {
    let specs = I2CSpecs::from_args(
        "/dev/i2c-0".to_string(),
        0x50,
        30,
        100,
        2,
        64,
        256,
    );
    
    assert_eq!(specs.device, "/dev/i2c-0");
    assert_eq!(specs.address, 0x50);
}

#[test]
fn test_i2c_specs_default() {
    let specs = I2CSpecs::default();
    
    assert_eq!(specs.device, "/dev/i2c-1");
    assert_eq!(specs.address, 0x60);
    assert_eq!(specs.initial_timeout_s, 60);
    assert_eq!(specs.subsequent_timeout_ms, 200);
    assert_eq!(specs.nb_retry, 4);
    assert_eq!(specs.linelength, 128);
    assert_eq!(specs.mtu, 256);
}
