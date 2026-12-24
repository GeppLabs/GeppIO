//! The Explorer's scenarios of a large project: a folder of 20,000 files listed, from the
//! click to the first frame that shows its result, then scrolled one page per wheel step;
//! a file created and renamed in that folder, each to the first frame that shows it there;
//! the process's memory with about 25,000 and 100,000 nodes held, against an empty project;
//! and the Explorer at its ceiling, about 300,000 rows.
use std::path::Path;

use serde_json::Value;

use super::{Run, drive, fixtures, numbers, shown};
use crate::{
    Failure,
    cases::{element_named, experience_code, write_name},
    launch::{Launch, Prepare},
    measuring::Reached,
    session::Session,
};

/// The state's field that says where the Explorer's tree is in its range.
pub(super) const EXPLORER_TREE: &str = "explorerTree";

pub(super) fn project(prepare: Prepare) -> Launch {
    Launch {
        prepare: Some(prepare),
        ..Launch::PLAIN
    }
}

/// Clicks the row of folder `name`.
pub(super) fn click_row(s: &mut Session, name: &str) -> Result<(), Failure> {
    let tree = s.tree()?;
    let row = element_named(&tree, "explorer-tree-row-", name)
        .ok_or_else(|| Failure::new(format!("the Explorer shows no {name}")))?;
    s.click(&row)
}

/// Waits until the Explorer is at rest with `rows` rows, by the tree's own count (the state
/// lists the first rows only), and no refusal.
pub(super) fn rows(s: &mut Session, what: &str, rows: usize) -> Result<Value, Failure> {
    s.wait_for(&format!("{what}: {rows} rows"), |st| {
        st["explorer"]["busy"] == Value::Bool(false)
            && st["explorer"]["error"].is_null()
            && st[EXPLORER_TREE]["rows"] == rows
    })
}

/// T2: the folder `big` of 20,000 files opened with a click, at rest: the time from the
/// click to the end of the listing (`list_noted_us`) and to the end of the first frame painted
/// after it (`list_us`), with the frames to that one (`list_frames`) and the longest of them
/// (`list_longest_frame_us`); then the tree scrolled one page per wheel step over its rows.
pub fn folder(executable: &Path) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = drive::open(executable, project(fixtures::explorer_folder), &mut run)?;
    experience_code(&mut s)?;
    drive::open_folder(&mut s, 1)?;
    let total = fixtures::FOLDER_FILES + 2;
    let tree = s.tree()?;
    let row = element_named(&tree, "explorer-tree-row-", "big")
        .ok_or_else(|| Failure::new("the Explorer shows no big"))?;
    drive::at_rest(&mut s, &mut run, "before the listing")?;
    s.click(&row)?;
    let reached = shown::shown(&mut s, "explorer")?;
    rows(&mut s, "big listed", total)?;
    shown::read_reached(&mut run, ["list_us", "list_noted_us"], &reached);
    shown::read(&mut run, "list_frames", reached.frames);
    shown::read(&mut run, "list_longest_frame_us", reached.longest_frame_us);
    run.notes.push(format!(
        "{} empty files in one folder; list_us: from the click on the folder to the end of \
         the first frame painted after the listing ended, with the frames to it and the \
         longest of them; list_noted_us: to the end of the listing; then {total} rows scrolled",
        fixtures::FOLDER_FILES
    ));
    let follow = drive::Follow::State {
        field: EXPLORER_TREE,
        rows: "explorer-tree-row-",
        count: total,
    };
    drive::scroll(
        &mut s,
        &mut run,
        "explorer-tree",
        follow,
        drive::Pointer::Centre,
    )?;
    s.close()?;
    Ok(run)
}

/// Does `change`, as another program, right before what is timed. When the tree followed the disk
/// by itself before that begins, its time would count as that one's: the run fails.
fn unfollowed(
    s: &mut Session,
    change: impl FnOnce(&Session) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let before = s.state()?;
    change(s)?;
    let after = s.state()?;
    let found = |state: &Value| state[EXPLORER_TREE]["foundUs"].as_u64();
    if found(&before).is_none() || found(&before) != found(&after) {
        return Err(Failure::new("the tree followed the change by itself"));
    }
    Ok(())
}

