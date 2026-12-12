//! The generated projects of the timed scenarios: deterministic, written into the case's
//! disposable project folder by a launch's `prepare`.
use std::{fmt::Write as _, io::Write as _, path::Path};

use crate::Failure;
use crate::cases::{SHA1, SHA256};

/// The document limit of the application: a larger file does not open, and an edit that
/// would make a draft larger is refused.
pub const DOCUMENT_LIMIT: usize = 1024 * 1024;
/// The lines of every generated document.
pub const DOCUMENT_LINES: usize = 30_000;
/// The typing scenarios' document: 1 MiB less the room the typed characters take.
pub const TYPING_BYTES: usize = DOCUMENT_LIMIT - 1024;
/// The document typed into at 1,000 carets, which grows by 1,000 characters per keystroke:
/// 1 MiB less the room of 64 keystrokes.
pub const CARETS_BYTES: usize = DOCUMENT_LIMIT - 64 * 1024;
// Every keystroke of a typing scenario fits: one character at one caret, 1,000 at 1,000.
const KEYSTROKES: usize = (super::WARMUP + super::MEASURED) as usize;
const _: () = assert!(TYPING_BYTES + KEYSTROKES <= DOCUMENT_LIMIT);
const _: () = assert!(CARETS_BYTES + KEYSTROKES * 1000 <= DOCUMENT_LIMIT);
/// The generated document's name in its project.
pub const DOCUMENT: &str = "large.rs";
/// Lines per function of the generated document, each with exactly one `fn`.
const BLOCK: usize = 30;

/// The statements of function `f{block}`, without its last line, the padding comment.
fn function(block: usize, out: &mut Vec<String>) {
    let first = out.len();
    out.push(format!("fn f{block}(a: [u32; 4], b: (u32, u32)) -> u32 {{"));
    out.push("    let mut acc = 0u32;".to_owned());
    let mut i = 0;
    while out.len() - first < BLOCK - 3 {
        let k = (block + i) % 4;
        let group = [
            format!("    let x{i} = [a[{k}], a[{}], {block}];", (k + 1) % 4),
            format!("    let y{i} = (b.0 + x{i}[0]) * {};", block + i + 2),
            format!(
                "    let z{i} = {{ y{i} ^ (x{i}[1] << {}) }} - {block};",
                i % 7 + 1
            ),
            format!("    if z{i} > {block} {{ acc += z{i}; }}"),
        ];
        for line in group {
            if out.len() - first < BLOCK - 3 {
                out.push(line);
            }
        }
        i += 1;
    }
    out.push("    acc ^ b.1".to_owned());
    out.push("}".to_owned());
}

/// A Rust source of exactly `lines` lines (a multiple of 30, the last without a line break)
/// and `bytes` bytes: one function of 29 lines per 30, each with nested brackets of the three
/// kinds and exactly one `fn` (the first word of its first line), then a comment that pads
/// the file to its size. All but three lines of a function hold its number, so few lines
/// repeat. `None` when the size cannot be met (each comment takes at least `//`).
pub fn rust_document(lines: usize, bytes: usize) -> Option<String> {
    if lines == 0 || !lines.is_multiple_of(BLOCK) {
        return None;
    }
    let blocks = lines / BLOCK;
    let mut code: Vec<Vec<String>> = Vec::with_capacity(blocks);
    for block in 0..blocks {
        let mut lines = Vec::with_capacity(BLOCK);
        function(block, &mut lines);
        code.push(lines);
    }
    let code_bytes: usize = code.iter().flatten().map(String::len).sum();
    let padding = bytes.checked_sub(code_bytes + (lines - 1))?;
    let (each, extra) = (padding / blocks, padding % blocks);
    if each < 2 {
        return None;
    }
    let mut text = String::with_capacity(bytes);
    for (block, function) in code.iter().enumerate() {
        for line in function {
            text.push_str(line);
            text.push('\n');
        }
        let width = each + usize::from(block < extra);
        let mut comment = format!("// {block} ");
        if comment.len() > width {
            comment = "/".repeat(width);
        }
        while comment.len() < width {
            comment.push('-');
        }
        text.push_str(&comment);
        if block + 1 < blocks {
            text.push('\n');
        }
    }
    Some(text)
}

