//! A repository's object format, SHA-1 or SHA-256, as its configuration names it
//! ([`super::config`]): the length of its object names and the digest that makes them. Every
//! name read from Git's output or from the metadata is checked against the format, so a name
//! of the other length refuses, and every object the history reads is hashed with its digest.

use super::sha::{Sha1, Sha256, hex};

/// The object format (`extensions.objectformat`; SHA-1 when the configuration names none).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjectFormat {
    Sha1,
    Sha256,
}

/// What an entry of the object folder is, by its name ([`ObjectFormat::object_entry`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectEntry {
    /// A folder whose entries are checked in turn: the loose objects' folders, `pack`, `info`.
    Folder,
    /// A file whose objects Git reads: a loose object, a pack or its index.
    Object,
    /// What Git does not read here: its accelerators, whose reading the private configuration
    /// turns off, its temporary files, and names in `pack` it never opens.
    Unread,
    /// Anything else, with what names objects elsewhere or in another format.
    Refuse,
}

/// `value` is exactly `len` lowercase hex digits.
fn lower_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl ObjectFormat {
    /// Both formats.
    pub const ALL: [ObjectFormat; 2] = [ObjectFormat::Sha1, ObjectFormat::Sha256];

    /// The value of `extensions.objectformat` that names it.
    pub const fn value(self) -> &'static str {
        match self {
            ObjectFormat::Sha1 => "sha1",
            ObjectFormat::Sha256 => "sha256",
        }
    }

    /// The bytes of an object name.
    pub const fn bytes(self) -> usize {
        match self {
            ObjectFormat::Sha1 => 20,
            ObjectFormat::Sha256 => 32,
        }
    }

    /// The hex digits of an object name.
    pub const fn hex_len(self) -> usize {
        self.bytes() * 2
    }

    /// The empty blob's name.
    pub const fn empty_blob(self) -> &'static str {
        match self {
            ObjectFormat::Sha1 => "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391",
            ObjectFormat::Sha256 => {
                "473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813"
            }
        }
    }

    /// The empty tree's name.
    pub const fn empty_tree(self) -> &'static str {
        match self {
            ObjectFormat::Sha1 => "4b825dc642cb6eb9a060e54bf8d69288fbee4904",
            ObjectFormat::Sha256 => {
                "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321"
            }
        }
    }

    /// The format's digest of `parts`, one after the other.
    fn digest_of(self, parts: &[&[u8]]) -> Vec<u8> {
        match self {
            ObjectFormat::Sha1 => {
                let mut hash = Sha1::new();
                for part in parts {
                    hash.update(part);
                }
                hash.finish().to_vec()
            }
            ObjectFormat::Sha256 => {
                let mut hash = Sha256::new();
                for part in parts {
                    hash.update(part);
                }
                hash.finish().to_vec()
            }
        }
    }

    /// The format's digest of `data`.
    pub fn digest(self, data: &[u8]) -> Vec<u8> {
        self.digest_of(&[data])
    }

    /// The name of an object of `kind` (`blob`, `tree`, `commit`) holding `body`: the digest of
    /// `<kind> <size>\0<body>`, in hex.
    pub fn object_name(self, kind: &str, body: &[u8]) -> String {
        hex(&self.object_digest(kind, body))
    }

    /// [`Self::object_name`] in bytes.
    pub(super) fn object_digest(self, kind: &str, body: &[u8]) -> Vec<u8> {
        let header = format!("{kind} {}\0", body.len());
        self.digest_of(&[header.as_bytes(), body])
    }

    /// Exactly the format's lowercase hex digits (the all-zero name included).
    pub fn hex_name(self, value: &str) -> bool {
        lower_hex(value, self.hex_len())
    }

    /// A full object name: [`Self::hex_name`], not all zero.
    pub fn oid(self, value: &str) -> bool {
        self.hex_name(value) && value.bytes().any(|b| b != b'0')
    }

    /// The format whose hex names have `value`'s length, if `value` is one.
    pub fn of_hex_name(value: &str) -> Option<ObjectFormat> {
        Self::ALL.into_iter().find(|format| format.hex_name(value))
    }

    /// A loose object's file name in its two-digit folder: the rest of its name.
    pub fn loose_file(self, name: &str) -> bool {
        lower_hex(name, self.hex_len() - 2)
    }

    /// What the entry `name` of the object folder is, or of its folder `inside`. Files that a
    /// later Git could read in place are not passed over: an unknown name refuses at the
    /// folder's top, in `info`, and beside a pack under the pack's name.
    pub fn object_entry(self, inside: Option<&str>, name: &str) -> ObjectEntry {
        let starts = |prefix: &str| {
            let start = name.get(..prefix.len());
            start.is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        };
        match inside {
            None if fan_out(name) || matches!(name, "pack" | "info") => ObjectEntry::Folder,
            None if starts("tmp_objdir-") => ObjectEntry::Unread,
            // Held while Git tidies the objects up on its own.
            None if matches!(name, "maintenance.lock" | "schedule.lock") => ObjectEntry::Unread,
            Some("pack") => self.pack_entry(name),
            Some("info") if starts("packs") || starts("commit-graph") => ObjectEntry::Unread,
            Some(folder) if fan_out(folder) && self.loose_file(name) => ObjectEntry::Object,
            Some(folder) if fan_out(folder) && starts("tmp_obj_") => ObjectEntry::Unread,
            _ => ObjectEntry::Refuse,
        }
    }

    /// What the entry `name` of the pack folder is. Git takes every `.idx` there for a pack's
    /// index and reads the files that share its name; it opens no other name.
    fn pack_entry(self, name: &str) -> ObjectEntry {
        // A repack writes its packs as `.tmp-<process>-pack-<name>` and then renames them.
        let settled = name
            .strip_prefix(".tmp-")
            .and_then(|rest| rest.split_once('-'))
            .filter(|(process, _)| process.bytes().all(|b| b.is_ascii_digit()))
            .map_or(name, |(_, settled)| settled);
        let named = settled
            .strip_prefix("pack-")
            .and_then(|rest| rest.split_once('.'))
            .filter(|(hexed, _)| self.hex_name(hexed));
        let plain = settled.to_ascii_lowercase();
        match named {
            Some((_, "pack" | "idx")) => ObjectEntry::Object,
            Some((_, "rev" | "mtimes" | "keep" | "bitmap")) => ObjectEntry::Unread,
            _ if plain.starts_with("pack-")
                || plain.ends_with(".idx")
                || plain.ends_with(".promisor") =>
            {
                ObjectEntry::Refuse
            }
            _ => ObjectEntry::Unread,
        }
    }
}