/// Writes `name` in the form that the button `action` opens, submits it at rest, right after
/// another program did what `outside` does, and waits until `total` rows show it: the first frame
/// painted after the write ended.
fn write_at_rest(
    s: &mut Session,
    run: &mut Run,
    (action, name): (&str, &str),
    total: usize,
    outside: impl FnOnce() -> std::io::Result<()>,
) -> Result<Reached, Failure> {
    write_name(s, action, name)?;
    drive::at_rest(s, run, "before the write")?;
    unfollowed(s, |_| {
        outside().map_err(|e| Failure::new(format!("before {name}: {e}")))
    })?;
    s.click("explorer-name-submit")?;
    let reached = shown::shown(s, "explorer")?;
    rows(s, name, total)?;
    s.wait_idle()?;
    let tree = s.tree()?;
    if element_named(&tree, "explorer-tree-row-", name).is_none() {
        return Err(Failure::new(format!("the Explorer shows no {name}")));
    }
    Ok(reached)
}

/// Per sample, a file created in the folder `big` of 20,000 files, at rest: from the click
/// that submits its name to the end of the first frame painted after the write ended; then
/// the file renamed, timed the same way (reading `rename_us`). At the end, one file created
/// right after another program wrote in the folder, which is listed again before the write
/// (reading `create_after_change_us`): so soon that the tree has not followed the disk by itself.
/// The names sort before every other file's, so the folder's row stays on screen.
pub fn create(executable: &Path) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = drive::open(executable, project(fixtures::explorer_folder), &mut run)?;
    experience_code(&mut s)?;
    drive::open_folder(&mut s, 1)?;
    let folded = 2;
    let mut total = folded + fixtures::FOLDER_FILES;
    click_row(&mut s, "big")?;
    rows(&mut s, "big listed", total)?;
    for index in 0..shown::ASIDE + shown::MEASURED {
        total += 1;
        let new = ("explorer-new-file", &*format!("a{index}.txt"));
        let reached = write_at_rest(&mut s, &mut run, new, total, || Ok(()))?;
        shown::sample(&mut run, index, &reached);
        let renamed = ("explorer-rename", &*format!("b{index}.txt"));
        let reached = write_at_rest(&mut s, &mut run, renamed, total, || Ok(()))?;
        if index >= shown::ASIDE {
            shown::read_reached(&mut run, ["rename_us", "rename_noted_us"], &reached);
        }
        // The cursor is on the file: folding and unfolding the folder brings it back there.
        click_row(&mut s, "big")?;
        rows(&mut s, "big folded", folded)?;
        click_row(&mut s, "big")?;
        rows(&mut s, "big open again", total)?;
    }
    let outside = s
        .project_file("big/c.txt")
        .ok_or_else(|| Failure::new("the scenario has no project"))?;
    total += 2;
    let new = ("explorer-new-file", "a.txt");
    let write = || std::fs::write(outside, "");
    let reached = write_at_rest(&mut s, &mut run, new, total, write)?;
    let names = ["create_after_change_us", "create_after_change_noted_us"];
    shown::read_reached(&mut run, names, &reached);
    run.notes.push(format!(
        "a folder of {} empty files; samples from the click that submits a new file's name to \
         the end of the first frame painted after the write ended; rename_us: the same for \
         the file's new name; create_after_change_us: one creation after another program \
         wrote in the folder; *noted_us: to the end of the write",
        fixtures::FOLDER_FILES
    ));
    s.close()?;
    Ok(run)
}

/// The private bytes and the working set at rest, as readings named after `what`.
fn memory(s: &mut Session, run: &mut Run, what: Readings) -> Result<(), Failure> {
    let stats = drive::at_rest(s, run, "before the memory was read")?;
    run.readings.push((what.0, vec![stats.private_bytes]));
    run.readings.push((what.1, vec![stats.working_set_bytes]));
    Ok(())
}

/// The names of a private-bytes reading and of its working set.
type Readings = (&'static str, &'static str);

