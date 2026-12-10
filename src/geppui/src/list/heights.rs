//! Row heights and their running sums, in CSS pixels.
//!
//! Uniform rows need nothing but the count and the height. Rows of their own heights keep
//! one height per row and a Fenwick tree of the running sums (doubles, so a hundred
//! thousand rows add up without drift): the top of a row, the row at a given depth and one
//! row's new height each cost a number of steps that grows with the logarithm of the count,
//! and building them is one pass over the rows. Rows of one height but a few keep only those
//! few, sorted, with the running sum of their differences: building them, and the top of a
//! row and the row at a depth, cost in proportion to those few (the last two, to their
//! logarithm), whatever the count; past [`sparse_enough`], they keep one height per row.

/// The heights of a list's rows.
#[derive(Clone, Debug)]
pub(crate) enum Heights {
    /// `count` rows of `height` each.
    Uniform { count: usize, height: f64 },
    /// One height per row and the Fenwick tree of their sums (1-based).
    Varied { heights: Vec<f32>, sums: Vec<f64> },
    /// `count` rows of `height` each but those in `rows` (index and height, by index), and
    /// the running sums of their differences from `height` (`sums[k]`: the rows before the
    /// `k`th).
    Sparse {
        count: usize,
        height: f64,
        rows: Vec<(usize, f64)>,
        sums: Vec<f64>,
    },
}

/// Whether `differ` rows of `count` may be kept apart from the others: up to one in sixteen,
/// and at most 2,048, so that changing one of them, which reads the others, costs little.
pub(crate) fn sparse_enough(differ: usize, count: usize) -> bool {
    differ <= 2048 && differ * 16 <= count.max(16)
}

impl Heights {
    /// `count` rows of `height` each.
    pub fn uniform(count: usize, height: f32) -> Self {
        Self::Uniform {
            count,
            height: f64::from(height.max(1.0)),
        }
    }

    /// Rows of these heights (each at least one pixel), in one pass.
    pub fn varied(heights: Vec<f32>) -> Self {
        let heights: Vec<f32> = heights.into_iter().map(|h| h.max(1.0)).collect();
        let mut sums = vec![0.0; heights.len() + 1];
        for (i, height) in heights.iter().enumerate() {
            let at = i + 1;
            sums[at] += f64::from(*height);
            let parent = at + at.isolate_lowest_one();
            if parent < sums.len() {
                let carried = sums[at];
                sums[parent] += carried;
            }
        }
        Self::Varied { heights, sums }
    }

    /// `count` rows of `height` each but `rows` (index and height; any order, the last of
    /// an index wins, those past the end or at `height` are left out), each at least one
    /// pixel. It costs in proportion to `rows`, or to `count` when too many rows differ to
    /// keep them apart ([`sparse_enough`]).
    pub fn sparse(count: usize, height: f32, rows: Vec<(usize, f32)>) -> Self {
        let height = f64::from(height.max(1.0));
        let mut rows: Vec<(usize, f64)> = rows
            .into_iter()
            .filter(|(index, _)| *index < count)
            .map(|(index, h)| (index, f64::from(h.max(1.0))))
            .collect();
        // Stable, so the last of an index stays last; then keep it alone.
        rows.sort_by_key(|(index, _)| *index);
        let mut kept: Vec<(usize, f64)> = Vec::with_capacity(rows.len());
        for row in rows {
            match kept.last_mut() {
                Some(last) if last.0 == row.0 => *last = row,
                _ => kept.push(row),
            }
        }
        kept.retain(|(_, h)| *h != height);
        if !sparse_enough(kept.len(), count) {
            return Self::spread(count, height, &kept);
        }
        let mut heights = Self::Sparse {
            count,
            height,
            rows: kept,
            sums: Vec::new(),
        };
        heights.resum();
        heights
    }

    /// One height per row: `count` rows of `height` but `rows` (by index).
    fn spread(count: usize, height: f64, rows: &[(usize, f64)]) -> Self {
        let mut each = vec![height as f32; count];
        for (index, h) in rows {
            each[*index] = *h as f32;
        }
        Self::varied(each)
    }

    /// The running sums of a sparse table's differences, after its rows changed.
    fn resum(&mut self) {
        if let Self::Sparse {
            height, rows, sums, ..
        } = self
        {
            sums.clear();
            sums.push(0.0);
            let mut sum = 0.0;
            for (_, h) in rows.iter() {
                sum += *h - *height;
                sums.push(sum);
            }
        }
    }

    /// The number of rows.
    pub fn count(&self) -> usize {
        match self {
            Self::Uniform { count, .. } | Self::Sparse { count, .. } => *count,
            Self::Varied { heights, .. } => heights.len(),
        }
    }