/// Writes the new file `relative` (`/`-separated) inside `folder`, creating its folders; a
/// file already there is an error, never written over.
fn write(folder: &Path, relative: &str, content: &[u8]) -> Result<(), Failure> {
    let path = relative
        .split('/')
        .fold(folder.to_path_buf(), |path, part| path.join(part));
    let failed = |e: std::io::Error| Failure::new(format!("{relative}: {e}"));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut file| file.write_all(content))
        .map_err(failed)
}

fn document(folder: &Path, name: &str, bytes: usize) -> Result<(), Failure> {
    let text = rust_document(DOCUMENT_LINES, bytes)
        .ok_or_else(|| Failure::new(format!("no document of {bytes} bytes")))?;
    write(folder, name, text.as_bytes())
}

/// T1: the one document `large.rs`, 1 MiB less 1 KiB.
pub fn typing(folder: &Path) -> Result<(), Failure> {
    document(folder, DOCUMENT, TYPING_BYTES)
}

/// T1 at 1,000 carets: the one document `large.rs`, 1 MiB less 64 KiB.
pub fn carets(folder: &Path) -> Result<(), Failure> {
    document(folder, DOCUMENT, CARETS_BYTES)
}

/// T5: two documents of exactly 1 MiB, `a.rs` and `b.rs`.
pub fn two_documents(folder: &Path) -> Result<(), Failure> {
    document(folder, "a.rs", DOCUMENT_LIMIT)?;
    document(folder, "b.rs", DOCUMENT_LIMIT)
}

/// The entries of the small project.
pub const SMALL_ENTRIES: usize = 3;

/// T7 in GeppIO Code: a small project, `notes.txt`, `README.md` and `src/main.rs`.
pub fn small(folder: &Path) -> Result<(), Failure> {
    write(folder, "notes.txt", b"alpha\nbeta\ngamma\n")?;
    write(folder, "README.md", b"# Small\n\nA project at rest.\n")?;
    write(folder, "src/main.rs", b"fn main() {}\n")
}

/// The rows of `t2-explorer`: the root, every folder and every file it holds (the Explorer's
/// node budget until its ceiling rose to 100,000).
pub const EXPLORER_NODES: usize = 4096;
/// The smaller Explorer projects, each a frame whose automation ids the test build's
/// record of one frame (8,192) keeps whole, so the Explorer's cost can be followed as its
/// rows grow.
pub const EXPLORER_SMALLER: [usize; 2] = [1024, 2048];
/// The folders of each Explorer project, `d0` to `d7`.
pub const EXPLORER_FOLDERS: usize = 8;

/// The files of each folder of an Explorer project of `nodes` nodes with the root and its
/// folders: as many as `nodes` leaves, the first folders fullest (at most 511 per folder at
/// 4,096 nodes).
pub fn explorer_files(nodes: usize) -> Vec<usize> {
    let files = nodes.saturating_sub(1 + EXPLORER_FOLDERS);
    (0..EXPLORER_FOLDERS)
        .map(|i| files / EXPLORER_FOLDERS + usize::from(i < files % EXPLORER_FOLDERS))
        .collect()
}

/// Eight folders whose small files fill the Explorer to `nodes` rows once every folder is
/// open.
fn explorer(folder: &Path, nodes: usize) -> Result<(), Failure> {
    for (index, count) in explorer_files(nodes).into_iter().enumerate() {
        for file in 0..count {
            let name = format!("d{index}/f{file:03}.txt");
            write(folder, &name, format!("{index} {file}\n").as_bytes())?;
        }
    }
    Ok(())
}

/// T2: the Explorer at its node budget.
pub fn explorer_at_budget(folder: &Path) -> Result<(), Failure> {
    explorer(folder, EXPLORER_NODES)
}

/// T2: the Explorer at the first of [`EXPLORER_SMALLER`].
pub fn explorer_1024(folder: &Path) -> Result<(), Failure> {
    explorer(folder, EXPLORER_SMALLER[0])
}

/// T2: the Explorer at the second of [`EXPLORER_SMALLER`].
pub fn explorer_2048(folder: &Path) -> Result<(), Failure> {
    explorer(folder, EXPLORER_SMALLER[1])
}

