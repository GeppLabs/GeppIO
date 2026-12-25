//! The Windows backend of [`super`]: one folder's handle, asked for its entries in batches, for
//! each entry's status by name, and to open a file of it by name.
//!
//! The folder is opened as itself with the listing right only, sharing every right, and
//! checked on that handle to be the expected folder. Its entries come from
//! `GetFileInformationByHandleEx(FileIdBothDirectoryInfo)`, as many as fit in one buffer at a
//! time.
//!
//! An entry's status comes from `NtQueryInformationByName(FileStatInformation)`: the entry is
//! named by its bare name inside the open folder and is not opened, a link answers for itself,
//! and every value of the answer describes one object. The function is in the system's native
//! library (`ntdll`); no other library of the system offers it on every version GeppIO runs on.
//!
//! A file is opened by `NtCreateFile`, which starts from the open folder too: only its bare name is
//! looked up, in that folder, and a link that has the name opens as itself. It asks
//! for the rights to read the file, to ask about it and to wait on it, creates nothing and shares
//! every right.
//!
//! **What an answer is worth.** The folder's own copy of an entry's values can be late, so no
//! status comes from it: its attributes and its index only say which entries may be asked about
//! and which answers to believe. An answer that fails, that is not about the entry the folder
//! named or that says something out of the ordinary is not used: the entry is opened as itself
//! ([`crate::file_status`]'s way) and what that open says holds, a refusal included. The first
//! ordinary entry is asked about both ways, and a difference between the two makes the whole
//! folder go by opens, unless a write to that entry explains it ([`but_for_writes`]): then the
//! next ordinary entry is compared.
use core::ffi::c_void;
use std::fs::File;
use std::os::windows::io::{
    AsHandle as _, AsRawHandle as _, BorrowedHandle, FromRawHandle as _, OwnedHandle,
};

use super::{ListRefusal, records};
use crate::answer::Block;
use crate::identity::windows::{
    ERROR_FILE_NOT_FOUND, FILE_LIST_DIRECTORY, NotThatFolder, SHARE_ALL, expect_folder,
    open_as_itself, status, status_at,
};
use crate::identity::{Identity, NOT_LOCAL, QueryFailed, Stamp, Status};
use crate::os::{last_error, not_known};
use crate::wide::{WideString, bare, joined};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandleEx(
        file: *mut c_void,
        class: i32,
        info: *mut c_void,
        size: u32,
    ) -> i32;
}

// The compiler writes these imports by itself (`raw-dylib`), so no file of the system's
// development kit has to offer the functions.
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryInformationByName(
        object: *const ObjectAttributes,
        block: *mut IoStatusBlock,
        information: *mut c_void,
        length: u32,
        class: i32,
    ) -> i32;
    fn NtCreateFile(
        handle: *mut *mut c_void,
        access: u32,
        object: *const ObjectAttributes,
        block: *mut IoStatusBlock,
        allocation: *const i64,
        attributes: u32,
        share: u32,
        disposition: u32,
        options: u32,
        extended: *const c_void,
        extended_length: u32,
    ) -> i32;
}

/// `UNICODE_STRING`: a text that is not terminated, its lengths in bytes.
#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

/// `OBJECT_ATTRIBUTES`: what to find, by its name below an open folder.
#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: *mut c_void,
    name: *const UnicodeString,
    attributes: u32,
    security_descriptor: *const c_void,
    quality_of_service: *const QualityOfService,
}

/// `SECURITY_QUALITY_OF_SERVICE`: what a server that answers for an object may do in the name of
/// the one that opens it.
#[repr(C)]
struct QualityOfService {
    length: u32,
    impersonation: i32,
    /// `SECURITY_STATIC_TRACKING` and whether only the enabled rights count, a byte each.
    tracking: u8,
    effective_only: u8,
}

/// `IO_STATUS_BLOCK`: the first field is a status or a pointer.
#[repr(C)]
#[derive(Default)]
struct IoStatusBlock {
    status: usize,
    /// The bytes written.
    information: usize,
}

