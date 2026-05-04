// Copyright © 2026 CrossControl AB
//
// SPDX-License-Identifier: Apache-2.0

use anyhow::{bail, Context, Error, Result};
use byteorder::{BigEndian, ByteOrder};
use i2cdev::core::I2CDevice;
use i2cdev::linux::LinuxI2CDevice;
use log::debug;
use serde::Deserialize;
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
            process_delay_ms: 100,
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

        // Single write transaction
        self.device
            .write(&frame)
            .with_context(|| "I2C write failed")?;

        // Wait for target to process request
        thread::sleep(Duration::from_millis(self.specs.process_delay_ms));

        // Polling read loop — one fixed-size read transaction per iteration
        let read_len = 2 + self.specs.mtu;
        let deadline =
            Instant::now() + Duration::from_millis(self.specs.timeout_ms as u64);

        loop {
            let mut buf = vec![0u8; read_len];
            self.device
                .read(&mut buf)
                .with_context(|| "I2C read failed")?;

            let resp_len = BigEndian::read_u16(&buf[0..2]) as usize;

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

            debug!("I2C RX: SMP payload {} bytes", resp_len);

            let smp_data: Vec<u8> = buf[2..2 + resp_len].to_vec();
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

            // Decode exactly nh_len bytes for CBOR body.
            // Some targets may return extra trailing bytes in the same I2C read frame.
            let hdr_len = response_header.len as usize;
            let body_start = cursor.position() as usize;

            if smp_data.len() < body_start + hdr_len {
                bail!(
                    "SMP length mismatch: frame={}, header_len={}, body_start={}",
                    smp_data.len(),
                    hdr_len,
                    body_start
                );
            }

            if smp_data.len() != body_start + hdr_len {
                debug!(
                    "I2C RX has trailing bytes after CBOR: frame={}, expected={}",
                    smp_data.len(),
                    body_start + hdr_len
                );
            }

            let cbor_data = &smp_data[body_start..body_start + hdr_len];
            let mut de = serde_cbor::de::Deserializer::from_slice(cbor_data);
            let body: serde_cbor::Value = match serde_cbor::Value::deserialize(&mut de) {
                Ok(v) => v,
                Err(e) => {
                    let preview_len = cbor_data.len().min(32);
                    let preview = cbor_data[..preview_len]
                        .iter()
                        .map(|b| format!("{:02x}", b))
                        .collect::<Vec<_>>()
                        .join(" ");
                    bail!(
                        "failed to decode CBOR response body (cbor_len={}, smp_len={}, op={:?}, group={}, seq={}, id={}, cbor_prefix={}): {}",
                        cbor_data.len(),
                        smp_data.len(),
                        response_header.op,
                        response_header.group.0,
                        response_header.seq,
                        response_header.id,
                        preview,
                        e
                    );
                }
            };

            let consumed = de.byte_offset();
            if consumed < cbor_data.len() {
                debug!(
                    "I2C RX CBOR had trailing bytes: consumed={}, total={}, trailing={}",
                    consumed,
                    cbor_data.len(),
                    cbor_data.len() - consumed
                );
            }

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
