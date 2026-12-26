//! How the module is written before it is packed: each call and jump of its code names the place it
//! leads to instead of how far away that is, so all calls of one function are the same bytes and
//! pack better. Nothing is lost by it, whatever the bytes are, code or not. The build script, which
//! compiles this file too, packs the module written so, and a load writes it back before its
//! SHA-256 is checked.

/// Rewrites `code`: what follows the first byte of each call and jump, a distance with its lowest
/// byte first, becomes the place it leads to, with its highest byte first. With `back`, the other
/// way round.
pub(crate) fn rewrite(code: &mut [u8], back: bool) {
    let size = i32::try_from(code.len()).unwrap_or(i32::MAX);
    let mut next = 0;
    while let Some([first, field @ ..]) = code.get_mut(next..next + 5) {
        next += 1;
        if !matches!(*first, 0xe8 | 0xe9) {
            continue;
        }
        next += 4;
        let mut bytes = [0; 4];
        bytes.copy_from_slice(field);
        // A distance counts from the end of its instruction.
        let from = i32::try_from(next).unwrap_or(i32::MAX);
        let value = if back {
            i32::from_be_bytes(bytes)
        } else {
            i32::from_le_bytes(bytes)
        };
        // One that leads out of the code is no call and stays as it is. The others are the same
        // range of numbers on both sides, each moved around in it, so each comes back.
        let moved = match value {
            _ if value < -from || value >= size => value,
            0.. if back => value - from,
            _ if back => value + size,
            _ if value < size - from => value + from,
            _ => value - size,
        };
        field.copy_from_slice(&if back {
            moved.to_le_bytes()
        } else {
            moved.to_be_bytes()
        });
    }
}