/// T5: GeppIO Code with an empty project open; then, in a new launch, with the memory
/// project open, one of its folders unfolded (about 25,000 nodes held) and then all of them
/// (about 100,000): the private bytes and the working set at rest each time.
pub fn memory_held(executable: &Path) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = drive::open(executable, project(fixtures::empty), &mut run)?;
    experience_code(&mut s)?;
    drive::open_folder(&mut s, 0)?;
    memory(
        &mut s,
        &mut run,
        ("private_bytes_empty", "working_set_empty"),
    )?;
    s.close()?;
    let mut s = drive::open(executable, project(fixtures::explorer_memory), &mut run)?;
    experience_code(&mut s)?;
    drive::open_folder(&mut s, fixtures::MEMORY_FOLDERS)?;
    let folders = fixtures::MEMORY_FOLDERS;
    let one = 1 + folders + fixtures::MEMORY_FILES;
    // The last folder first: the others stay above it, in view.
    click_row(&mut s, &format!("d{}", folders - 1))?;
    rows(&mut s, "one folder open", one)?;
    memory(&mut s, &mut run, ("private_bytes_one", "working_set_one"))?;
    for index in (0..folders - 1).rev() {
        click_row(&mut s, &format!("d{index}"))?;
        let open = folders - index;
        rows(
            &mut s,
            &format!("d{index} open"),
            1 + folders + open * fixtures::MEMORY_FILES,
        )?;
    }
    let all = 1 + folders + folders * fixtures::MEMORY_FILES;
    memory(&mut s, &mut run, ("private_bytes_all", "working_set_all"))?;
    s.close()?;
    run.notes.push(format!(
        "an empty project; then {folders} folders of {} empty files: {one} nodes held with \
         one open, {all} with all",
        fixtures::MEMORY_FILES
    ));
    Ok(run)
}

/// The files another program makes in a folder of `t-explorer-ceiling` before a refresh. Two
/// changed rows have the whole folder read again; one alone would not.
pub const CHANGED: usize = 2;

/// Where those files sort in their folder.
#[derive(Clone, Copy)]
pub enum Place {
    /// One before the folder's own files and one after them: what changed shows at once.
    Ends,
    /// Side by side, halfway through them: what changed shows only after every name of the
    /// folder was compared.
    Middle,
}

/// The files of round `round` at `place` of folder `folder`, one of [`fixtures::CEILING_FILES`].
pub fn made(folder: usize, place: Place, round: usize) -> [String; CHANGED] {
    match place {
        Place::Ends => [format!("a{round}.txt"), format!("z{round}.txt")],
        Place::Middle => {
            let files = fixtures::CEILING_FILES[folder];
            let mut stems: Vec<String> = (0..files).map(fixtures::empty_stem).collect();
            stems.sort_unstable();
            // A hyphen sorts before the dot of the name's ending.
            ["a", "b"].map(|which| format!("{}-{round}{which}.txt", stems[files / 2]))
        }
    }
}

/// What a listing did to the interface: the first frame painted after it ended, and how long
/// the tree held the interface's thread to follow it, in microseconds: for the change, for the
/// folders' progress rows, and the longest at once. It does so between frames, so no frame's
/// time holds it.
struct Arrived {
    reached: Reached,
    change_us: u64,
    progress_us: u64,
    stop_us: u64,
}

/// The readings of an [`Arrived`], all of them named after `$what`.
macro_rules! arrived {
    ($what:literal) => {
        [
            concat!($what, "_us"),
            concat!($what, "_noted_us"),
            concat!($what, "_tree_us"),
            concat!($what, "_tree_change_us"),
            concat!($what, "_tree_stop_us"),
            concat!($what, "_longest_frame_us"),
        ]
    };
}

impl Arrived {
    /// All the tree took: the change and the progress rows.
    fn tree_us(&self) -> u64 {
        self.change_us + self.progress_us
    }

