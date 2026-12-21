//! Standard base64 with padding, shared by handlers that embed binary payloads.

use base64_simd::AsOut as _;

/// Standard base64 encoded length (with `=` padding) for `input_len` bytes.
pub(crate) fn base64_encoded_len(input_len: usize) -> usize {
    input_len.div_ceil(3) * 4
}

/// Appends `input` encoded as standard base64 (with `=` padding) to `out`.
pub(crate) fn append_base64(input: &[u8], out: &mut Vec<u8>) {
    let encoded_len = base64_encoded_len(input.len());
    out.reserve(encoded_len);
    let start = out.len();
    {
        let spare = out.spare_capacity_mut();
        let _ = base64_simd::STANDARD.encode(input, spare[..encoded_len].as_out());
    }
    // SAFETY: `base64_simd` initialized exactly `encoded_len` bytes in the spare capacity.
    unsafe { out.set_len(start + encoded_len) };
}
