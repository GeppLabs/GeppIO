//! The splitter's model: the size of the pane it controls, within its limits, in CSS
//! pixels. Pure: no UI framework.

/// The size of the pane a splitter controls and its limits, CSS pixels. Every change keeps
/// the size within `min..=max`; each operation says whether the size changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitSize {
    size: f32,
    min: f32,
    max: f32,
    default: Option<f32>,
}

impl SplitSize {
    /// A pane of `size` within `min..=max` (a `max` below `min` counts as `min`).
    pub fn new(size: f32, min: f32, max: f32) -> Self {
        let mut split = Self {
            size: 0.0,
            min,
            max: max.max(min),
            default: None,
        };
        split.set(size);
        split
    }

    /// With the size [`SplitSize::reset`] returns to.
    pub fn with_default(mut self, default: f32) -> Self {
        self.default = Some(default);
        self
    }

    /// The size.
    pub fn size(&self) -> f32 {
        self.size
    }

    /// The limits, smallest and largest.
    pub fn limits(&self) -> (f32, f32) {
        (self.min, self.max)
    }

    /// The default size, if there is one.
    pub fn default_size(&self) -> Option<f32> {
        self.default
    }

    /// New limits (a `max` below `min` counts as `min`), the size kept within them.
    pub fn set_limits(&mut self, min: f32, max: f32) -> bool {
        self.min = min;
        self.max = max.max(min);
        self.set(self.size)
    }

    /// The size `size`, kept within the limits.
    pub fn set(&mut self, size: f32) -> bool {
        let size = if size.is_finite() { size } else { self.min };
        let size = size.clamp(self.min, self.max);
        let changed = size != self.size;
        self.size = size;
        changed
    }

    /// The size changed by `delta`.
    pub fn step(&mut self, delta: f32) -> bool {
        self.set(self.size + delta)
    }

    /// The smallest size.
    pub fn to_min(&mut self) -> bool {
        self.set(self.min)
    }

    /// The largest size.
    pub fn to_max(&mut self) -> bool {
        self.set(self.max)
    }

    /// The default size; nothing without one.
    pub fn reset(&mut self) -> bool {
        match self.default {
            Some(default) => self.set(default),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SplitSize;

    #[test]
    fn the_size_stays_within_its_limits() {
        let mut s = SplitSize::new(500.0, 100.0, 400.0).with_default(250.0);
        assert_eq!(s.size(), 400.0, "a size past the end starts at the end");
        assert!(!s.step(10.0), "nothing past the largest size");
        assert!(s.step(-50.0));
        assert_eq!(s.size(), 350.0);
        assert!(s.to_min());
        assert!(!s.to_min(), "already there: nothing changes");
        assert!(s.reset());
        assert_eq!(s.size(), 250.0);
        assert!(s.set_limits(300.0, 600.0));
        assert_eq!(s.size(), 300.0, "new limits move the size inside them");
        assert!(!s.set(f32::NAN), "not a number counts as the smallest size");
        assert_eq!(s.size(), 300.0);
        assert_eq!(SplitSize::new(50.0, 80.0, 10.0).limits(), (80.0, 80.0));
        assert!(
            !SplitSize::new(10.0, 0.0, 20.0).reset(),
            "no default, no reset"
        );
    }
}
