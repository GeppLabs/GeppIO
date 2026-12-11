//! The Explorer's scenarios of a large project: a folder of 20,000 files listed, from the
//! click to the first frame that shows its result, then scrolled one page per wheel step;
//! and the process's memory with about 25,000 and 100,000 nodes held, against an empty
//! project.
use std::path::Path;

use serde_json::Value;

use super::{Run, drive, fixtures, shown};
use crate::{
    Failure,
    cases::{element_named, experience_code},
    launch::{Launch, Prepare},
    session::Session,
};

/// The state's field that says where the Explorer's tree is in its range.
const EXPLORER_TREE: &str = "explorerTree";

fn project(prepare: Prepare) -> Launch {
    Launch {
        prepare: Some(prepare),
        ..Launch::PLAIN
    }
}

/// Clicks the row of folder `name`.
fn click_row(s: &mut Session, name: &str) -> Result<(), Failure> {
    let tree = s.tree()?;
    let row = element_named(&tree, "explorer-tree-row-", name)
        .ok_or_else(|| Failure::new(format!("the Explorer shows no {name}")))?;
    s.click(&row)
}

/// Waits until the Explorer is at rest with `rows` rows, by the tree's own count (the state
/// lists the first rows only), and no refusal.
fn rows(s: &mut Session, what: &str, rows: usize) -> Result<Value, Failure> {
    s.wait_for(&format!("{what}: {rows} rows"), |st| {
        st["explorer"]["busy"] == Value::Bool(false)
            && st["explorer"]["error"].is_null()
            && st[EXPLORER_TREE]["rows"] == rows
    })
}

/// T2: the folder `big` of 20,000 files opened with a click, at rest: the time from the
/// click to the end of the first frame painted after the Explorer's operation ended, with
/// the frames to it and the longest of them (readings `list_us`, `list_frames`,
/// `list_longest_frame_us`); then the tree scrolled one page per wheel step over its rows.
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
    run.readings.push(("list_us", vec![reached.us]));
    run.readings.push(("list_frames", vec![reached.frames]));
    run.readings
        .push(("list_longest_frame_us", vec![reached.longest_frame_us]));
    run.notes.push(format!(
        "{} empty files in one folder; list_us: from the click on the folder to the end of \
         the first frame painted after the listing ended, with the frames to it and the \
         longest of them; then {total} rows scrolled",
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
