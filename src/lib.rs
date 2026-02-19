mod default;
mod image;
pub mod nmp_hdr;
mod test_serial_port;
pub mod framing;
pub mod transport;

pub use crate::default::reset;
pub use crate::image::{list, upload, test, erase};
pub use crate::transport::{SerialSpecs, SerialTransport, I2CSpecs, I2CTransport, Transport, scan_i2c_devices, scan_serial_devices, next_seq_id};
pub use crate::framing::{encode_request, decode_response};