/// The files of the large folder of `t2-explorer-folder`.
pub const FOLDER_FILES: usize = 20_000;
/// The folders of the memory project of `t5-memory-explorer` and their files: with the root
/// and its folders, about 25,000 nodes once one folder is open and about 100,000, under the
/// Explorer's ceiling, once all are.
pub const MEMORY_FOLDERS: usize = 4;
pub const MEMORY_FILES: usize = 24_998;

/// `count` empty files `f00000.txt`… created new in a new folder `name` of `folder`.
fn empty_files(folder: &Path, name: &str, count: usize) -> Result<(), Failure> {
    let inner = folder.join(name);
    let failed = |e: std::io::Error| Failure::new(format!("{name}: {e}"));
    std::fs::create_dir(&inner).map_err(failed)?;
    for i in 0..count {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(inner.join(format!("f{i:05}.txt")))
            .map_err(failed)?;
    }
    Ok(())
}

/// T2: one folder, `big`, of [`FOLDER_FILES`] empty files.
pub fn explorer_folder(folder: &Path) -> Result<(), Failure> {
    empty_files(folder, "big", FOLDER_FILES)
}

/// T5: [`MEMORY_FOLDERS`] folders `d0`… of [`MEMORY_FILES`] empty files each.
pub fn explorer_memory(folder: &Path) -> Result<(), Failure> {
    (0..MEMORY_FOLDERS)
        .try_for_each(|index| empty_files(folder, &format!("d{index}"), MEMORY_FILES))
}

/// T5: an empty project.
pub fn empty(_: &Path) -> Result<(), Failure> {
    Ok(())
}

/// The search scenario's query.
pub const NEEDLE: &str = "needle";
/// Files and lines of the search project: one match per line, more than the search keeps.
const SEARCH_FILES: usize = 25;
const SEARCH_LINES: usize = 50;

/// The lines of one file of the search project, each with exactly one [`NEEDLE`].
pub fn search_file(index: usize) -> String {
    let mut text = String::new();
    for line in 0..SEARCH_LINES {
        let n = index * SEARCH_LINES + line;
        let _ = writeln!(
            text,
            "let value_{n:04} = {NEEDLE}({n}) + [{line}, {index}].len();"
        );
    }
    text
}

/// T2: 25 files of 50 lines with one match each, 1,250 in all: the search stops at its
/// 1,000.
pub fn search(folder: &Path) -> Result<(), Failure> {
    for index in 0..SEARCH_FILES {
        write(
            folder,
            &format!("s{index:02}.rs"),
            search_file(index).as_bytes(),
        )?;
    }
    Ok(())
}

/// The matches the search project holds.
pub const SEARCH_MATCHES: usize = SEARCH_FILES * SEARCH_LINES;
const _: () = assert!(SEARCH_MATCHES > 1000);

/// The file a Git scenario changes and saves, tracked and small, at the project's root.
pub const SAVED: &str = "notes.txt";
/// The repositories of the Git scenarios: their folders, the files in each, and the
/// generated text per file, sized so that the objects Git stores (compressed) come to about
/// 10 MiB and 50 MiB.
pub const GIT_SMALL: Repository = Repository {
    folders: 10,
    files: 100,
    bytes: 13_600,
    packed: false,
    format: SHA1,
};
pub const GIT_LARGE: Repository = Repository {
    folders: 20,
    files: 500,
    bytes: 6_800,
    packed: true,
    format: SHA1,
};
/// The small repository in the SHA-256 object format.
pub const GIT_SMALL_SHA256: Repository = Repository {
    format: SHA256,
    ..GIT_SMALL
};

// Each folder of these repositories holds at most 512 files, so the Explorer's listing stays
// small; the large repository's 10,000 loose objects and files would pass Git's budget of
// 20,000 entries.
const _: () = assert!(GIT_SMALL.files <= 512 && GIT_LARGE.files <= 512);
const _: () = assert!(!GIT_SMALL.packed && GIT_LARGE.packed);

/// A generated repository: `folders` folders `d0`, `d1`… of `files` files each, of `bytes`
/// characters of generated text, plus [`SAVED`]; one commit; its objects loose as committing
/// leaves them, or `packed` into one pack; in the object format `init` is given (`format`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Repository {
    pub folders: usize,
    pub files: usize,
    pub bytes: usize,
    pub packed: bool,
    pub format: &'static str,
}

impl Repository {
    /// The files it tracks.
    pub const fn tracked(&self) -> usize {
        self.folders * self.files + 1
    }