/// A loose objects' folder name: two lowercase hex digits.
pub fn fan_out(name: &str) -> bool {
    lower_hex(name, 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA1: ObjectFormat = ObjectFormat::Sha1;
    const SHA256: ObjectFormat = ObjectFormat::Sha256;

    #[test]
    fn known_answers_of_both_formats() {
        for format in ObjectFormat::ALL {
            assert_eq!(format.object_name("blob", b""), format.empty_blob());
            assert_eq!(format.object_name("tree", b""), format.empty_tree());
            assert_eq!(format.digest(b"").len(), format.bytes());
            assert_eq!(format.empty_blob().len(), format.hex_len());
        }
        assert_eq!(
            SHA256.empty_blob(),
            "473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813"
        );
        assert_eq!(
            SHA256.empty_tree(),
            "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321"
        );
        assert_eq!((SHA1.value(), SHA256.value()), ("sha1", "sha256"));
    }

    #[test]
    fn names_have_the_format_s_length() {
        let (short, long) = ("a".repeat(40), "a".repeat(64));
        assert!(SHA1.oid(&short) && !SHA1.oid(&long));
        assert!(SHA256.oid(&long) && !SHA256.oid(&short));
        assert!(SHA256.hex_name(&"0".repeat(64)) && !SHA256.oid(&"0".repeat(64)));
        assert!(!SHA256.hex_name(&"A".repeat(64)) && !SHA256.hex_name(&"g".repeat(64)));
        assert_eq!(ObjectFormat::of_hex_name(&short), Some(SHA1));
        assert_eq!(ObjectFormat::of_hex_name(&long), Some(SHA256));
        assert_eq!(ObjectFormat::of_hex_name(&"a".repeat(41)), None);
        assert!(SHA256.loose_file(&"b".repeat(62)) && !SHA256.loose_file(&"b".repeat(38)));
    }

    /// The object folder's rules by place and name, in both formats: what Git writes there by
    /// default is admitted, what names objects elsewhere or in the other format refuses, and
    /// so does an unknown name where a later Git could give it a meaning.
    #[test]
    fn the_object_folder_admits_what_git_writes() {
        use ObjectEntry::{Folder, Object, Refuse, Unread};
        let (short, long) = ("c".repeat(40), "c".repeat(64));
        for (format, mine, other) in [(SHA1, &short, &long), (SHA256, &long, &short)] {
            let check = |inside: Option<&str>, expected: ObjectEntry, names: &[String]| {
                for name in names {
                    let found = format.object_entry(inside, name);
                    assert_eq!(found, expected, "{format:?} {inside:?} {name}");
                }
            };
            let names = |list: &[&str]| -> Vec<String> {
                let of = |name: &&str| name.replace("<own>", mine).replace("<other>", other);
                list.iter().map(of).collect()
            };
            check(None, Folder, &names(&["00", "ab", "ff", "pack", "info"]));
            check(
                None,
                Unread,
                &names(&[
                    "tmp_objdir-incoming-x1Y2z3",
                    "maintenance.lock",
                    "schedule.lock",
                ]),
            );
            check(
                None,
                Refuse,
                &names(&[
                    "AB",
                    "abc",
                    "g0",
                    "PACK",
                    "Info",
                    "loose-object-idx",
                    "x",
                    "",
                ]),
            );
            check(Some("ab"), Object, &[mine[2..].to_owned()]);
            check(Some("ab"), Unread, &names(&["tmp_obj_x1Y2z3"]));
            check(
                Some("ab"),
                Refuse,
                &[
                    other[2..].to_owned(),
                    mine[2..].to_uppercase(),
                    mine.to_owned(),
                    "x".to_owned(),
                ],
            );
            check(
                Some("pack"),
                Object,
                &names(&[
                    "pack-<own>.pack",
                    "pack-<own>.idx",
                    ".tmp-4711-pack-<own>.pack",
                    ".tmp-4711-pack-<own>.idx",
                ]),
            );
            check(
                Some("pack"),
                Unread,
                &names(&[
                    "pack-<own>.rev",
                    "pack-<own>.mtimes",
                    "pack-<own>.keep",
                    "pack-<own>.bitmap",
                    ".tmp-4711-pack-<own>.rev",
                    "multi-pack-index",
                    "multi-pack-index-<own>.bitmap",
                    "multi-pack-index-<own>.rev",
                    "multi-pack-index.d",
                    "multi-pack-index.lock",
                    "tmp_pack_x1Y2z3",
                    "tmp_idx_x1Y2z3",
                    "desktop.ini",
                ]),
            );
            check(
                Some("pack"),
                Refuse,
                &names(&[
                    "pack-<own>.promisor",
                    "pack-<own>.PROMISOR",
                    ".tmp-4711-pack-<own>.promisor",
                    "x.promisor",
                    "pack-<other>.pack",
                    "pack-<other>.idx",
                    "pack-<other>.rev",
                    ".tmp-4711-pack-<other>.idx",
                    "PACK-<own>.idx",
                    "pack-<own>.IDX",
                    "pack-<own>.later",
                    "pack-<own>",
                    "x.idx",
                    "x.IDX",
                    ".tmp-x-pack-<own>.idx",
                ]),
            );
            check(
                Some("info"),
                Unread,
                &names(&[
                    "packs",
                    "packs_x1Y2z3",
                    "commit-graph",
                    "commit-graph.lock",
                    "commit-graphs",
                ]),
            );
            check(
                Some("info"),
                Refuse,
                &names(&["alternates", "ALTERNATES", "http-alternates", "x", "pack"]),
            );
            check(Some("other"), Refuse, &[mine[2..].to_owned()]);
        }
    }
}
