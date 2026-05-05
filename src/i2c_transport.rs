// Copyright © 2026 CrossControl AB
//
// SPDX-License-Identifier: Apache-2.0

use anyhow::{bail, Context, Error, Result};
use byteorder::{BigEndian, ByteOrder};
use i2cdev::core::I2CDevice;
use i2cdev::linux::LinuxI2CDevice;
use log::debug;
use std::io::Cursor;
use std::thread;
use std::time::{Duration, Instant};

use crate::nmp_hdr::*;
use crate::transfer::{next_seq_id, Transport};

#[derive(Debug, Clone)]
pub struct I2cSpecs {
    pub bus: String,             // e.g. "/dev/i2c-1"
    pub address: u16,            // 7-bit address in lower bits (bits [6:0]), e.g. 0x60
    pub timeout_ms: u32,         // total polling deadline (default: 5000 ms)
    pub process_delay_ms: u64,   // initial sleep after write (default: 100 ms)
    pub mtu: usize,              // max SMP payload in bytes (default: 512)
    pub retry_interval_ms: u64,  // sleep between polls (default: 10 ms)
}

impl Default for I2cSpecs {
    fn default() -> Self {
        I2cSpecs {
            bus: "/dev/i2c-1".to_string(),
            address: 0x60,
            timeout_ms: 5000,
            process_delay_ms: 10,
            mtu: 512,
            retry_interval_ms: 10,
        }
    }
}

pub struct I2cTransport {
    device: LinuxI2CDevice,
    specs: I2cSpecs,
}

impl I2cTransport {
    pub fn new(specs: &I2cSpecs) -> Result<Self, Error> {
        let device = LinuxI2CDevice::new(&specs.bus, specs.address)
            .with_context(|| {
                format!(
                    "failed to open I2C device {} at address 0x{:02x}",
                    specs.bus, specs.address
                )
            })?;
        Ok(I2cTransport {
            device,
            specs: specs.clone(),
        })
    }
}