/// `FILE_STAT_INFORMATION`.
#[repr(C)]
#[derive(Default)]
pub(super) struct FileStatInformation {
    pub(super) file_id: u64,
    pub(super) creation_time: u64,
    last_access_time: u64,
    pub(super) last_write_time: u64,
    pub(super) change_time: u64,
    allocation_size: u64,
    pub(super) end_of_file: u64,
    pub(super) file_attributes: u32,
    reparse_tag: u32,
    pub(super) number_of_links: u32,
    pub(super) effective_access: u32,
}

// The documented x64 sizes.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<UnicodeString>() == 16);
    assert!(size_of::<ObjectAttributes>() == 48);
    assert!(size_of::<IoStatusBlock>() == 16);
};
const _: () = {
    assert!(size_of::<FileStatInformation>() == 72);
    assert!(size_of::<QualityOfService>() == 12);
};

/// `FILE_INFO_BY_HANDLE_CLASS`: `FileIdBothDirectoryInfo`, which goes on from the last answer,
/// and `FileIdBothDirectoryRestartInfo`, which starts again.
const GO_ON: i32 = 10;
const START: i32 = 11;
/// `FILE_INFORMATION_CLASS`: `FileStatInformation`.
const FILE_STAT_INFORMATION: i32 = 68;
/// Refuses a name that leads through a link or a junction. A bare name leads through nothing;
/// the flag keeps it so whatever the name.
const OBJ_DONT_REPARSE: u32 = 0x1000;
const STATUS_SUCCESS: i32 = 0;
/// NTFS's own mark of a folder, that the object holds an index of names: no attribute of a file,
/// and the system leaves it out of the answer about an open object. An answer by name may carry
/// it, as it does for a folder that never held anything, and says nothing else by it.
const HOLDS_NAMES: u32 = 0x1000_0000;
/// The right to wait on an object, which every open by path asks for.
const SYNCHRONIZE: u32 = 0x0010_0000;
/// The rights to read a file's content and to ask about it.
const FILE_READ_DATA: u32 = 0x1;
const FILE_READ_ATTRIBUTES: u32 = 0x80;
/// Opens what is there, and creates nothing.
const FILE_OPEN: u32 = 1;
/// How a file is opened: it is read from its start to its end, by calls that return when they
/// are done; no folder opens; a link opens as itself; and what is kept elsewhere stays there.
const TO_READ: u32 = FILE_SEQUENTIAL_ONLY
    | FILE_SYNCHRONOUS_IO_NONALERT
    | FILE_NON_DIRECTORY_FILE
    | FILE_OPEN_REPARSE_POINT
    | FILE_OPEN_NO_RECALL;
const FILE_SEQUENTIAL_ONLY: u32 = 0x4;
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x20;
const FILE_NON_DIRECTORY_FILE: u32 = 0x40;
const FILE_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_OPEN_NO_RECALL: u32 = 0x0040_0000;
/// `SecurityIdentification`: such a server learns who opens it, and cannot act as that person.
const IDENTIFICATION: i32 = 1;
const ERROR_NO_MORE_FILES: u32 = 18;
/// The bytes of entries asked for at a time: about 500 entries of ordinary names, and more
/// than one entry with the longest name takes.
const BATCH: usize = 64 * 1024;
/// The batches of one listing that may name nothing but the folder itself and the one above:
/// a file system that gives one entry at a time gives two such batches.
const NAMELESS: u8 = 2;

/// How the folder's entries give their statuses.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Not known yet: the next ordinary entry is asked about both ways.
    Untried,
    /// By their names, without being opened.
    ByName,
    /// Each opened as itself.
    ByOpen,
}

