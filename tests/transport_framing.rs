// Copyright © 2023-2024 Vouch.io LLC

use mcumgr_client::framing::*;
use mcumgr_client::nmp_hdr::{NmpGroup, NmpIdImage, NmpOp};

#[test]
fn test_encode_decode_roundtrip() {
    // Create a simple request
    let body = vec![0xa1, 0x64, 0x74, 0x65, 0x73, 0x74, 0x01]; // CBOR map {"test": 1}
    let (encoded, req_hdr) = encode_request(
        128,
        NmpOp::Read,
        NmpGroup::Image,
        NmpIdImage::State,
        &body,
        42,
    ).unwrap();

    // Verify it starts with frame marker
    assert_eq!(encoded[0], 6);
    assert_eq!(encoded[1], 9);
    
    // Extract base64 data (skip markers and newline)
    let mut base64_data = Vec::new();
    let mut i = 2;
    while i < encoded.len() {
        if encoded[i] == b'\n' {
            i += 1;
            if i < encoded.len() && encoded[i] == 4 {
                i += 2; // Skip continuation marker
            }
            continue;
        }
        base64_data.push(encoded[i]);
        i += 1;
    }

    // Decode and verify
    let (resp_hdr, _body) = decode_response(base64_data).unwrap();
    assert_eq!(resp_hdr.seq, req_hdr.seq);
    assert_eq!(resp_hdr.group, req_hdr.group);
}