    /// The height of row `index` (zero past the end).
    pub fn height(&self, index: usize) -> f64 {
        match self {
            Self::Uniform { count, height } => {
                if index < *count {
                    *height
                } else {
                    0.0
                }
            }
            Self::Varied { heights, .. } => heights.get(index).map_or(0.0, |h| f64::from(*h)),
            Self::Sparse {
                count,
                height,
                rows,
                ..
            } => match rows.binary_search_by_key(&index, |(i, _)| *i) {
                Ok(at) => rows[at].1,
                Err(_) if index < *count => *height,
                Err(_) => 0.0,
            },
        }
    }

    /// The sum of the heights of the rows before `index`: the row's top.
    pub fn top(&self, index: usize) -> f64 {
        match self {
            Self::Uniform { count, height } => index.min(*count) as f64 * height,
            Self::Varied { sums, .. } => {
                let mut at = index.min(sums.len() - 1);
                let mut sum = 0.0;
                while at > 0 {
                    sum += sums[at];
                    at &= at - 1;
                }
                sum
            }
            Self::Sparse {
                count,
                height,
                rows,
                sums,
            } => {
                let index = index.min(*count);
                let before = rows.partition_point(|(i, _)| *i < index);
                index as f64 * height + sums[before]
            }
        }
    }

    /// The height of all the rows.
    pub fn total(&self) -> f64 {
        self.top(self.count())
    }

    /// The row that covers the depth `y` from the top (the last row at or past the end,
    /// the first above it); none without rows.
    pub fn at(&self, y: f64) -> Option<usize> {
        let count = self.count();
        if count == 0 {
            return None;
        }
        let row = match self {
            Self::Uniform { height, .. } => (y.max(0.0) / height).floor() as usize,
            Self::Varied { sums, .. } => {
                // The largest prefix whose sum stays at or below `y`.
                let mut at = 0;
                let mut rest = y.max(0.0);
                let mut step = (sums.len() - 1).next_power_of_two();
                while step > 0 {
                    let next = at + step;
                    if next < sums.len() && sums[next] <= rest {
                        at = next;
                        rest -= sums[next];
                    }
                    step /= 2;
                }
                at
            }
            Self::Sparse {
                height, rows, sums, ..
            } => {
                let y = y.max(0.0);
                // The rows of their own height whose top is at or above `y`: their tops grow
                // with their index.
                let top = |k: usize| rows[k].0 as f64 * height + sums[k];
                let (mut low, mut high) = (0, rows.len());
                while low < high {
                    let middle = (low + high) / 2;
                    if top(middle) <= y {
                        low = middle + 1;
                    } else {
                        high = middle;
                    }
                }
                match low.checked_sub(1) {
                    None => (y / height).floor() as usize,
                    Some(k) => {
                        let (index, own) = rows[k];
                        let end = top(k) + own;
                        if y < end {
                            index
                        } else {
                            index + 1 + ((y - end) / height).floor() as usize
                        }
                    }
                }
            }
        };
        Some(row.min(count - 1))
    }

    /// Changes the height of row `index` (each at least one pixel); returns the change.
    /// Uniform rows keep theirs.
    pub fn set(&mut self, index: usize, height: f32) -> f64 {
        if let Self::Sparse {
            count,
            height: usual,
            rows,
            ..
        } = self
        {
            if index >= *count {
                return 0.0;
            }
            let new = f64::from(height.max(1.0));
            let found = rows.binary_search_by_key(&index, |(i, _)| *i);
            let old = found.map_or(*usual, |at| rows[at].1);
            if new == old {
                return 0.0;
            }
            match found {
                Ok(at) if new == *usual => {
                    rows.remove(at);
                }
                Ok(at) => rows[at].1 = new,
                Err(at) => rows.insert(at, (index, new)),
            }
            if sparse_enough(rows.len(), *count) {
                self.resum();
            } else {
                *self = Self::spread(*count, *usual, rows);
            }
            return new - old;
        }
        let Self::Varied { heights, sums } = self else {
            return 0.0;
        };
        let Some(old) = heights.get_mut(index) else {
            return 0.0;
        };
        let height = height.max(1.0);
        let delta = f64::from(height) - f64::from(*old);
        if delta == 0.0 {
            return 0.0;
        }
        *old = height;
        let mut at = index + 1;
        while at < sums.len() {
            sums[at] += delta;
            at += at.isolate_lowest_one();
        }
        delta
    }
}

#[cfg(test)]
mod tests {
    use super::Heights;