/// An open folder while it lists.
pub(super) struct Listing {
    folder: OwnedHandle,
    /// The path the folder was opened with, for the entries that are opened.
    path: Vec<u16>,
    /// The folder's volume, which is its entries' too: only a link leads to another one.
    volume: u32,
    pub(super) batch: Block,
    /// Where the next record starts in `batch`; none when the batch is spent.
    at: Option<usize>,
    /// Whether the folder has no more batches, or its listing failed.
    ended: bool,
    /// How many batches named nothing ([`NAMELESS`]).
    nameless: u8,
    way: Way,
    /// The entry last named; empty when there is none.
    pub(super) name: Vec<u16>,
    /// Its attributes and its index, as the folder has them.
    pub(super) attributes: u32,
    pub(super) file_index: u64,
    /// How many entries were opened.
    pub(super) opened: usize,
    /// Changes every answer about an entry, as a file system that answers something else.
    #[cfg(test)]
    pub(super) lie: Option<fn(FileStatInformation) -> FileStatInformation>,
    /// How many times the batch is given again before the next one, as a file system that
    /// never ends.
    #[cfg(test)]
    pub(super) again: usize,
}

/// Why the open object `found` is not listed; `None` when it is the folder `expected`, and
/// plainly on its volume.
pub(super) fn refused(found: Status, expected: Identity) -> Option<ListRefusal> {
    match expect_folder(found, expected) {
        Err(NotThatFolder::NotAFolder) => Some(ListRefusal::NotAFolder),
        Err(NotThatFolder::Replaced) => Some(ListRefusal::Replaced),
        // Another program may have to fill such a folder before it lists, and does not when it
        // is opened as itself.
        Ok(()) if found.stamp.attributes & NOT_LOCAL != 0 => Some(ListRefusal::Unsupported),
        Ok(()) => None,
    }
}

/// The refusal of a folder whose first batch failed with the system's error `code`:
/// [`ListRefusal::Unsupported`] where its file system does not know the question.
pub(super) fn first_batch_refused(code: u32) -> ListRefusal {
    if not_known(code) {
        ListRefusal::Unsupported
    } else {
        ListRefusal::Unavailable
    }
}

/// The next entries of `folder` in `batch`, from its first one with [`START`]; whether there
/// are any, or the system's error code.
fn entries(folder: BorrowedHandle<'_>, class: i32, batch: &mut Block) -> Result<bool, u32> {
    // The call does not say how much it wrote. In a batch that starts as zeros, nothing after
    // the last record is a value of an earlier answer.
    batch.clear();
    let size = batch.size() as u32;
    // SAFETY: the borrowed handle is open for the call; `batch` is a live allocation of `size`
    // bytes, aligned to 8 bytes as the records ask, which the call fills up to that size.
    let ok = unsafe {
        GetFileInformationByHandleEx(folder.as_raw_handle(), class, batch.as_mut_ptr(), size)
    } != 0;
    if ok {
        return Ok(true);
    }
    match last_error() {
        ERROR_NO_MORE_FILES => Ok(false),
        // The root of a volume names neither itself nor what is above: with no entry, the
        // system finds no file to start from.
        ERROR_FILE_NOT_FOUND if class == START => Ok(false),
        code => Err(code),
    }
}

/// What `run` gives for the description of the object called `name` in `folder`, which is good for
/// that call. `None` when the name is longer than one can be.
///
/// Every pointer in it is null or to a live, aligned value of its documented layout, and `name`
/// points to the caller's live units and gives their exact size in bytes: whoever reads it looks
/// for no terminator.
fn named_in<T>(
    folder: BorrowedHandle<'_>,
    name: &[u16],
    quality: Option<&QualityOfService>,
    run: impl FnOnce(&ObjectAttributes) -> T,
) -> Option<T> {
    let length = u16::try_from(size_of_val(name)).ok()?;
    let name = UnicodeString {
        length,
        maximum_length: length,
        buffer: name.as_ptr(),
    };
    Some(run(&ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root: folder.as_raw_handle(),
        name: &name,
        attributes: OBJ_DONT_REPARSE,
        security_descriptor: core::ptr::null(),
        quality_of_service: quality.map_or(core::ptr::null(), core::ptr::from_ref),
    }))
}

