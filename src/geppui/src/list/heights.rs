//! Row heights and their running sums, in CSS pixels.
//!
//! Uniform rows need nothing but the count and the height. Rows of their own heights keep
//! one height per row and a Fenwick tree of the running sums (doubles, so a hundred
//! thousand rows add up without drift): the top of a row, the row at a given depth and one
//! row's new height each cost a number of steps that grows with the logarithm of the count,
//! and building them is one pass over the rows.

/// The heights of a list's rows.
#[derive(Clone, Debug)]
pub(crate) enum Heights {
    /// `count` rows of `height` each.
    Uniform { count: usize, height: f64 },
    /// One height per row and the Fenwick tree of their sums (1-based).
    Varied { heights: Vec<f32>, sums: Vec<f64> },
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

    /// The number of rows.
    pub fn count(&self) -> usize {
        match self {
            Self::Uniform { count, .. } => *count,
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
        };
        Some(row.min(count - 1))
    }

    /// Changes the height of row `index` (each at least one pixel); returns the change.
    pub fn set(&mut self, index: usize, height: f32) -> f64 {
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
}