    #[test]
    fn uniform_rows_are_arithmetic() {
        let h = Heights::uniform(100_000, 24.0);
        assert_eq!(h.total(), 2_400_000.0);
        assert_eq!(h.top(10), 240.0);
        assert_eq!(h.at(239.9), Some(9));
        assert_eq!(h.at(240.0), Some(10));
        assert_eq!(h.at(1e12), Some(99_999));
        assert_eq!(Heights::uniform(0, 24.0).at(0.0), None);
    }

    #[test]
    fn varied_rows_sum_and_search_like_a_scan() {
        let heights: Vec<f32> = (0..1_000).map(|i| 10.0 + (i % 7) as f32 * 3.0).collect();
        let mut h = Heights::varied(heights.clone());
        let mut top = 0.0;
        for (i, height) in heights.iter().enumerate() {
            assert_eq!(h.top(i), top, "top of {i}");
            assert_eq!(h.at(top), Some(i), "row at the top of {i}");
            assert_eq!(h.at(top + f64::from(*height) - 0.5), Some(i));
            top += f64::from(*height);
        }
        assert_eq!(h.total(), top);
        assert_eq!(h.set(500, 100.0), 100.0 - f64::from(heights[500]));
        assert_eq!(h.top(501) - h.top(500), 100.0);
        assert_eq!(h.total(), top + 100.0 - f64::from(heights[500]));
        assert_eq!(
            h.set(500, 100.0),
            0.0,
            "an unchanged height changes nothing"
        );
    }

    /// The table of `count` rows of 24px but `own`, as a sparse one and as one height per
    /// row.
    fn both(count: usize, own: &[(usize, f32)]) -> (Heights, Heights) {
        let mut each = vec![24.0; count];
        for (index, height) in own {
            each[*index] = *height;
        }
        (
            Heights::sparse(count, 24.0, own.to_vec()),
            Heights::varied(each),
        )
    }

    #[track_caller]
    fn agree(sparse: &Heights, varied: &Heights) {
        assert_eq!(sparse.count(), varied.count());
        assert_eq!(sparse.total(), varied.total());
        for i in 0..=varied.count() {
            assert_eq!(sparse.height(i), varied.height(i), "height of {i}");
            assert_eq!(sparse.top(i), varied.top(i), "top of {i}");
        }
        let mut y = -3.0;
        while y < varied.total() + 30.0 {
            assert_eq!(sparse.at(y), varied.at(y), "the row at {y}");
            y += 0.5;
        }
    }

    #[test]
    fn rows_of_one_height_but_a_few_sum_and_search_as_every_row_does() {
        let (sparse, varied) = both(300, &[(0, 76.0), (1, 10.0), (150, 28.0), (299, 40.0)]);
        agree(&sparse, &varied);
        let (sparse, varied) = both(300, &[]);
        agree(&sparse, &varied);
        assert_eq!(Heights::sparse(0, 24.0, vec![(0, 50.0)]).at(0.0), None);
        // The last of an index wins; one past the end, and one at the usual height, are none.
        let h = Heights::sparse(10, 24.0, vec![(3, 50.0), (3, 30.0), (12, 99.0), (5, 24.0)]);
        assert_eq!((h.height(3), h.height(5), h.total()), (30.0, 24.0, 246.0));
    }

    #[test]
    fn a_row_of_one_height_but_a_few_changes_alone() {
        let (mut sparse, _) = both(300, &[(150, 28.0)]);
        assert_eq!(sparse.set(10, 76.0), 52.0);
        assert_eq!(sparse.set(150, 24.0), -4.0, "back to the usual height");
        assert_eq!(sparse.set(150, 24.0), 0.0);
        assert_eq!(sparse.set(400, 50.0), 0.0, "past the end");
        let (_, varied) = both(300, &[(10, 76.0)]);
        agree(&sparse, &varied);
        let Heights::Sparse { rows, .. } = &sparse else {
            panic!("still sparse");
        };
        assert_eq!(
            rows.len(),
            1,
            "a row back at the usual height is kept no more"
        );
    }

    #[test]
    fn rows_that_mostly_differ_keep_one_height_each() {
        // One in ten rows of 300 differ: more than one in sixteen.
        let own: Vec<(usize, f32)> = (0..30).map(|i| (i * 10, 40.0)).collect();
        let (sparse, varied) = both(300, &own);
        assert!(matches!(sparse, Heights::Varied { .. }));
        agree(&sparse, &varied);
        // A sparse table whose rows come to differ becomes one height per row.
        let (mut grown, _) = both(300, &own[..18]);
        assert!(matches!(grown, Heights::Sparse { .. }));
        for (index, height) in &own[18..] {
            grown.set(*index, *height);
        }
        assert!(matches!(grown, Heights::Varied { .. }));
        agree(&grown, &varied);
    }
}
