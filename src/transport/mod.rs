// Copyright © 2023-2024 Vouch.io LLC

//! MCUmgr transport implementations
//!
//! This module provides different physical transports for MCUmgr protocol:
//! - Serial (UART) transport
//! - I2C transport
//! - Transport trait abstraction

mod transport_trait;
mod serial;
mod i2c;

// Re-export public interfaces
pub use transport_trait::Transport;
pub use serial::{SerialSpecs, SerialTransport, next_seq_id};
pub use i2c::{I2CSpecs, I2CTransport};

// Re-export device scanning functions
pub use serial::scan_devices as scan_serial_devices;
pub use i2c::scan_devices as scan_i2c_devices;
