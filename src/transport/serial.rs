// Copyright © 2023-2024 Vouch.io LLC

use anyhow::{bail, Context, Error, Result};
use base64::{engine::general_purpose, Engine as _};
use byteorder::{BigEndian, ByteOrder};
use lazy_static::lazy_static;
use log::debug;
use rand::{thread_rng, Rng};
use serde_cbor;
use serialport::SerialPort;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use crate::nmp_hdr::*;
use crate::test_serial_port::TestSerialPort;
use crate::framing;
use super::transport_trait::Transport;

pub struct SerialSpecs {
    pub device: String,
    pub initial_timeout_s: u32,
    pub subsequent_timeout_ms: u32,
    pub nb_retry: u32,
    pub linelength: usize,
    pub mtu: usize,
    pub baudrate: u32
}

impl SerialSpecs {
    /// Create SerialSpecs from command-line arguments
    pub fn from_args(
        device: String,
        initial_timeout_s: u32,
        subsequent_timeout_ms: u32,
        nb_retry: u32,
        linelength: usize,
        mtu: usize,
        baudrate: u32,
    ) -> Self {
        SerialSpecs {
            device,
            initial_timeout_s,
            subsequent_timeout_ms,
            nb_retry,
            linelength,
            mtu,
            baudrate,
        }
    }
}

fn read_byte(port: &mut dyn SerialPort) -> Result<u8, Error> {
    let mut byte = [0u8];
    port.read(&mut byte)?;
    Ok(byte[0])
}

fn expect_byte(port: &mut dyn SerialPort, b: u8) -> Result<(), Error> {
    let read = read_byte(port)?;
    if read != b {
        bail!("read error, expected: {}, read: {}", b, read);
    }
    Ok(())
}

pub fn open_port(specs: &SerialSpecs) -> Result<Box<dyn SerialPort>, Error> {
    if specs.device.to_lowercase() == "test" {
        Ok(Box::new(TestSerialPort::new()))
    } else {
        serialport::new(&specs.device, specs.baudrate)
            .timeout(Duration::from_secs(specs.initial_timeout_s as u64))
            .open()
            .with_context(|| format!("failed to open serial port {}", &specs.device))
    }
}

// thread-safe counter, initialized with a random value on first call
pub fn next_seq_id() -> u8 {
    lazy_static! {
        static ref COUNTER: AtomicU8 = AtomicU8::new(thread_rng().gen::<u8>());
    }
    COUNTER.fetch_add(1, Ordering::SeqCst)
}

pub fn transceive(
    port: &mut dyn SerialPort,
    data: &Vec<u8>,
) -> Result<(NmpHdr, serde_cbor::Value), Error> {
    // empty input buffer
    let to_read = port.bytes_to_read()?;
    for _ in 0..to_read {
        read_byte(&mut *port)?;
    }

    // write request
    port.write_all(data)?;

    // read result
    let mut bytes_read = 0;
    let mut expected_len = 0;
    let mut result: Vec<u8> = Vec::new();
    loop {
        // first wait for the chunk start marker
        if bytes_read == 0 {
            expect_byte(&mut *port, 6)?;
            expect_byte(&mut *port, 9)?;
        } else {
            expect_byte(&mut *port, 4)?;
            expect_byte(&mut *port, 20)?;
        }

        // next read until newline
        loop {
            let b = read_byte(&mut *port)?;
            if b == 0xa {
                break;
            } else {
                result.push(b);
                bytes_read += 1;
            }
        }

        // try to extract length
        let decoded: Vec<u8> = general_purpose::STANDARD.decode(&result)?;
        if expected_len == 0 {
            let len = BigEndian::read_u16(&decoded);
            if len > 0 {
                expected_len = len as usize;
            }
            debug!("expected length: {}", expected_len);
        }

        // stop when done
        if (decoded.len() - 2) >= expected_len {
            break;
        }
    }

    // Use shared framing decoder
    framing::decode_response(result)
}

/// Serial transport implementation
pub struct SerialTransport {
    port: Box<dyn SerialPort>,
    specs: SerialSpecs,
}

impl SerialTransport {
    /// Create new serial transport
    pub fn new(specs: SerialSpecs) -> Result<Self, Error> {
        let port = open_port(&specs)?;
        Ok(Self { port, specs })
    }
}

impl Transport for SerialTransport {
    fn transceive(
        &mut self,
        data: &Vec<u8>,
    ) -> Result<(NmpHdr, serde_cbor::Value), Error> {
        transceive(&mut *self.port, data)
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


/// Scan for available serial ports and identify bootloaders
/// Returns (all_serial_devices, bootloader_devices)
pub fn scan_devices() -> (Vec<String>, Vec<String>) {
    use serialport::available_ports;
    use std::env;
    
    let mut serial_devices = Vec::new();
    let mut bootloaders = Vec::new();
    
    if let Ok(ports) = available_ports() {
        for port in ports {
            let name = port.port_name;
            serial_devices.push(name.clone());
            
            // On macOS, use only special names for bootloaders
            if env::consts::OS == "macos" {
                if name.contains("cu.usbmodem") {
                    bootloaders.push(name);
                }
            } else {
                bootloaders.push(name);
            }
        }
    }
    
    (serial_devices, bootloaders)
}