/// `FILE_STAT_INFORMATION` of the entry `name` of `folder`, which is not opened; `None` when
/// the system does not give all of it.
fn ask(folder: BorrowedHandle<'_>, name: &[u16]) -> Option<FileStatInformation> {
    let mut block = IoStatusBlock::default();
    let mut found = FileStatInformation::default();
    let status = named_in(folder, name, None, |object| {
        // SAFETY: `object` is whole and live for the call, as `named_in` states, with the
        // folder's handle, open while it is borrowed. The call writes to `block` and, up to the
        // size passed, to `found`, live and aligned locals of their documented layouts, for which
        // any bytes are a value; it returns when it is done and keeps no pointer.
        unsafe {
            NtQueryInformationByName(
                object,
                &mut block,
                (&raw mut found).cast(),
                size_of::<FileStatInformation>() as u32,
                FILE_STAT_INFORMATION,
            )
        }
    })?;
    let whole = status == STATUS_SUCCESS && block.information == size_of::<FileStatInformation>();
    whole.then_some(found)
}

/// The file `name` of `folder`, opened to read as itself; `None` when the system does not open it.
fn open_to_read(folder: BorrowedHandle<'_>, name: &[u16]) -> Option<File> {
    let quality = QualityOfService {
        length: size_of::<QualityOfService>() as u32,
        impersonation: IDENTIFICATION,
        tracking: 0,
        effective_only: 0,
    };
    let mut block = IoStatusBlock::default();
    let mut file = core::ptr::null_mut();
    let status = named_in(folder, name, Some(&quality), |object| {
        // SAFETY: `object` is whole and live for the call, as `named_in` states, with the
        // folder's handle, open while it is borrowed. The call writes a handle to `file` and its
        // answer to `block`, live locals. It has no size to reserve and no extended attributes to
        // read (null, of no bytes), and, as its options say, returns when it is done.
        unsafe {
            NtCreateFile(
                &mut file,
                FILE_READ_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                object,
                &mut block,
                core::ptr::null(),
                0,
                SHARE_ALL,
                FILE_OPEN,
                TO_READ,
                core::ptr::null(),
                0,
            )
        }
    })?;
    // Every status that is not a failure comes with a handle.
    if status < STATUS_SUCCESS || file.is_null() {
        return None;
    }
    // SAFETY: the call succeeded, so this is the open handle that it just gave to this function,
    // which nothing else owns; the `OwnedHandle` becomes its only owner and closes it once.
    Some(File::from(unsafe { OwnedHandle::from_raw_handle(file) }))
}

/// Whether `answer` is `opened` but for its size and its times of writing and of change, which
/// a program that writes to the file moves at any moment: also between two questions about it.
fn but_for_writes(answer: Status, opened: Status) -> bool {
    let stamp = Stamp {
        change_time: opened.stamp.change_time,
        ..answer.stamp
    };
    opened
        == Status {
            stamp,
            last_write: opened.last_write,
            size: opened.size,
            ..answer
        }
}

impl Listing {
    /// Opens the folder at `path`, checks that it is `expected` and takes its first entries:
    /// [`super::list_folder`].
    pub(super) fn open(path: &WideString, expected: Identity) -> Result<Self, ListRefusal> {
        let folder = open_as_itself(path, FILE_LIST_DIRECTORY, SHARE_ALL)
            .map_err(|_| ListRefusal::Unavailable)?;
        let found = status(folder.as_handle()).ok_or(ListRefusal::Unavailable)?;
        if let Some(refusal) = refused(found, expected) {
            return Err(refusal);
        }
        let mut batch = Block::new(BATCH);
        let any = entries(folder.as_handle(), START, &mut batch).map_err(first_batch_refused)?;
        Ok(Self {
            folder,
            path: path.units().to_vec(),
            volume: found.stamp.identity.volume_serial,
            batch,
            at: any.then_some(0),
            ended: !any,
            nameless: 0,
            way: Way::Untried,
            name: Vec::new(),
            attributes: 0,
            file_index: 0,
            opened: 0,
            #[cfg(test)]
            lie: None,
            #[cfg(test)]
            again: 0,
        })
    }

