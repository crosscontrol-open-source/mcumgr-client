// Copyright © 2024 CrossControl AB
// SPDX-License-Identifier: Apache-2.0

//! Abstract transport trait for MCUmgr protocol
//!
//! This module defines the Transport trait that abstracts over different
//! physical transports (serial, I2C, USB, Bluetooth, etc.) for MCUmgr.

use anyhow::{Error, Result};
use crate::nmp_hdr::*;
use serde_cbor;

/// Abstract transport interface for MCUmgr protocol
///
/// Implementors provide the low-level communication with the MCUmgr server.
pub trait Transport {
    /// Send a request and receive a response
    ///
    /// # Arguments
    /// * `data` - Encoded request data (base64 framed)
    ///
    /// # Returns
    /// Tuple of (response header, response body as CBOR value)
    fn transceive(
        &mut self,
        data: &Vec<u8>,
    ) -> Result<(NmpHdr, serde_cbor::Value), Error>;

    /// Encode a request into the wire format
    ///
    /// # Arguments
    /// * `op` - NMP operation (Read/Write)
    /// * `group` - NMP group (Image/Default/etc)
    /// * `id` - Command ID within the group
    /// * `body` - CBOR-encoded request body
    /// * `seq_id` - Sequence ID for matching response
    ///
    /// # Returns
    /// Tuple of (encoded data ready to send, request header for verification)
    fn encode_request(
        &self,
        op: NmpOp,
        group: NmpGroup,
        id: impl NmpId,
        body: &Vec<u8>,
        seq_id: u8,
    ) -> Result<(Vec<u8>, NmpHdr), Error>;

    /// Get the maximum transmission unit for this transport
    fn mtu(&self) -> usize;

    /// Get the maximum line length for base64 encoding
    fn linelength(&self) -> usize;
}
