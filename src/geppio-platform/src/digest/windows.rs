//! The Windows backend of [`super`]: `BCryptHash` with the SHA-256 algorithm's pseudo-handle
//! (Windows 10 and later), one call over the whole input.
use core::ffi::c_void;

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptHash(
        algorithm: *mut c_void,
        secret: *const u8,
        secret_len: u32,
        input: *const u8,
        input_len: u32,
        output: *mut u8,
        output_len: u32,
    ) -> i32;
}

/// `BCRYPT_SHA256_ALG_HANDLE`: a pseudo-handle the system defines, never opened or closed.
const SHA256_ALGORITHM: usize = 0x41;
/// `STATUS_SUCCESS`.
const SUCCESS: i32 = 0;

pub(crate) fn sha256(bytes: &[u8]) -> Option<[u8; 32]> {
    let len = u32::try_from(bytes.len()).ok()?;
    let mut digest = [0u8; 32];
    // SAFETY: the algorithm is the system's SHA-256 pseudo-handle; there is no secret (null,
    // 0); `bytes` is a live slice of exactly `len` bytes, only read; `digest` is a live local
    // of exactly the 32 bytes the algorithm writes.
    let status = unsafe {
        BCryptHash(
            core::ptr::without_provenance_mut(SHA256_ALGORITHM),
            core::ptr::null(),
            0,
            bytes.as_ptr(),
            len,
            digest.as_mut_ptr(),
            32,
        )
    };
    (status == SUCCESS).then_some(digest)
}
