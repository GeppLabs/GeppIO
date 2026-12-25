//! The line by itself, with numbers for its blocks and for what is made of them. What may wait for
//! ever does so on a thread that its test does not wait for.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Instant;

use super::super::tests::fake::{LATE, in_time};
use super::*;

/// A thread begins to wait at the line.
pub(super) fn asleep<B, R>(mut state: MutexGuard<'_, State<B, R>>) -> MutexGuard<'_, State<B, R>> {
    state.asleep += 1;
    state
}

/// It has the line again.
pub(super) fn awake<B, R>(mut state: MutexGuard<'_, State<B, R>>) -> MutexGuard<'_, State<B, R>> {
    state.asleep -= 1;
    state
}

/// Goes on once another thread waits at `line`, which it does unless it sent something first.
fn until_one_waits<B, R, T>(line: &Line<B, R>, sent: &mpsc::Receiver<T>) {
    let late = Instant::now() + LATE;
    while line.lock().asleep == 0 {
        assert!(sent.try_recv().is_err(), "it went on");
        assert!(Instant::now() < late, "nobody waits");
        std::thread::yield_now();
    }
    assert!(sent.try_recv().is_err(), "it went on");
}

/// What each block makes when it comes from `take`: itself, told into `told`.
fn read(line: &Line<usize, usize>, number: usize, told: &mut Vec<usize>) {
    line.put(number, number, 0, |made| told.push(made));
}

#[test]
fn what_was_made_is_told_in_the_order_the_blocks_were_given_in() {
    let line = Line::new(2, usize::MAX);
    for block in 0..4 {
        line.give(block).unwrap();
    }
    for number in 0..4 {
        assert_eq!(line.take(), Some((number, number)));
    }
    let mut told = Vec::new();
    read(&line, 2, &mut told);
    read(&line, 1, &mut told);
    assert!(told.is_empty(), "the first one is not read yet");
    read(&line, 0, &mut told);
    assert_eq!(told, [0, 1, 2]);
    // The numbers go on.
    line.give(4).unwrap();
    assert_eq!(line.take(), Some((4, 4)));
    read(&line, 4, &mut told);
    read(&line, 3, &mut told);
    assert_eq!(told, [0, 1, 2, 3, 4]);
}

/// Many blocks through readers that end in any order: each is told once, in its place, and no more
/// than two wait for each reader at any moment.
#[test]
fn no_more_than_two_blocks_wait_for_each_reader() {
    in_time(|| {
        const BLOCKS: usize = 3_000;
        for readers in [1, 2, 4] {
            let line = Line::new(readers, usize::MAX);
            let (told, most) = (Mutex::new(Vec::new()), AtomicUsize::new(0));
            let look = || most.fetch_max(line.lock().waiting.len(), Ordering::SeqCst);
            std::thread::scope(|scope| {
                for reader in 0..readers {
                    let (line, told) = (&line, &told);
                    scope.spawn(move || {
                        while let Some((number, block)) = line.take() {
                            for _ in 0..(block * 7 + reader) % 5 {
                                std::thread::yield_now();
                            }
                            line.put(number, block, 0, |block| told.lock().unwrap().push(block));
                        }
                    });
                }
                for block in 0..BLOCKS {
                    line.give(block).unwrap();
                    look();
                }
                line.close();
            });
            assert_eq!(told.into_inner().unwrap(), Vec::from_iter(0..BLOCKS));
            assert!(most.into_inner() <= 2 * readers);
        }
    });
}

#[test]
fn the_walk_waits_for_room() {
    let line = Arc::new(Line::<usize, usize>::new(2, usize::MAX));
    let (gave, given) = mpsc::channel();
    let walk = line.clone();
    std::thread::spawn(move || {
        for block in 0..5 {
            walk.give(block).unwrap();
            gave.send(block).unwrap();
        }
    });
    for block in 0..4 {
        assert_eq!(given.recv_timeout(LATE), Ok(block));
    }
    // Four wait already.
    until_one_waits(&line, &given);
    assert_eq!(line.take(), Some((0, 0)));
    assert_eq!(given.recv_timeout(LATE), Ok(4));
}

/// Once the blocks that were read have all the matches that the search gives, no other is wanted,
/// also while an earlier block keeps them from being told.
#[test]
fn the_walk_waits_once_enough_was_found() {
    let line = Arc::new(Line::new(2, 10));
    for block in 0..2 {
        line.give(block).unwrap();
        line.take().unwrap();
    }
    line.put(1, 1, 9, |_| unreachable!("the first one is not read yet"));
    line.give(2).expect("one is missing");
    line.take().unwrap();
    line.put(2, 2, 1, |_| unreachable!("the first one is not read yet"));
    let (gave, given) = mpsc::channel();
    let walk = line.clone();
    let thread = std::thread::spawn(move || {
        let given = walk.give(3);
        drop(walk);
        gave.send(given).unwrap();
    });
    // Enough was found.
    until_one_waits(&line, &given);
    line.close();
    assert_eq!(given.recv_timeout(LATE), Ok(Err(Halt::Stop)));
    thread.join().unwrap();
    let line = Arc::into_inner(line).expect("nobody else has it");
    assert_eq!(line.rest().collect::<Vec<_>>(), [1, 2], "in their order");
}

/// What waits at a line that closes is still read, and nothing else goes in.
#[test]
fn a_closed_line_takes_nothing_in() {
    let line = Line::<_, usize>::new(1, usize::MAX);
    line.give(0).unwrap();
    line.give(1).unwrap();
    line.close();
    assert_eq!(line.give(2), Err(Halt::Stop));
    assert_eq!(line.take(), Some((0, 0)));
    assert_eq!(line.take(), Some((1, 1)));
    assert_eq!(line.take(), None);
    assert_eq!(line.rest().count(), 0, "neither was read to its end");
}

/// A reader that waits for a block and a walk that waits for room go on when the line closes.
#[test]
fn nobody_waits_at_a_line_that_closed() {
    let new = || Arc::new(Line::<usize, usize>::new(1, usize::MAX));
    let (empty, full) = (new(), new());
    full.give(0).unwrap();
    full.give(1).unwrap();
    let (left, leaves) = mpsc::channel();
    let (reader, walk, ended) = (empty.clone(), full.clone(), left.clone());
    std::thread::spawn(move || ended.send(reader.take().is_none()));
    std::thread::spawn(move || left.send(walk.give(2).is_err()));
    until_one_waits(&empty, &leaves);
    until_one_waits(&full, &leaves);
    empty.close();
    assert_eq!(leaves.recv_timeout(LATE), Ok(true));
    full.close();
    assert_eq!(leaves.recv_timeout(LATE), Ok(true));
}
