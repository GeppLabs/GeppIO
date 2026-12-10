//! The arithmetic of a timed run, free of any clock or application: percentiles, the frames
//! an application drew of its own accord around a timed command, and the plan that keeps a
//! scroll scenario inside its range and the check that each command moved by its pages.

/// The `p`-th percentile (1 to 100) of `samples` by the nearest rank: the smallest sample
/// that at least `p` percent of the samples do not exceed. Of 50 samples, p50 is the 25th
/// smallest, p95 the 48th; of 10, p50 is the 5th. `None` without samples.
pub fn percentile(samples: &[u64], p: u32) -> Option<u64> {
    if samples.is_empty() || !(1..=100).contains(&p) {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let rank = (u64::from(p) * sorted.len() as u64).div_ceil(100);
    sorted
        .get(usize::try_from(rank).ok()?.checked_sub(1)?)
        .copied()
}

/// p50, p95 and the largest of a scenario's samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    pub count: usize,
    pub p50: u64,
    pub p95: u64,
    pub max: u64,
}

/// The summary of `samples`; `None` without samples.
pub fn summary(samples: &[u64]) -> Option<Summary> {
    Some(Summary {
        count: samples.len(),
        p50: percentile(samples, 50)?,
        p95: percentile(samples, 95)?,
        max: samples.iter().copied().max()?,
    })
}

/// The frames a timed command's own pointer moves draw outside its samples, as the channel
/// runs it (`src/geppio/src/channel/measure.rs`): `measure` none; `wheel` one, after the
/// pointer moved over its target; `drag` two, after the press and after the release.
pub const KEYS_FIXED: u64 = 0;
pub const WHEEL_FIXED: u64 = 1;
pub const DRAG_FIXED: u64 = 2;

/// The frames the application drew of its own accord while a timed command ran: the frames
/// between two `stats` readings around it (`before`, `after`) less those the command itself
/// accounts for, which are one draw before the clock of each of its `steps`, the `painted`
/// frames inside its samples, and the `fixed` frames of its own pointer moves (one after a
/// wheel's move over its target; two for a drag, after the press and after the release).
/// Zero when every input drew only what its step drew; a negative number means the readings
/// do not add up and is reported as it is.
pub fn own_frames(before: u64, after: u64, steps: u64, painted: u64, fixed: u64) -> i64 {
    let drawn = i128::from(after) - i128::from(before);
    let accounted = i128::from(steps) + i128::from(painted) + i128::from(fixed);
    i64::try_from(drawn - accounted).unwrap_or(i64::MIN)
}

/// How many whole pages of `page` pixels fit in `room` pixels left below the view, keeping
/// one pixel short of the end so that no step reaches past it.
pub fn pages_within(room: f64, page: u32) -> u32 {
    if page == 0 || !room.is_finite() || room <= 1.0 {
        return 0;
    }
    let pages = ((room - 1.0) / f64::from(page)).floor();
    if pages >= f64::from(u32::MAX) {
        u32::MAX
    } else {
        pages as u32
    }
}

/// Whether a list whose position went down by `moved` pixels moved by exactly `pages` pages
/// of `page` pixels (negative pages go up), within a pixel of rounding.
pub fn moved_by_pages(moved: f64, pages: i32, page: u32) -> bool {
    moved.is_finite() && (moved - f64::from(pages) * f64::from(page)).abs() <= 1.0
}

/// The wheel commands of a scroll scenario that can move at most `capacity` pages down from
/// where it starts: `warmup` steps then `measured` steps, each a run of pages (positive down,
/// negative up). It goes down as far as the range allows, then back up, and so on, so no step
/// goes past either end. `None` when not even one page fits.
pub fn scroll_plan(capacity: u32, warmup: u32, measured: u32) -> Option<(Vec<i32>, Vec<i32>)> {
    if capacity == 0 {
        return None;
    }
    let mut at: u32 = 0;
    let mut down = true;
    let mut phase = |steps: u32| {
        let mut runs = Vec::new();
        let mut left = steps;
        while left > 0 {
            let room = if down { capacity - at } else { at };
            if room == 0 {
                down = !down;
                continue;
            }
            let run = room.min(left);
            left -= run;
            let signed = i32::try_from(run).unwrap_or(i32::MAX);
            if down {
                at += run;
                runs.push(signed);
            } else {
                at -= run;
                runs.push(-signed);
            }
        }
        runs
    };
    let first = phase(warmup);
    let second = phase(measured);
    Some((first, second))
}