    /// [`super::FolderListing::next_name`].
    pub(super) fn next_name(&mut self) -> Option<Result<&[u16], QueryFailed>> {
        self.name.clear();
        self.attributes = 0;
        match self.advance() {
            Ok(true) => Some(Ok(self.name.as_slice())),
            Ok(false) => None,
            Err(failed) => {
                self.ended = true;
                self.at = None;
                Some(Err(failed))
            }
        }
    }

    /// Takes the next entry; whether there is one.
    fn advance(&mut self) -> Result<bool, QueryFailed> {
        loop {
            let Some(at) = self.at.take() else {
                #[cfg(test)]
                if self.again > 0 && !self.ended {
                    self.again -= 1;
                    self.at = Some(0);
                    continue;
                }
                if !self.ended {
                    let any = entries(self.folder.as_handle(), GO_ON, &mut self.batch);
                    self.ended = !any.map_err(|_| QueryFailed::Other)?;
                }
                if self.ended {
                    return Ok(false);
                }
                self.at = Some(0);
                continue;
            };
            match records::entry_from(self.batch.bytes(), at)? {
                Some((entry, next)) => {
                    self.name.extend(entry.units());
                    self.attributes = entry.attributes;
                    self.file_index = entry.file_index;
                    self.at = next;
                    return Ok(true);
                }
                // Read from its start, the batch named nothing.
                None if at == 0 => {
                    self.nameless += 1;
                    if self.nameless > NAMELESS {
                        return Err(QueryFailed::Other);
                    }
                }
                None => {}
            }
        }
    }

    /// [`super::FolderListing::status`].
    pub(super) fn status(&mut self) -> Result<Option<Status>, QueryFailed> {
        if !bare(&self.name) {
            return Err(QueryFailed::Other);
        }
        let ordinary = self.attributes & NOT_LOCAL == 0;
        let answer = if ordinary && self.way != Way::ByOpen {
            self.by_name()
        } else {
            None
        };
        if self.way == Way::ByName && answer.is_some() {
            return Ok(answer);
        }
        let opened = self.by_open()?;
        if self.way == Way::Untried
            && ordinary
            && let Some(opened) = opened
        {
            self.way = match answer {
                Some(answer) if answer == opened => Way::ByName,
                Some(answer) if but_for_writes(answer, opened) => Way::Untried,
                _ => Way::ByOpen,
            };
        }
        Ok(opened)
    }

    /// [`super::FolderListing::open_read`].
    pub(super) fn open_read(&self, name: &[u16]) -> Option<File> {
        if !bare(name) {
            return None;
        }
        open_to_read(self.folder.as_handle(), name)
    }

    /// The status of the entry last named, which is not opened; `None` when the system does
    /// not say, or says anything but that an ordinary entry the folder names so is there and
    /// may be opened.
    fn by_name(&self) -> Option<Status> {
        // Not a number of the entry's own: the volume has none for it.
        if matches!(self.file_index, 0 | u64::MAX) {
            return None;
        }
        let found = ask(self.folder.as_handle(), &self.name)?;
        #[cfg(test)]
        let found = match self.lie {
            Some(lie) => lie(found),
            None => found,
        };
        let attributes = found.file_attributes & !HOLDS_NAMES;
        let believed = found.file_id == self.file_index
            && attributes & NOT_LOCAL == 0
            && found.effective_access & SYNCHRONIZE != 0;
        believed.then_some(Status {
            stamp: Stamp {
                identity: Identity {
                    volume_serial: self.volume,
                    file_index: found.file_id,
                    creation_time: found.creation_time,
                    links: found.number_of_links,
                },
                attributes,
                change_time: found.change_time,
            },
            last_write: found.last_write_time,
            size: found.end_of_file,
            reparse_tag: 0,
        })
    }

    /// The status of the entry last named, opened as itself by its path; `Ok(None)` when it is
    /// gone.
    fn by_open(&mut self) -> Result<Option<Status>, QueryFailed> {
        self.opened += 1;
        let path = WideString::from_units(&joined(&self.path, &self.name));
        status_at(&path.ok_or(QueryFailed::Other)?)
    }
}
