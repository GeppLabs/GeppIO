//! The namespace `Ui` of the declaration file: the nodes of a tree, from the vocabulary of
//! [`view::kind`](crate::view::kind), then the [`event`]s. Each kind is an interface and each of
//! its fields a member, in the vocabulary's order. What an interface cannot say (a key that is
//! unique, a list that is not inside a row) is in `docs/architecture/plugin-api.md`, "Trees".

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::{event, since};
use crate::icon::Icon;
use crate::level::grouped;
use crate::limits;
use crate::view::kind::{ColorToken, Field, KeyRule, Kind, OPTION, Shape};

/// The minor that introduced trees.
const SINCE: u16 = 1;

/// The spellings of a text, each without the members of the others.
const TEXT: &str = "type Text = { text: string; args?: readonly string[]; data?: never; bind?: never } | { data: string; text?: never; args?: never; bind?: never } | { bind: string; text?: string; data?: never; args?: never };";

/// The spellings of a text that is read.
const WRITTEN: &str =
    "type Written = { data: string; bind?: never } | { bind: string; data?: never };";

/// What the members of a `copyButton` do not say.
const COPY_BUTTON: &str = "      /** A control of GeppIO's own that copies the whole of a richText as it was written, with its signs. of: the key of that richText, in the same row of a list, or outside all rows, as the button is. It has no text and gives no event. It is off while the richText is hidden, still grows, or is not shown to its end; each piece that comes to one that does not say growing takes the keyboard from the button; and geppio.ui.focus puts no focus on it (enforced by the host). */";

/// Writes the namespace `Ui`.
pub(super) fn namespace(line: &mut impl FnMut(&str)) {
    line(&format!(
        "    /** What a surface shows: one tree of nodes, drawn by the host. What the person typed or \
         chose in a node stays until its revision is another one or the plugin starts again; the \
         label of a textField, select, segmented, list, tabs or icon, and the name of a listItem, \
         are announced and not drawn (enforced by the host). {} */",
        since(SINCE)
    ));
    line("    namespace Ui {");
    line(&format!(
        "      /** Drawn: at most {} UTF-16 units, the rest cut with an ellipsis. A line feed starts \
         another line in a text node and in the body of an empty, and is a space in any other \
         text. bind: \"<source>.<field>\", a value geppio.ui.values sets; until it does, text \
         shows (enforced by the host). */",
        grouped(limits::TEXT_DATA_UNITS as u64)
    ));
    line(&format!("      {TEXT}"));
    line(&format!(
        "      /** What a richText or a codeBlock shows: data, at most {} UTF-16 units, or \
         bind: \"<source>.<field>\", a value geppio.ui.values sets, all of it. A richText is read as \
         Markdown; a link in it shows its address and cannot be pressed, an image shows its \
         description and its address, a table stands as it was written, and nothing is loaded. A \
         character that nobody would see shows as U+FFFD, and in a code each blank but the space \
         and the tab. Put a text that grows or is long in a value and not in the tree, with \
         growing while more of it is to come: the code at its end then has no copy control. Put \
         each piece at its end (append) or set the whole of it again: one that does not begin with \
         what it was is another text, and closes what the person opened in it. An area shows at \
         most {} blocks (paragraphs, items, parts of a code) of all its texts, and a line says so \
         when there are more. It says so too in a text for which there is no room: the values of a \
         plugin that are shown so have 8 MiB together, a block counting 256 bytes besides its \
         text, and the texts written in one tree as much. The language of a codeBlock is a word of \
         1 to {} of a to z, 0 to 9, +, #, . and -; the code is named \"Code\" for one that GeppIO \
         does not know (enforced by the host). */",
        grouped(limits::TEXT_DATA_UNITS as u64),
        grouped(limits::AREA_BLOCKS as u64),
        limits::LANGUAGE_BYTES
    ));
    line(&format!("      {WRITTEN}"));
    line(
        "      /** bind: \"<source>.<field>\", a value geppio.ui.values sets; until it does, it is \
         false (enforced by the host). */",
    );
    line("      type Flag = boolean | { bind: string };");
    line(&format!(
        "      type Color = {} | `#${{string}}`;",
        words(ColorToken::WORDS)
    ));
    let icons: Vec<&str> = Icon::ALL.iter().map(|icon| icon.name()).collect();
    line(&format!("      type Icon = {};", words(&icons)));
    line(&format!("      interface Option {{ {} }}", fields(OPTION)));
    for kind in Kind::ALL {
        if kind.since() > SINCE {
            line(&format!("      /** {} */", since(kind.since())));
        }
        if *kind == Kind::CopyButton {
            line(COPY_BUTTON);
        }
        line(&format!("      {}", interface(*kind)));
    }
    // A row and a tab are only where their parent names them.
    let anywhere: Vec<String> = Kind::ALL
        .iter()
        .filter(|kind| kind.spec().key != KeyRule::Child)
        .map(|kind| name(*kind))
        .collect();
    line(&format!("      type Node = {};", anywhere.join(" | ")));
    event::events(line, SINCE);
    line("    }");
}

/// `"a" | "b"`.
fn words(words: &[&str]) -> String {
    let quoted: Vec<String> = words.iter().map(|word| format!("\"{word}\"")).collect();
    quoted.join(" | ")
}

/// The name of a kind's interface: `ListItemNode` for `listItem`.
fn name(kind: Kind) -> String {
    let mut letters = kind.word().chars();
    let first = letters.next().map(|letter| letter.to_ascii_uppercase());
    first
        .into_iter()
        .chain(letters)
        .chain("Node".chars())
        .collect()
}

/// A kind's interface: its kind, key and visibility, its fields, then its children.
fn interface(kind: Kind) -> String {
    let spec = kind.spec();
    let optional = |required: bool| if required { "" } else { "?" };
    let mut members = format!(
        "kind: \"{}\"; key{}: string; visible?: Flag;",
        kind.word(),
        optional(spec.key != KeyRule::Optional)
    );
    if !spec.fields.is_empty() {
        members.push(' ');
        members.push_str(&fields(spec.fields));
    }
    if let Some(children) = spec.children {
        let each = children.only.map_or(String::from("Node"), name);
        members.push_str(&format!(
            " children{}: readonly {each}[];",
            optional(children.required)
        ));
    }
    format!("interface {} {{ {members} }}", name(kind))
}

/// `name: Type;` for each field, one that may be left out with `?`, one that a later minor
/// added after its `@since`.
pub(super) fn fields(fields: &[Field]) -> String {
    let members: Vec<String> = fields
        .iter()
        .map(|field| {
            let mark = if field.required { "" } else { "?" };
            let member = format!("{}{mark}: {};", field.name, shape(field.shape));
            if field.since > SINCE {
                format!("/** {} */ {member}", since(field.since))
            } else {
                member
            }
        })
        .collect();
    members.join(" ")
}

/// The type of a field's value.
fn shape(shape: Shape) -> String {
    let name = match shape {
        Shape::Text(_) => "Text",
        Shape::Written => "Written",
        Shape::Flag => "Flag",
        Shape::Color => "Color",
        Shape::Icon => "Icon",
        Shape::Bool => "boolean",
        Shape::Length | Shape::Revision => "number",
        Shape::Key | Shape::Data | Shape::Language => "string",
        Shape::Options => "readonly Option[]",
        Shape::Words(set) => return words(set),
    };
    String::from(name)
}
