//! The table in which the module's own code keeps the names a value has had (its `names.rs`): the
//! names come from a plugin, so none may be slow to find.

use std::cell::Cell;
use std::cmp::Ordering;
use std::rc::Rc;

use geppio_plugin_api::limits;

#[path = "../../module/guest/src/names.rs"]
mod table;

use table::Names;

/// The number of a name, which counts how often one is compared with another.
#[derive(Clone)]
struct Counted {
    number: u32,
    steps: Rc<Cell<usize>>,
}

impl Ord for Counted {
    fn cmp(&self, other: &Self) -> Ordering {
        self.steps.set(self.steps.get() + 1);
        self.number.cmp(&other.number)
    }
}

impl PartialOrd for Counted {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Counted {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Counted {}

/// Looks for the name `number` as the module does, and adds it when it is new; what is known of it
/// is its number.
fn look(names: &mut Names<Counted, u32, u32>, number: &Counted) -> u32 {
    let is = |held: &u32| {
        number.steps.set(number.steps.get() + 1);
        *held == number.number
    };
    if let Some(known) = names.expected(is) {
        return known;
    }
    if let Some(known) = names.find(number) {
        return known;
    }
    names.add(number.clone(), number.number, number.number);
    number.number
}

/// As many names as a value has at most, whatever their numbers: each is found in the steps down a
/// tree. A table by their hashes would pass thousands for names picked to fall in one place.
#[test]
fn no_name_is_slow_to_find_whatever_a_plugin_picks() {
    const MOST: u32 = 3_855;
    let least = 2 * limits::PART_WEIGHT + limits::BLOCK_WEIGHT;
    assert_eq!(limits::VALUE_WEIGHT / least, MOST as usize);
    let picked: [fn(u32) -> u32; 6] = [
        |n| n,
        |n| MOST - n,
        |n| n << 12,
        |n| n << 16,
        |n| n.reverse_bits(),
        |n| n.wrapping_mul(0x9e37_79b9),
    ];
    for (which, pick) in picked.iter().enumerate() {
        let steps = Rc::new(Cell::new(0));
        let mut names = Names::default();
        let mut most = 0;
        // Twice, the second time in another order: none comes where it is expected.
        for n in (0..MOST).chain((0..MOST).rev()) {
            let number = Counted {
                number: pick(n),
                steps: steps.clone(),
            };
            steps.set(0);
            assert_eq!(look(&mut names, &number), pick(n));
            most = most.max(steps.get());
        }
        // To be found missing and then added, it goes down the tree twice.
        assert!(most <= 120, "{which}: {most} steps");
    }
}

/// Objects of the same names in the same order are the common case: one step for each.
#[test]
fn a_name_that_comes_in_the_same_order_again_takes_one_step() {
    let steps = Rc::new(Cell::new(0));
    let mut names = Names::default();
    for object in 0..4 {
        for number in [7, 3, 9] {
            steps.set(0);
            let number = Counted {
                number,
                steps: steps.clone(),
            };
            assert_eq!(look(&mut names, &number), number.number);
            assert!(object == 0 || steps.get() == 1, "{}", steps.get());
        }
    }
    // One left out: the rest is found all the same, and expected again from there.
    let mut taken = Vec::new();
    for number in [7, 9, 7, 3, 9] {
        steps.set(0);
        let number = Counted {
            number,
            steps: steps.clone(),
        };
        assert_eq!(look(&mut names, &number), number.number);
        taken.push(steps.get());
    }
    assert!(taken[1] > 1 && taken[2..] == [1, 1, 1], "{taken:?}");
}