    /// Keeps it in the readings [`arrived!`] names: the time to the frame that shows it and to
    /// the listing's end, all the tree took, the change alone, its longest stop and the longest
    /// frame.
    fn read(&self, run: &mut Run, names: [&'static str; 6]) {
        let [first, noted, tree, change, stop, longest] = names;
        shown::read_reached(run, [first, noted], &self.reached);
        shown::read(run, tree, self.tree_us());
        shown::read(run, change, self.change_us);
        shown::read(run, stop, self.stop_us);
        shown::read(run, longest, self.reached.longest_frame_us);
    }
}

/// Asks for a listing with `ask`, at rest, and waits for the first frame painted after it ended
/// and for the `total` rows it leaves.
fn arrive(
    s: &mut Session,
    run: &mut Run,
    total: usize,
    ask: impl FnOnce(&mut Session) -> Result<(), Failure>,
) -> Result<Arrived, Failure> {
    drive::at_rest(s, run, "before the listing")?;
    let before = s.state()?;
    ask(s)?;
    let reached = shown::shown(s, "explorer")?;
    let after = rows(s, "listed", total)?;
    let took = |state: &Value, what: &str| {
        let us = state[EXPLORER_TREE][what].as_u64();
        us.ok_or_else(|| Failure::new(format!("the state does not say the tree's {what}")))
    };
    let grew = |sum: &str| {
        let (before, after) = (took(&before, sum)?, took(&after, sum)?);
        after
            .checked_sub(before)
            .ok_or_else(|| Failure::new(format!("the tree's {sum} went from {before} to {after}")))
    };
    let arrived = Arrived {
        reached,
        change_us: grew("syncUs")?,
        progress_us: grew("progressUs")?,
        stop_us: took(&after, "longestStopUs")?,
    };
    if arrived.change_us == 0 || arrived.stop_us == 0 {
        return Err(Failure::new("the tree took no time to follow the listing"));
    }
    Ok(arrived)
}

/// Does what `change` does, as another program, and refreshes the Explorer, which then shows
/// `total` rows. The refresh comes at once, at rest, so that the tree has not followed the disk
/// by itself.
fn refresh_after(
    s: &mut Session,
    run: &mut Run,
    total: usize,
    change: impl FnOnce(&Session) -> Result<(), Failure>,
) -> Result<Arrived, Failure> {
    arrive(s, run, total, |s| {
        unfollowed(s, change)?;
        s.click("explorer-refresh")
    })
}

/// [`refresh_after`] the files of round `round` were made at `place` ([`made`]) in each of
/// `folders`.
fn refresh_changed(
    s: &mut Session,
    run: &mut Run,
    (folders, place, round): (&[usize], Place, usize),
    total: usize,
) -> Result<Arrived, Failure> {
    refresh_after(s, run, total, |s| {
        for folder in folders {
            for name in &made(*folder, place, round) {
                let path = s
                    .project_file(&format!("d{folder}/{name}"))
                    .ok_or_else(|| Failure::new("the scenario has no project"))?;
                std::fs::write(path, "").map_err(|e| Failure::new(format!("{name}: {e}")))?;
            }
        }
        Ok(())
    })
}

/// The ends of the tree, each the key that goes there.
const TOP: &str = "home";
const END: &str = "end";

/// Puts the cursor and the view at the end `to` of the tree ([`TOP`] or [`END`]). The tree takes
/// the key once Tab brought it the keyboard's focus, which a click on refresh leaves on its button.
fn go(s: &mut Session, to: &str) -> Result<(), Failure> {
    let mut tabs = 0;
    while s.state()?["focus"] != "explorer-tree" {
        if tabs == 40 {
            return Err(Failure::new("Tab never reached the Explorer's tree"));
        }
        s.press("tab")?;
        tabs += 1;
    }
    s.press(to)?;
    s.wait_for(&format!("the tree at its {to}"), |st| {
        let tree = &st[EXPLORER_TREE];
        match to {
            TOP => tree["shown"][0] == 0,
            _ => tree["shown"][1] == tree["rows"],
        }
    })?;
    Ok(())
}

/// The folder `d1` opened (about 99,000 rows): its listing, the memory at rest, and a refresh
/// per round after another program made two files in it, the cursor and the view at its end.
fn one_large_folder(s: &mut Session, run: &mut Run, folded: usize) -> Result<usize, Failure> {
    let [_, small] = fixtures::CEILING_FILES;
    // The last folder first: the others stay above it, in view.
    let mut total = folded + small;
    arrive(s, run, total, |s| click_row(s, "d1"))?.read(run, arrived!("list_one"));
    memory(s, run, ("private_bytes_one", "working_set_one"))?;
    go(s, END)?;
    for round in 0..shown::ASIDE + shown::MEASURED {
        total += CHANGED;
        let arrived = refresh_changed(s, run, (&[1], Place::Ends, round), total)?;
        if round >= shown::ASIDE {
            arrived.read(run, arrived!("refresh_one"));
        }
    }
    Ok(total)
}

/// The folder `d0` opened too (about 300,000 rows): its listing and the memory at rest; then
/// `d0` unfolded with the keyboard (`unfold_us`), a typed character that no name starts with
/// (`key_without_match_us`) and the pages of [`folder`]'s scroll (`page_us`).
fn both_large_folders(s: &mut Session, run: &mut Run, one: usize) -> Result<usize, Failure> {
    let [large, _] = fixtures::CEILING_FILES;
    go(s, TOP)?;
    let total = one + large;
    arrive(s, run, total, |s| click_row(s, "d0"))?.read(run, arrived!("list_all"));
    memory(s, run, ("private_bytes_all", "working_set_all"))?;
    // The click left the focus and the cursor on `d0`.
    for round in 0..shown::ASIDE + shown::MEASURED {
        s.measure_keys("left", 1)?;
        rows(s, "d0 folded", one)?;
        let unfolded = drive::timed(s, run, "unfolding", numbers::KEYS_FIXED, |s| {
            s.measure_keys("right", 1)
        })?;
        rows(s, "d0 open again", total)?;
        if round >= shown::ASIDE {
            for us in unfolded {
                shown::read(run, "unfold_us", us);
            }
        }
    }
    let missed = drive::timed(s, run, "a character", numbers::KEYS_FIXED, |s| {
        s.measure_text("~", 3)
    })?;
    for us in missed {
        shown::read(run, "key_without_match_us", us);
    }
    let mut scrolled = Run::default();
    let follow = drive::Follow::State {
        field: EXPLORER_TREE,
        rows: "explorer-tree-row-",
        count: total,
    };
    let at = drive::Pointer::Centre;
    drive::scroll(s, &mut scrolled, "explorer-tree", follow, at)?;
    run.commands.append(&mut scrolled.commands);
    run.notes.append(&mut scrolled.notes);
    for us in scrolled.samples_us {
        shown::read(run, "page_us", us);
    }
    Ok(total)
}

/// Per sample, a refresh with both large folders open after another program made two files in
/// each, so that every row is read again; then the same with the two files halfway through each
/// folder ([`Place::Middle`]). The cursor and the view are at the end of the tree, where finding
/// them again passes over every row.
fn both_changed(s: &mut Session, run: &mut Run, mut total: usize) -> Result<usize, Failure> {
    // The tree takes the characters typed: this one goes to a file made in `d1`, near the end.
    s.type_text("z")?;
    s.wait_for("the cursor on z0.txt", |st| {
        st["explorer"]["focus"] == "z0.txt"
    })?;
    let rounds = shown::ASIDE + shown::MEASURED;
    for round in 0..rounds {
        total += 2 * CHANGED;
        let which = (&[0, 1][..], Place::Ends, rounds + round);
        let arrived = refresh_changed(s, run, which, total)?;
        shown::sample(run, round, &arrived.reached);
        if round >= shown::ASIDE {
            shown::read(run, "tree_us", arrived.tree_us());
            shown::read(run, "tree_change_us", arrived.change_us);
            shown::read(run, "tree_progress_us", arrived.progress_us);
            shown::read(run, "tree_stop_us", arrived.stop_us);
        }
    }
    for round in 0..rounds {
        total += 2 * CHANGED;
        let which = (&[0, 1][..], Place::Middle, round);
        let arrived = refresh_changed(s, run, which, total)?;
        if round >= shown::ASIDE {
            arrived.read(run, arrived!("refresh_middle"));
        }
    }
    Ok(total)
}

/// Per round, a refresh after another program deleted the file the cursor is on, the last one of
/// the tree, and one of the other large folder: the tree looks for the cursor's next place among
/// all its rows. That place is the folder of the file, `d1`.
fn cursor_lost(s: &mut Session, run: &mut Run, mut total: usize) -> Result<usize, Failure> {
    let rounds = shown::ASIDE + shown::MEASURED;
    for round in 0..rounds {
        go(s, END)?;
        let state = s.state()?;
        let last = state["explorer"]["focus"].as_str();
        let last = last.ok_or_else(|| Failure::new("the tree has no cursor"))?;
        // Of the files that [`both_changed`] made in the other folder, one a round.
        let [_, other] = &made(0, Place::Ends, rounds + round);
        total -= 2;
        let arrived = refresh_after(s, run, total, |s| {
            for (folder, name) in [(1, last), (0, other)] {
                let path = s
                    .project_file(&format!("d{folder}/{name}"))
                    .ok_or_else(|| Failure::new("the scenario has no project"))?;
                std::fs::remove_file(path).map_err(|e| Failure::new(format!("{name}: {e}")))?;
            }
            Ok(())
        })?;
        let focus = &s.state()?["explorer"]["focus"];
        if focus != "d1" {
            return Err(Failure::new(format!("the cursor went to {focus}")));
        }
        if round >= shown::ASIDE {
            arrived.read(run, arrived!("refresh_lost"));
        }
    }
    Ok(total)
}

/// The name that a file of each small folder has after `renames` renames.
fn renamed(renames: usize) -> String {
    match renames {
        0 => format!("{}.txt", fixtures::empty_stem(0)),
        _ => format!("r{renames}.txt"),
    }
}

/// The small folders at the top of the tree opened as well. Per round, a refresh after another
/// program renamed a file in each of them: one row goes and another comes in every one, and
/// all the rows below move for each. The cursor and the view are at the end of the tree, far
/// from the rows that change.
fn small_folders(s: &mut Session, run: &mut Run, mut total: usize) -> Result<usize, Failure> {
    let folders = fixtures::SMALL_FOLDERS;
    go(s, TOP)?;
    for index in (0..folders).rev() {
        total += fixtures::SMALL_FILES;
        click_row(s, &format!("c{index}"))?;
        rows(s, &format!("c{index} listed"), total)?;
    }
    go(s, END)?;
    for round in 0..shown::ASIDE + shown::MEASURED {
        let (from, to) = (renamed(round), renamed(round + 1));
        let arrived = refresh_after(s, run, total, |s| {
            for index in 0..folders {
                let path = |name: &str| {
                    s.project_file(&format!("c{index}/{name}"))
                        .ok_or_else(|| Failure::new("the scenario has no project"))
                };
                std::fs::rename(path(&from)?, path(&to)?)
                    .map_err(|e| Failure::new(format!("c{index}/{to}: {e}")))?;
            }
            Ok(())
        })?;
        // They are among the first rows, which the state lists.
        let state = s.state()?;
        let shown = state["explorer"]["rows"].as_array().into_iter().flatten();
        let renamed = shown.filter(|row| row[0] == to.as_str()).count();
        if renamed != folders {
            let seen = format!("{renamed} of {folders} small folders show {to}");
            return Err(Failure::new(seen));
        }
        if round >= shown::ASIDE {
            arrived.read(run, arrived!("refresh_small"));
        }
    }
    Ok(total)
}

/// The Explorer filled to its ceiling: one of its two large folders opened
/// ([`one_large_folder`]), then the other too ([`both_large_folders`]), both changed by another
/// program ([`both_changed`]), the cursor's file deleted ([`cursor_lost`]), and its small
/// folders changed at once ([`small_folders`]). Each
/// listing is timed to its first frame, with how long the tree held the interface's thread, in
/// all and at once, and the longest frame ([`Arrived`]).
pub fn ceiling(executable: &Path) -> Result<Run, Failure> {
    let mut run = Run::default();
    let mut s = drive::open(executable, project(fixtures::explorer_ceiling), &mut run)?;
    experience_code(&mut s)?;
    let [large, small] = fixtures::CEILING_FILES;
    let folders = fixtures::SMALL_FOLDERS;
    drive::open_folder(&mut s, folders + 2)?;
    memory(
        &mut s,
        &mut run,
        ("private_bytes_folded", "working_set_folded"),
    )?;
    let total = one_large_folder(&mut s, &mut run, 1 + folders + 2)?;
    let total = both_large_folders(&mut s, &mut run, total)?;
    let total = both_changed(&mut s, &mut run, total)?;
    let total = cursor_lost(&mut s, &mut run, total)?;
    let total = small_folders(&mut s, &mut run, total)?;
    run.notes.push(format!(
        "two folders of {large} and {small} empty files, {total} items at the end; samples from \
         the click on refresh, after two files made in each folder, to the end of the first \
         frame painted after the listing ended; *noted_us: to the listing's end; *tree_us: how \
         long the tree held the interface's thread before that frame, which no frame's time \
         holds; *tree_change_us: its part for the change, which comes after the listing's end \
         (the rest is for the folders' progress rows); *tree_stop_us: the most it held it \
         between two frames; refresh_middle_*: the two files halfway through each folder; \
         refresh_lost_*: the file under the cursor deleted, and one in the other folder; \
         refresh_small_*: a file renamed in each of {folders} small folders above them, so \
         that all the rows below move for each"
    ));
    s.close()?;
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_of_a_listing_go_to_the_readings_named_for_them() {
        let arrived = Arrived {
            reached: Reached {
                us: 90,
                noted_us: Some(70),
                frames: 1,
                longest_frame_us: 4,
            },
            change_us: 5,
            progress_us: 2,
            stop_us: 6,
        };
        let mut run = Run::default();
        arrived.read(&mut run, arrived!("list_one"));
        let read = [
            ("list_one_us", 90),
            ("list_one_noted_us", 70),
            ("list_one_tree_us", 7),
            ("list_one_tree_change_us", 5),
            ("list_one_tree_stop_us", 6),
            ("list_one_longest_frame_us", 4),
        ];
        assert_eq!(run.readings, read.map(|(name, us)| (name, vec![us])));
    }
}