    /// The entries of its root the Explorer lists: its folders and [`SAVED`].
    pub const fn entries(&self) -> usize {
        self.folders + 1
    }
}

/// `bytes` characters of text drawn from 64 letters, digits and signs by a fixed generator
/// seeded with `seed`, in lines of 76: as Git compresses it, about three quarters of its
/// size, so the objects' size follows the text's.
pub fn noise(seed: u64, bytes: usize) -> Vec<u8> {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    let mut next = || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let mut text = Vec::with_capacity(bytes);
    while text.len() < bytes {
        if text.len() % 77 == 76 {
            text.push(b'\n');
            continue;
        }
        let word = next();
        for shift in (0..60).step_by(6) {
            if text.len() >= bytes || text.len() % 77 == 76 {
                break;
            }
            text.push(LETTERS[((word >> shift) & 63) as usize]);
        }
    }
    text
}

/// Writes `repository`'s files into `folder` and commits them with the system `git`, its
/// identity, date and configuration fixed, its object format and its references in files
/// named and checked, and its automatic housekeeping off.
fn repository(folder: &Path, repository: Repository) -> Result<(), Failure> {
    use crate::cases::{FILES, git, init};
    write(folder, SAVED, b"alpha\nbeta\ngamma\n")?;
    for d in 0..repository.folders {
        for f in 0..repository.files {
            let seed = (d * repository.files + f) as u64;
            let name = format!("d{d}/f{f:03}.txt");
            write(folder, &name, &noise(seed, repository.bytes))?;
        }
    }
    init(folder, repository.format, FILES)?;
    git(folder, &["-c", "gc.auto=0", "add", "--all"])?;
    git(
        folder,
        &[
            "-c",
            "gc.auto=0",
            "commit",
            "--quiet",
            "--message",
            "Fixture",
        ],
    )?;
    if repository.packed {
        git(
            folder,
            &["-c", "gc.auto=0", "repack", "-a", "-d", "--quiet"],
        )?;
    }
    Ok(())
}

/// The Git scenario's repository of about 1,000 files and 10 MiB of loose objects.
pub fn git_small(folder: &Path) -> Result<(), Failure> {
    repository(folder, GIT_SMALL)
}

/// The Git scenario's repository of about 10,000 files and 50 MiB of objects in one pack:
/// loose, its objects and files would pass Git's budget of 20,000 entries.
pub fn git_large(folder: &Path) -> Result<(), Failure> {
    repository(folder, GIT_LARGE)
}

/// The repository of about 1,000 files and 10 MiB of loose objects, in SHA-256.
pub fn git_small_sha256(folder: &Path) -> Result<(), Failure> {
    repository(folder, GIT_SMALL_SHA256)
}

/// The files the open scenarios open, one per sample: `doc0.rs`, `doc1.rs`…
pub const OPENED: usize = 6;
/// The lines of the 64 KiB document: about 36 bytes a line, with the padding comments.
pub const OPEN_SMALL_LINES: usize = 1_800;
/// The open scenarios' document sizes.
pub const OPEN_SMALL: usize = 64 * 1024;
pub const OPEN_LARGE: usize = DOCUMENT_LIMIT;

// Every document opened stays open beside the others: eight at most, 8 MiB in all.
const _: () = assert!(OPENED <= 8 && OPENED * OPEN_LARGE <= 8 * DOCUMENT_LIMIT);

/// [`OPENED`] Rust documents of `bytes` bytes and `lines` lines.
fn documents(folder: &Path, lines: usize, bytes: usize) -> Result<(), Failure> {
    for index in 0..OPENED {
        let text = rust_document(lines, bytes)
            .ok_or_else(|| Failure::new(format!("no document of {bytes} bytes")))?;
        write(folder, &format!("doc{index}.rs"), text.as_bytes())?;
    }
    Ok(())
}

/// The open scenario's documents of 64 KiB.
pub fn open_small(folder: &Path) -> Result<(), Failure> {
    documents(folder, OPEN_SMALL_LINES, OPEN_SMALL)
}

/// The open scenario's documents of 1 MiB.
pub fn open_large(folder: &Path) -> Result<(), Failure> {
    documents(folder, DOCUMENT_LINES, OPEN_LARGE)
}
