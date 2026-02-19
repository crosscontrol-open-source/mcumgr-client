// Copyright © 2023-2024 Vouch.io LLC

//! MCUmgr serial framing protocol
//!
//! This module implements the base64 + CRC-16 framing protocol used by
//! MCUmgr for both serial and I2C transports. The protocol frames NMP
//! (Newtmgr Management Protocol) packets for reliable transmission.

use anyhow::{bail, Error, Result};
use base64::{engine::general_purpose, Engine as _};
use byteorder::{BigEndian, ByteOrder, WriteBytesExt};
use crc16::*;
use hex;
use log::debug;
use serde_cbor;
use std::cmp::min;
use std::io::Cursor;

use crate::nmp_hdr::*;

/// Encode an NMP request into framed base64 format
///
/// # Protocol Format
/// 1. Start marker: 0x06 0x09 (first chunk) or 0x04 0x14 (continuation)
/// 2. Base64-encoded data containing:
///    - Packet length (2 bytes, big-endian)
///    - NMP header (8 bytes)
///    - CBOR payload
///    - CRC-16 checksum (2 bytes, XMODEM)
/// 3. Newline terminator
///
/// # Arguments
/// * `linelength` - Maximum bytes per line (including markers and newline)
/// * `op` - NMP operation (Read/Write)
/// * `group` - NMP group (Image/Default/etc)
/// * `id` - Command ID within the group
/// * `body` - CBOR-encoded request body
/// * `seq_id` - Sequence ID for matching response
///
/// # Returns
/// Tuple of (framed data ready to send, request header for verification)
pub fn encode_request(
    linelength: usize,
    op: NmpOp,
    group: NmpGroup,
    id: impl NmpId,
    body: &Vec<u8>,
    seq_id: u8,
) -> Result<(Vec<u8>, NmpHdr), Error> {
    // Create NMP request header
    let mut request_header = NmpHdr::new_req(op, group, id);
    request_header.seq = seq_id;
    request_header.len = body.len() as u16;
    debug!("request header: {:?}", request_header);
    
    // Serialize header + body
    let mut serialized = request_header.serialize()?;
    serialized.extend(body);
    debug!("serialized: {}", hex::encode(&serialized));

    // Calculate CRC16 and append
    let checksum = State::<XMODEM>::calculate(&serialized);
    serialized.write_u16::<BigEndian>(checksum)?;

    // Prepend packet length
    let mut len: Vec<u8> = Vec::new();
    len.write_u16::<BigEndian>(serialized.len() as u16)?;
    serialized.splice(0..0, len);
    debug!(
        "encoded with packet length and checksum: {}",
        hex::encode(&serialized)
    );

    // Convert to base64
    let base64_data: Vec<u8> = general_purpose::STANDARD.encode(&serialized).into_bytes();
    debug!("encoded: {}", String::from_utf8(base64_data.clone())?);
    
    // Frame into chunks with markers
    let mut data = Vec::<u8>::new();
    let mut written = 0;
    let totlen = base64_data.len();
    
    while written < totlen {
        // Start marker: 0x06 0x09 for first chunk, 0x04 0x14 for continuation
        if written == 0 {
            data.extend_from_slice(&[6, 9]);
        } else {
            data.extend_from_slice(&[4, 20]);
        }
        
        // Write chunk of data
        let write_len = min(linelength - 4, totlen - written);
        data.extend_from_slice(&base64_data[written..written + write_len]);
        data.push(b'\n');
        written += write_len;
    }

    Ok((data, request_header))
}

/// Decode a framed response into NMP header and CBOR body
///
/// # Arguments
/// * `result` - Base64-encoded response data (without framing markers)
///
/// # Returns
/// Tuple of (response header, CBOR-decoded body)
pub fn decode_response(result: Vec<u8>) -> Result<(NmpHdr, serde_cbor::Value), Error> {
    // Decode base64
    debug!("result string: {}", String::from_utf8(result.clone())?);
    let decoded: Vec<u8> = general_purpose::STANDARD.decode(&result)?;

    // Verify packet length
    let len = BigEndian::read_u16(&decoded) as usize;
    if len != decoded.len() - 2 {
        bail!("wrong chunk length: expected {}, got {}", len, decoded.len() - 2);
    }

    // Extract data (skip length prefix and checksum suffix)
    let data = decoded[2..decoded.len() - 2].to_vec();
    
    // Verify CRC16 checksum
    let read_checksum = BigEndian::read_u16(&decoded[decoded.len() - 2..]);
    let calculated_checksum = State::<XMODEM>::calculate(&data);
    if read_checksum != calculated_checksum {
        bail!("wrong checksum: expected 0x{:04x}, got 0x{:04x}", 
              calculated_checksum, read_checksum);
    }

    // Deserialize NMP header
    let mut cursor = Cursor::new(&data);
    let response_header = NmpHdr::deserialize(&mut cursor)?;
    debug!("response header: {:?}", response_header);
    debug!("cbor: {}", hex::encode(&data[8..]));

    // Decode CBOR body
    let body = serde_cbor::from_reader(cursor)?;

    Ok((response_header, body))
}

