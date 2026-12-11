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

/// What the private copy does with an entry of the object folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectEntry {
    Copy,
    Skip,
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
        let header = format!("{kind} {}\0", body.len());
        hex(&self.digest_of(&[header.as_bytes(), body]))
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

    /// `pack-<name>.pack` or `.idx` with a name of this format.
    pub fn pack_file(self, name: &str) -> bool {
        pack_hex(name).is_some_and(|hexed| self.hex_name(hexed))
    }

    /// What the private copy does with the object folder's entry at `parts` (its path below
    /// the folder): loose objects and pack/idx pairs of this format are copied; `info` and the
    /// pack folder's other files (accelerators, promisor and bitmap data) are skipped; a pack
    /// named for the other format and every other name refuse.
    pub fn object_entry(self, parts: &[&str]) -> ObjectEntry {
        let Some(first) = parts.first() else {
            return ObjectEntry::Refuse;
        };
        if first.eq_ignore_ascii_case("info") {
            return ObjectEntry::Skip;
        }
        if first.eq_ignore_ascii_case("pack") {
            if parts.len() == 1 {
                return ObjectEntry::Copy;
            }
            return match pack_hex(&parts[1..].join("/")).map(Self::of_hex_name) {
                Some(Some(format)) if format == self => ObjectEntry::Copy,
                Some(Some(_)) => ObjectEntry::Refuse,
                _ => ObjectEntry::Skip,
            };
        }
        let loose = fan_out(first)
            && match parts {
                [_] => true,
                [_, file] => self.loose_file(file),
                _ => false,
            };
        if loose {
            ObjectEntry::Copy
        } else {
            ObjectEntry::Refuse
        }
    }
}

/// A loose objects' folder name: two lowercase hex digits.
pub fn fan_out(name: &str) -> bool {
    lower_hex(name, 2)
}

/// The lowercase hex name of `pack-<name>.pack` or `.idx`, of either format.
fn pack_hex(name: &str) -> Option<&str> {
    name.strip_prefix("pack-")
        .and_then(|rest| {
            rest.strip_suffix(".pack")
                .or_else(|| rest.strip_suffix(".idx"))
        })
        .filter(|hexed| ObjectFormat::of_hex_name(hexed).is_some())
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
        assert!(SHA1.pack_file(&format!("pack-{short}.idx")));
        assert!(!SHA1.pack_file(&format!("pack-{long}.idx")));
        assert!(SHA256.pack_file(&format!("pack-{long}.pack")));
        assert!(!SHA1.pack_file(&format!("pack-{short}.bitmap")));
    }

    #[test]
    fn the_copy_takes_only_objects_of_the_format() {
        let (short, long) = ("c".repeat(40), "c".repeat(64));
        let (loose1, loose256) = ("d".repeat(38), "d".repeat(62));
        for (format, mine, other, loose, foreign) in [
            (SHA1, &short, &long, &loose1, &loose256),
            (SHA256, &long, &short, &loose256, &loose1),
        ] {
            let entry = |parts: &[&str]| format.object_entry(parts);
            assert_eq!(entry(&["ab"]), ObjectEntry::Copy);
            assert_eq!(entry(&["ab", loose]), ObjectEntry::Copy);
            assert_eq!(entry(&["ab", foreign]), ObjectEntry::Refuse);
            assert_eq!(entry(&["AB"]), ObjectEntry::Refuse);
            assert_eq!(entry(&["ab", loose, "x"]), ObjectEntry::Refuse);
            assert_eq!(entry(&["loose-object-idx"]), ObjectEntry::Refuse);
            assert_eq!(entry(&["info"]), ObjectEntry::Skip);
            assert_eq!(entry(&["INFO", "alternates"]), ObjectEntry::Skip);
            assert_eq!(entry(&["pack"]), ObjectEntry::Copy);
            let pack = |hexed: &str, end: &str| format!("pack-{hexed}.{end}");
            assert_eq!(entry(&["pack", &pack(mine, "pack")]), ObjectEntry::Copy);
            assert_eq!(entry(&["pack", &pack(mine, "idx")]), ObjectEntry::Copy);
            assert_eq!(entry(&["pack", &pack(other, "pack")]), ObjectEntry::Refuse);
            assert_eq!(entry(&["pack", &pack(other, "idx")]), ObjectEntry::Refuse);
            assert_eq!(entry(&["pack", &pack(mine, "rev")]), ObjectEntry::Skip);
            assert_eq!(entry(&["pack", "multi-pack-index"]), ObjectEntry::Skip);
            assert_eq!(entry(&["pack", "pack-x.pack"]), ObjectEntry::Skip);
        }
        assert_eq!(SHA1.object_entry(&[]), ObjectEntry::Refuse);
    }
}