impl Transport for I2cTransport {
    fn transceive(
        &mut self,
        op: NmpOp,
        group: NmpGroup,
        id: u8,
        body: &[u8],
    ) -> Result<(NmpHdr, serde_cbor::Value), Error> {
        let seq_id = next_seq_id();

        // Build raw SMP request: header (8 bytes) + CBOR body
        struct TempId(u8);
        impl NmpId for TempId {
            fn to_u8(&self) -> u8 {
                self.0
            }
        }
        let mut request_header = NmpHdr::new_req(op, group, TempId(id));
        request_header.seq = seq_id;
        request_header.len = body.len() as u16;
        let mut smp_packet = request_header
            .serialize()
            .with_context(|| "failed to serialize NmpHdr")?;
        smp_packet.extend_from_slice(body);

        // Prepend 2-byte big-endian length prefix
        let pkt_len = smp_packet.len() as u16;
        let mut frame = vec![0u8; 2 + smp_packet.len()];
        BigEndian::write_u16(&mut frame[0..2], pkt_len);
        frame[2..].copy_from_slice(&smp_packet);

        debug!(
            "I2C TX: {} bytes total (SMP payload {} bytes)",
            frame.len(),
            pkt_len
        );

        // The Intel DW I2C TX FIFO is 64 bytes deep; the kernel driver issues a
        // separate START/STOP for each FIFO fill regardless of message size.
        // Sending 64-byte chunks explicitly matches this hardware reality and keeps
        // each write() syscall completing cleanly.
        const WRITE_CHUNK_SIZE: usize = 64;
        for chunk in frame.chunks(WRITE_CHUNK_SIZE) {
            self.device
                .write(chunk)
                .with_context(|| "I2C write failed")?;
        }

        // Wait for target to process request (flash write can take >100 ms)
        thread::sleep(Duration::from_millis(self.specs.process_delay_ms));

        // Polling read loop — reads in chunks of CHUNK_SIZE bytes to work around
        // host I2C controller FIFO limits (e.g. Intel DW I2C: 64-byte RX FIFO).
        // First chunk fetches the 2-byte LEN prefix; subsequent chunks fill the rest.
        const CHUNK_SIZE: usize = 64;
        let deadline =
            Instant::now() + Duration::from_millis(self.specs.timeout_ms as u64);

        loop {
            // First chunk: always read CHUNK_SIZE bytes to get the LEN prefix
            let mut first_chunk = vec![0u8; CHUNK_SIZE];
            self.device
                .read(&mut first_chunk)
                .with_context(|| "I2C read failed")?;

            let resp_len = BigEndian::read_u16(&first_chunk[0..2]) as usize;

            if resp_len == 0 {
                if Instant::now() >= deadline {
                    bail!(
                        "I2C read timeout: target not ready after {} ms",
                        self.specs.timeout_ms
                    );
                }
                debug!(
                    "I2C: not ready (LEN=0), retrying in {} ms",
                    self.specs.retry_interval_ms
                );
                thread::sleep(Duration::from_millis(self.specs.retry_interval_ms));
                continue;
            }

            if resp_len < 8 {
                // LEN 1-7: race artifact (has_data went true mid-read).
                debug!("I2C: LEN={} < 8, possible race artifact, retrying", resp_len);
                if Instant::now() >= deadline {
                    bail!(
                        "I2C response LEN={} too short (min 8), deadline exceeded",
                        resp_len
                    );
                }
                thread::sleep(Duration::from_millis(self.specs.retry_interval_ms));
                continue;
            }

            if resp_len > self.specs.mtu {
                bail!(
                    "I2C response LEN={} exceeds MTU={}",
                    resp_len,
                    self.specs.mtu
                );
            }

            // Assemble full response: read additional chunks until we have all bytes
            let total_needed = 2 + resp_len;
            let mut buf = first_chunk;
            while buf.len() < total_needed {
                let remaining = total_needed - buf.len();
                let chunk_size = remaining.min(CHUNK_SIZE);
                let mut chunk = vec![0u8; chunk_size];
                self.device
                    .read(&mut chunk)
                    .with_context(|| "I2C chunk read failed")?;
                buf.extend_from_slice(&chunk);
            }

            debug!("I2C RX: SMP payload {} bytes", resp_len);

            let smp_data: Vec<u8> = buf[2..2 + resp_len].to_vec();
            debug!("I2C RX raw bytes: {:02x?}", &smp_data);
            let mut cursor = Cursor::new(&smp_data);

            // Parse SMP header
            let response_header = NmpHdr::deserialize(&mut cursor)
                .with_context(|| "failed to parse SMP response header")?;

            // Verify sequence number
            if response_header.seq != seq_id {
                bail!(
                    "wrong sequence number: expected {}, got {}",
                    seq_id,
                    response_header.seq
                );
            }

            // Verify response op and group
            let expected_op = match op {
                NmpOp::Read => NmpOp::ReadRsp,
                NmpOp::Write => NmpOp::WriteRsp,
                _ => bail!("unexpected request op type"),
            };
            if response_header.op != expected_op || response_header.group != group {
                bail!("wrong response op/group");
            }

            // Decode CBOR body
            let body: serde_cbor::Value = serde_cbor::from_reader(cursor)
                .with_context(|| "failed to decode CBOR response body")?;

            return Ok((response_header, body));
        }
    }

    fn set_timeout(&mut self, timeout_ms: u32) -> Result<(), Error> {
        self.specs.timeout_ms = timeout_ms;
        Ok(())
    }

    fn mtu(&self) -> usize {
        // Reserve headroom for:
        //   2  bytes  — binary length prefix [LEN_H][LEN_L]
        //   8  bytes  — SMP header
        //  ~68 bytes  — CBOR framing (offset, total len, image_num,
        //               data_sha = 32 bytes, upgrade) worst case first chunk
        // Total: 78 bytes subtracted so upload chunks fit within the wire MTU
        // (CONFIG_MCUMGR_TRANSPORT_I2C_MTU on the target).
        self.specs.mtu.saturating_sub(78)
    }

    fn linelength(&self) -> usize {
        self.specs.mtu
    }
}
