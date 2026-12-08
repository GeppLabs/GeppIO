//! The Windows backend of [`super`]: `BCryptGenRandom` with the system's preferred generator.
use core::ffi::c_void;

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(algorithm: *mut c_void, buffer: *mut u8, len: u32, flags: u32) -> i32;
}

/// `BCRYPT_USE_SYSTEM_PREFERRED_RNG`: no algorithm handle, the system's generator.
const SYSTEM_PREFERRED: u32 = 0x0000_0002;
/// `STATUS_SUCCESS`.
const SUCCESS: i32 = 0;

pub(crate) fn random_u64() -> Option<u64> {
    let mut bytes = [0u8; 8];
    // SAFETY: no algorithm handle (null) with the system-preferred flag; `bytes` is a live
    // local of exactly the 8 bytes the call writes.
    let status = unsafe {
        BCryptGenRandom(
            core::ptr::null_mut(),
            bytes.as_mut_ptr(),
            8,
            SYSTEM_PREFERRED,
        )
    };
    (status == SUCCESS).then_some(u64::from_le_bytes(bytes))
}
