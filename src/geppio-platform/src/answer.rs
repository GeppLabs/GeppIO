//! Answers of the system that are records one after another: the memory they are written to
//! ([`Block`]) and the walk from one to the next ([`record_at`]). Each record starts with the
//! distance in bytes to the next one, 0 in the last.
//!
//! The bytes are read as data, in safe code: a program's file system or another computer may
//! have written them. A distance is checked before it is used, and a record is handed over
//! alone, so whoever reads it cannot reach into the next one.

/// Memory for an answer, at an address that is a multiple of 8 bytes, as any of these records
/// needs, and always with a value, so that it can be read whatever part of it was written.
#[cfg(windows)]
pub(crate) struct Block(Box<[u64]>);

#[cfg(windows)]
impl Block {
    /// `size` bytes, in whole words of 8, all zero.
    pub(crate) fn new(size: usize) -> Self {
        Self(vec![0; size / size_of::<u64>()].into_boxed_slice())
    }

    /// Forgets the last answer: every byte is zero again.
    pub(crate) fn clear(&mut self) {
        self.0.fill(0);
    }

    pub(crate) fn size(&self) -> usize {
        size_of_val::<[u64]>(&self.0)
    }

    /// Where the system writes an answer of [`Self::size`] bytes at most.
    pub(crate) fn as_mut_ptr(&mut self) -> *mut core::ffi::c_void {
        self.0.as_mut_ptr().cast()
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        // SAFETY: the pointer and the size are those of one live allocation of whole words,
        // borrowed with `self`; every word has a value and every byte of one is a `u8`, which
        // needs no alignment.
        unsafe { core::slice::from_raw_parts(self.0.as_ptr().cast(), self.size()) }
    }
}

/// One record of an answer.
pub(crate) struct Record<'a> {
    /// The record alone: up to the next one, or to the end of the answer.
    pub(crate) bytes: &'a [u8],
    /// Where the next record starts in the answer; none after the last.
    pub(crate) next: Option<usize>,
}

/// The record of `answer` that starts at `at`, of a kind that starts at multiples of `align`.
/// `None` when there is none: nothing is left at `at`, or the distance to the next record is
/// not a multiple of `align` or leads to the end of the answer or past it. A next record is
/// always further on, so a walk ends.
pub(crate) fn record_at(answer: &[u8], at: usize, align: usize) -> Option<Record<'_>> {
    let left = answer.get(at..)?;
    let distance = usize::try_from(u32_at(left, 0)?).ok()?;
    if distance == 0 {
        return Some(Record {
            bytes: left,
            next: None,
        });
    }
    (distance.is_multiple_of(align) && distance < left.len()).then(|| Record {
        bytes: &left[..distance],
        next: Some(at + distance),
    })
}

/// The `u32` at `at` in `record`, if it is all there.
pub(crate) fn u32_at(record: &[u8], at: usize) -> Option<u32> {
    let bytes = record.get(at..)?.first_chunk::<4>()?;
    Some(u32::from_ne_bytes(*bytes))
}

/// The `u64` at `at` in `record`, if it is all there.
pub(crate) fn u64_at(record: &[u8], at: usize) -> Option<u64> {
    let bytes = record.get(at..)?.first_chunk::<8>()?;
    Some(u64::from_ne_bytes(*bytes))
}

/// The UTF-16 units whose bytes `name` holds; a last odd byte is none.
pub(crate) fn units(name: &[u8]) -> impl Iterator<Item = u16> {
    let (pairs, _) = name.as_chunks::<2>();
    pairs.iter().map(|pair| u16::from_ne_bytes(*pair))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records of these lengths in bytes, each with the distance to the next.
    fn laid_out(lengths: &[usize]) -> Vec<u8> {
        let mut answer = Vec::new();
        for (index, length) in lengths.iter().enumerate() {
            let last = index + 1 == lengths.len();
            let distance = if last { 0 } else { *length };
            answer.extend(u32::try_from(distance).unwrap().to_ne_bytes());
            answer.resize(answer.len() + length - 4, 0xAA);
        }
        answer
    }

    /// The length of each record of `answer`; `None` when the walk refuses it.
    fn walk(answer: &[u8], align: usize) -> Option<Vec<usize>> {
        let mut lengths = Vec::new();
        let mut at = Some(0);
        while let Some(start) = at {
            let record = record_at(answer, start, align)?;
            lengths.push(record.bytes.len());
            at = record.next;
        }
        Some(lengths)
    }

    #[test]
    fn a_walk_hands_over_each_record_alone() {
        assert_eq!(walk(&laid_out(&[16]), 8), Some(vec![16]));
        assert_eq!(
            walk(&laid_out(&[16, 24, 8, 40]), 8),
            Some(vec![16, 24, 8, 40])
        );
        assert_eq!(walk(&laid_out(&[12, 20, 7]), 4), Some(vec![12, 20, 7]));
    }

    #[test]
    fn a_distance_that_leads_nowhere_is_refused() {
        let good = laid_out(&[16, 24, 16]);
        for (at, distance, lie) in [
            (0, 12, "not a multiple of 8"),
            (0, 17, "an odd one"),
            (0, 56, "to the end"),
            (0, 64, "past the end"),
            (0, u32::MAX - 7, "backwards, if it were a signed one"),
            (0, u32::MAX, "the largest"),
            (16, 40, "from the second record to the end"),
            (40, 16, "from the last record to the end"),
        ] {
            let mut answer = good.clone();
            answer[at..at + 4].copy_from_slice(&u32::to_ne_bytes(distance));
            assert!(walk(&answer, 8).is_none(), "{lie}");
        }
        assert!(walk(&laid_out(&[12, 8]), 8).is_none(), "a multiple of 4");
        assert!(walk(&laid_out(&[12, 8]), 4).is_some());
        for length in 0..4 {
            assert!(record_at(&good[..length], 0, 8).is_none(), "{length} bytes");
        }
        for at in [good.len() - 3, good.len(), good.len() + 1, usize::MAX] {
            assert!(record_at(&good, at, 8).is_none(), "from byte {at}");
        }
    }

    #[test]
    fn a_number_that_is_not_all_there_is_none() {
        let bytes: Vec<u8> = (1..=9).collect();
        assert_eq!(u32_at(&bytes, 5), Some(u32::from_ne_bytes([6, 7, 8, 9])));
        assert_eq!(u32_at(&bytes, 6), None);
        assert_eq!(u32_at(&bytes, usize::MAX), None);
        let first = [1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(u64_at(&bytes, 0), Some(u64::from_ne_bytes(first)));
        assert_eq!(u64_at(&bytes, 2), None);
        assert_eq!(units(&bytes).count(), 4, "the odd byte is no unit");
    }

    #[cfg(windows)]
    #[test]
    fn a_block_starts_aligned_and_empty_and_can_be_emptied() {
        let mut block = Block::new(64 * 1024);
        assert_eq!((block.size(), block.bytes().len()), (65_536, 65_536));
        assert!(block.as_mut_ptr().addr().is_multiple_of(8));
        assert!(block.bytes().iter().all(|byte| *byte == 0));
        block.0[8191] = u64::MAX;
        assert_eq!(block.bytes()[65_535], 0xFF);
        block.clear();
        assert!(block.bytes().iter().all(|byte| *byte == 0));
    }
}
