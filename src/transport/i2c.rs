// Copyright © 2024 CrossControl AB
// SPDX-License-Identifier: Apache-2.0

//! I2C transport for MCUmgr protocol
//!
//! This module implements the I2C transport layer for communicating with
//! MCUmgr servers over I2C. The device acts as an I2C master, communicating
//! with an embedded device running as an I2C target (slave).
//!
//! The protocol uses the same base64 encoding and framing as the serial
//! transport for compatibility.

use anyhow::{bail, Context, Error, Result};
use log::debug;
use serde_cbor;
use std::thread;
use std::time::Duration;

use crate::nmp_hdr::*;
use crate::framing;
use super::transport_trait::Transport;

#[cfg(target_os = "linux")]
use i2cdev::core::I2CDevice;
#[cfg(target_os = "linux")]
use i2cdev::linux::LinuxI2CDevice;

/// I2C transport specifications
pub struct I2CSpecs {
    /// I2C bus path (e.g., "/dev/i2c-1")
    pub device: String,
    /// I2C target address (7-bit)
    pub address: u16,
    /// Initial timeout in seconds
    pub initial_timeout_s: u32,
    /// Subsequent timeout in milliseconds
    pub subsequent_timeout_ms: u32,
    /// Number of retries per packet
    pub nb_retry: u32,
    /// Maximum line length for base64 encoding
    pub linelength: usize,
    /// Maximum transmission unit
    pub mtu: usize,
}

impl I2CSpecs {
    /// Create I2CSpecs from command-line arguments
    pub fn from_args(
        device: String,
        address: u16,
        initial_timeout_s: u32,
        subsequent_timeout_ms: u32,
        nb_retry: u32,
        linelength: usize,
        mtu: usize,
    ) -> Self {
        I2CSpecs {
            device: if device.is_empty() {
                "/dev/i2c-1".to_string()
            } else {
                device
            },
            address,
            initial_timeout_s,
            subsequent_timeout_ms,
            nb_retry,
            linelength,
            mtu,
        }
    }
}

impl Default for I2CSpecs {
    fn default() -> Self {
        Self {
            device: "/dev/i2c-1".to_string(),
            address: 0x60,
            initial_timeout_s: 60,
            subsequent_timeout_ms: 1000,  // Increased to 1 second for device processing
            nb_retry: 4,
            linelength: 128,
            mtu: 256,
        }
    }
}

#[cfg(target_os = "linux")]
pub struct I2CTransport {
    device: LinuxI2CDevice,
    specs: I2CSpecs,
}

#[cfg(target_os = "linux")]
impl I2CTransport {
    /// Open I2C device and create transport
    pub fn new(specs: I2CSpecs) -> Result<Self, Error> {
        let device = LinuxI2CDevice::new(&specs.device, specs.address)
            .with_context(|| format!("failed to open I2C device {} at address 0x{:02x}", 
                                      &specs.device, specs.address))?;
        
        Ok(Self { device, specs })
    }

    /// Write data to I2C device
    fn write(&mut self, data: &[u8]) -> Result<(), Error> {
        self.device.write(data)
            .with_context(|| "failed to write to I2C device")?;
        Ok(())
    }

    /// Read data from I2C device until null byte or max length
    fn read(&mut self, max_len: usize) -> Result<Vec<u8>, Error> {
        let mut result = Vec::new();
        
        debug!("Reading up to {} bytes from I2C device", max_len);
        
        // Read in one transaction
        let mut chunk_buf = vec![0u8; max_len];
        
        match self.device.read(&mut chunk_buf) {
            Ok(_) => {
                // Find null terminator or use all data
                for (i, &byte) in chunk_buf.iter().enumerate() {
                    if byte == 0 {
                        debug!("Read complete: got null terminator at byte {}", i);
                        break;
                    }
                    result.push(byte);
                }
            }
            Err(e) => {
                if result.is_empty() {
                    // Only fail if we got no data at all
                    bail!("failed to read from I2C device: {}", e);
                }
            }
        }
        
        debug!("Read {} bytes from I2C", result.len());
        Ok(result)
    }

    /// Send request and receive response
    pub fn transceive(
        &mut self,
        data: &Vec<u8>,
    ) -> Result<(NmpHdr, serde_cbor::Value), Error> {
        // Write request to I2C device
        debug!("Writing {} bytes to I2C device", data.len());
        self.write(data)?;
        
        // Wait for device to process (adjust based on device speed)
        debug!("Waiting {}ms for device to process", self.specs.subsequent_timeout_ms);
        thread::sleep(Duration::from_millis(self.specs.subsequent_timeout_ms as u64));

        // Read complete response - may need multiple attempts
        let mut raw_response = Vec::new();
        let max_attempts = 10;
        let mut consecutive_empty = 0;
        
        for attempt in 0..max_attempts {
            let chunk = self.read(256)?;  // Increased buffer size
            
            if chunk.is_empty() {
                consecutive_empty += 1;
                if consecutive_empty >= 2 {
                    break;  // Two empty reads means we're done
                }
                thread::sleep(Duration::from_millis(50));
                continue;
            }
            
            consecutive_empty = 0;
            debug!("Attempt {}: read {} bytes", attempt, chunk.len());
            raw_response.extend_from_slice(&chunk);
            
            // Check if we have complete lines (all lines should end with newline)
            // Continue reading if the last non-null byte isn't a newline
            let last_non_null = raw_response.iter().rposition(|&b| b != 0);
            if let Some(pos) = last_non_null {
                if raw_response[pos] == b'\n' {
                    // Ends with newline, response might be complete
                    // But continue if we recently got data
                    if chunk.len() < 10 {
                        break;  // Very small chunk suggests end of data
                    }
                }
            }
            
            // Small delay before next read attempt
            thread::sleep(Duration::from_millis(50));
        }

        if raw_response.is_empty() {
            bail!("no response from I2C device");
        }

        debug!("Total raw response: {} bytes", raw_response.len());

        // Parse response line by line
        let mut result: Vec<u8> = Vec::new();
        let mut pos = 0;
        let mut line_num = 0;

        while pos < raw_response.len() {
            // Find next newline
            let line_end = raw_response[pos..].iter()
                .position(|&b| b == b'\n')
                .map(|p| pos + p)
                .unwrap_or(raw_response.len());

            let line = &raw_response[pos..line_end];
            
            if line.len() < 2 {
                break;  // End of data
            }

            debug!("Line {}: {} bytes, markers: {:02x} {:02x}", 
                   line_num, line.len(), line[0], line[1]);

            // Check line markers
            if line_num == 0 {
                // First line: expect 0x06 0x09
                if line[0] != 0x06 || line[1] != 0x09 {
                    bail!("invalid response start marker: got {:02x} {:02x}", line[0], line[1]);
                }
                result.extend_from_slice(&line[2..]);
            } else {
                // Continuation line: expect 0x04 0x14
                if line[0] != 0x04 || line[1] != 0x14 {
                    bail!("invalid response continuation marker: got {:02x} {:02x}", line[0], line[1]);
                }
                result.extend_from_slice(&line[2..]);
            }

            pos = line_end + 1;  // Skip past newline
            line_num += 1;
        }

        debug!("Decoded {} base64 bytes from {} lines", result.len(), line_num);

        // Use shared framing decoder
        framing::decode_response(result)
    }
}

#[cfg(target_os = "linux")]
impl Transport for I2CTransport {
    fn transceive(
        &mut self,
        data: &Vec<u8>,
    ) -> Result<(NmpHdr, serde_cbor::Value), Error> {
        self.transceive(data)
    }

    fn encode_request(
        &self,
        op: NmpOp,
        group: NmpGroup,
        id: impl NmpId,
        body: &Vec<u8>,
        seq_id: u8,
    ) -> Result<(Vec<u8>, NmpHdr), Error> {
        framing::encode_request(self.specs.linelength, op, group, id, body, seq_id)
    }

    fn mtu(&self) -> usize {
        self.specs.mtu
    }

    fn linelength(&self) -> usize {
        self.specs.linelength
    }
}

/// Scan for available I2C buses
#[cfg(target_os = "linux")]
pub fn scan_devices() -> Vec<String> {
    use std::fs;
    let mut devices = Vec::new();

    if let Ok(entries) = fs::read_dir("/dev") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();

            if name_str.starts_with("i2c-") {
                devices.push(format!("/dev/{}", name_str));
            }
        }
    }

    devices.sort();
    devices
}

#[cfg(not(target_os = "linux"))]
pub fn scan_devices() -> Vec<String> {
    Vec::new()
}

#[cfg(not(target_os = "linux"))]
pub struct I2CTransport;

#[cfg(not(target_os = "linux"))]
impl I2CTransport {
    pub fn new(_specs: I2CSpecs) -> Result<Self, Error> {
        bail!("I2C transport is only supported on Linux");
    }
}

