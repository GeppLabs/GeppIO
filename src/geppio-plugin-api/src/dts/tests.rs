use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;

use super::*;

/// The members of the union `name` in `text`.
fn union_members(text: &str, name: &str) -> Vec<String> {
    let start = alloc::format!("    type {name} = ");
    let line = text
        .lines()
        .find(|line| line.starts_with(&start))
        .unwrap_or_else(|| panic!("no union {name}"));
    line[start.len()..]
        .trim_end_matches(';')
        .split(" | ")
        .map(|member| member.trim_matches('"').into())
        .collect()
}

fn names<T: Copy>(all: &[T], name: fn(T) -> &'static str) -> Vec<String> {
    all.iter().map(|item| String::from(name(*item))).collect()
}

#[test]
fn every_union_is_its_enum() {
    let text = render();
    let expected = [
        ("Locale", names(Locale::ALL, Locale::name)),
        ("ErrorCode", names(ErrorCode::ALL, ErrorCode::name)),
        ("DenyReason", names(DenyReason::ALL, DenyReason::name)),
        (
            "InvalidReason",
            names(InvalidReason::ALL, InvalidReason::name),
        ),
        ("Budget", names(Budget::ALL, Budget::name)),
        ("Failure", names(HostFailure::ALL, HostFailure::name)),
        ("CallKind", names(CallKind::ALL, |k| k.kind().name())),
        ("StartReason", names(StartReason::ALL, StartReason::name)),
    ];
    assert_eq!(unions().len(), expected.len());
    for (name, members) in &expected {
        assert_eq!(&union_members(&text, name), members, "{name}");
    }
    // Outside the namespace `Ui`, every `type` line but `Json` is one of the tables'.
    let written = text
        .lines()
        .filter(|line| line.starts_with("    type ") && !line.starts_with("    type Json "))
        .count();
    assert_eq!(written, expected.len());
}

#[test]
fn no_member_of_a_union_is_typed_by_hand() {
    let text = render();
    let typed: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with("    type ") && !line.trim_start().starts_with("/**"))
        .collect();
    for (name, members) in unions() {
        for member in members {
            let quoted = alloc::format!("\"{member}\"");
            assert!(
                !typed.iter().any(|line| line.contains(&quoted)),
                "{name}: {member} typed by hand"
            );
        }
    }
}

#[test]
fn every_method_and_level_appears_once() {
    let text = render();
    for spec in METHODS {
        assert_eq!(text.matches(spec.declaration).count(), 1, "{}", spec.name);
    }
    for (name, _) in budget::DEFAULTS.members() {
        assert_eq!(
            text.matches(&alloc::format!("readonly {name}: number;"))
                .count(),
            1
        );
    }
    for level in LogLevel::ALL {
        let member = alloc::format!(" {}(message: string): void;", level.name());
        assert_eq!(text.matches(&member).count(), 1, "{}", level.name());
    }
}

#[test]
fn every_kind_and_field_of_a_tree_is_declared() {
    use crate::view::kind::{KeyRule, Kind, RESERVED_FIELDS, RESERVED_KINDS};
    let text = render();
    let interface = |word: &str| {
        let start = alloc::format!("Node {{ kind: \"{word}\"; ");
        text.lines().find(|line| line.contains(&start))
    };
    for kind in Kind::ALL {
        let spec = kind.spec();
        let line = interface(kind.word()).unwrap_or_else(|| panic!("{}", kind.word()));
        let key = if spec.key == KeyRule::Optional {
            " key?: string; "
        } else {
            " key: string; "
        };
        assert!(line.contains(key), "{line}");
        for field in spec.fields {
            let mark = if field.required { "" } else { "?" };
            let member = alloc::format!(" {}{mark}: ", field.name);
            assert_eq!(line.matches(&member).count(), 1, "{line}: {}", field.name);
        }
        assert_eq!(
            line.contains(" children"),
            spec.children.is_some(),
            "{line}"
        );
        // A kept name is there only once a minor defined it.
        for reserved in RESERVED_FIELDS {
            let defined = spec.fields.iter().any(|field| field.name == *reserved);
            assert_eq!(
                line.contains(&alloc::format!(" {reserved}")),
                defined,
                "{line}"
            );
        }
    }
    for reserved in RESERVED_KINDS {
        let defined = Kind::parse(reserved).is_some();
        assert_eq!(interface(reserved).is_some(), defined, "{reserved}");
    }
}

#[test]
fn a_field_of_a_later_minor_says_since_when() {
    use crate::view::kind::{Field, Shape};
    let field = |name, since, required| Field {
        name,
        since,
        required,
        shape: Shape::Bool,
    };
    assert_eq!(
        view::fields(&[field("first", 1, true), field("later", 2, false)]),
        "first: boolean; /** @since 1.2 */ later?: boolean;"
    );
}

#[test]
fn what_is_newer_than_what_holds_it_says_since_when() {
    use crate::protocol::{UI_EVENTS, UiMember, UiShape};
    let member = |since, required| UiMember {
        name: "copy",
        since,
        shape: UiShape::Key,
        required,
    };
    assert_eq!(event::member(&member(1, true), 1), "readonly copy: string;");
    assert_eq!(
        event::member(&member(2, false), 1),
        "/** @since 1.2 */ readonly copy?: string;"
    );
    // The events, when what holds them were of 1.0 and when it is of the same minor.
    for (first, dated) in [(0, UI_EVENTS.len()), (1, 0)] {
        let mut found = 0;
        event::events(
            &mut |line: &str| found += usize::from(line.ends_with("@since 1.1 */")),
            first,
        );
        assert_eq!(found, dated, "{first}");
    }
}

/// The line of `text` before the one that starts with `declared`.
fn above<'a>(text: &'a str, declared: &str) -> &'a str {
    let lines: Vec<&str> = text.lines().map(str::trim_start).collect();
    let at = lines.iter().position(|line| line.starts_with(declared));
    lines[at.unwrap_or_else(|| panic!("no {declared}")) - 1]
}

#[test]
fn a_budget_of_a_later_minor_says_what_it_counts_and_since_when() {
    let text = render();
    let said = above(&text, "type Budget = ");
    let later: Vec<&Budget> = Budget::ALL.iter().filter(|b| b.since() > 0).collect();
    let minors: BTreeSet<u16> = later.iter().map(|budget| budget.since()).collect();
    assert_eq!(said.matches("@since").count(), minors.len(), "{said}");
    for budget in later {
        assert!(said.contains(&alloc::format!("{}: what ", budget.name())));
        assert!(said.contains(&since(budget.since())), "{said}");
    }
}

/// What an author gets wrong first, said where the editor shows it.
#[test]
fn the_declaration_file_says_how_rows_fields_and_bindings_are_named() {
    let text = render();
    let before = |declared: &str| above(&text, declared);
    assert!(before("type Target = ").contains("list and row, a row of a list;"));
    for bound in ["type Text = ", "type Flag = "] {
        let said = before(bound).contains("bind: \"<source>.<field>\", a value geppio.ui.values");
        assert!(said, "{bound}");
    }
    // Which nodes show all of a value, and what an author does with a text that comes in pieces.
    let written = before("type Written = ");
    for said in [
        "at most 4,096 UTF-16 units, or bind: \"<source>.<field>\", a value geppio.ui.values sets, \
         all of it",
        "a link in it shows its address and cannot be pressed",
        "Put a text that grows or is long in a value and not in the tree, with growing while more \
         of it is to come",
        "at most 16,384 blocks",
        "or set the whole of it again: one that does not begin with what it was is another text",
        "a word of 1 to 32 of a to z, 0 to 9, +, #, . and -;",
    ] {
        assert!(written.contains(said), "{said}");
    }
    let values = before("values(source: string,");
    assert!(values.contains("each a text of at most 262,144 UTF-16 units, true or false"));
    assert!(values.contains("any other node its first 4,096 units"));
    assert!(values.contains("A text cut between the two halves of a character is refused."));
    assert!(
        values
            .contains("a letter a to z, then such letters, digits and single hyphens, at most 32")
    );
    assert!(values.contains(
        "at most 262,144 bytes (messageSize), and the plugin's values at most 1,024 fields and \
         1,048,576 bytes (uiValues); one that is refused sets nothing"
    ));
    let on = before("on(surface: string,");
    for said in [
        "a widget, a panel or a status item",
        "A name that the manifest does not have is not refused, and hears of nothing.",
        "Set it while the module starts, or the first events are lost.",
        "not its message, which may quote what the person wrote.",
    ] {
        assert!(on.contains(said), "{said}");
    }
    let show = before("show(surface: string)");
    assert!(show.contains("A widget opens where the person placed it in the layout"));
    assert!(show.contains("Accepted does not say that it opened"));
    let render = before("render(surface: string,");
    assert!(render.contains("While the surface is closed, as a widget without a place in the"));
    assert!(render.contains("what is asked for in two events has no order"));
    assert!(
        render.contains("One past 38 levels of lists and objects, or 65,520 values, is not sent")
    );
    assert!(render.contains("at most 1,048,576 bytes (uiTrees)"));
    assert!(render.contains("30 trees as they come and then about 15 a second (these numbers may"));
    assert!(values.contains("What is set is shown at a pace like that of the trees"));
    for refused in ["focus(surface: string,", "show(surface: string)"] {
        let when =
            "handles activate, select, change or submit, less than 2,000 ms after the person";
        assert!(before(refused).contains(when), "{refused}");
    }
    assert!(before("type Event = ").contains("because more than 16 waited"));
}

/// What an author has to know of a text that comes in pieces, and of the button that copies one.
#[test]
fn the_declaration_file_says_how_a_text_grows_and_is_copied() {
    let text = render();
    let append = above(&text, "append(source: string,");
    for said in [
        "how many UTF-16 units the text of that field has before it, 0 for none",
        "It is a length and does not say which text that is",
        "wait for the answers to the pieces",
        "a piece does not end inside a character",
        "what those of one delivery make has at most 16,777,216 bytes (uiValues)",
        "await an answer and send the piece again; refused once more",
    ] {
        assert!(append.contains(said), "{said}");
    }
    let button = above(&text, "interface CopyButtonNode ");
    for said in [
        "in the same row of a list, or outside all rows, as the button is",
        "off while the richText is hidden, still grows, or is not shown to its end",
        "one that does not say growing takes the keyboard from the button",
        "geppio.ui.focus puts no focus on it",
    ] {
        assert!(button.contains(said), "{said}");
    }
    let budget = above(&text, "type Budget = ");
    assert!(budget.contains("the whole texts that the pieces of one delivery make"));
}

/// The lines of the API's `ui`, without the braces that hold them.
fn interface_lines(text: &str) -> Vec<&str> {
    namespace_lines(text, "ui")
}

/// The lines of one namespace of the API.
fn namespace_lines<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let open = alloc::format!("      readonly {name}: {{");
    let inside = text.lines().skip_while(|line| *line != open).skip(1);
    inside.take_while(|line| *line != "      };").collect()
}

/// Every method, event and member of the interface's tables is in the file, and nothing else is
/// in its `ui`.
#[test]
fn the_declaration_file_matches_the_contract() {
    use crate::protocol::{RESERVED_EVENTS, RESERVED_MEMBERS, RESERVED_METHODS, UI_EVENTS};
    let text = render();
    let declared: Vec<&str> = interface_lines(&text)
        .into_iter()
        .map(str::trim_start)
        .filter(|line| !line.starts_with("/**"))
        .collect();
    let methods = METHODS.iter().filter(|spec| spec.name.starts_with("ui."));
    let mut expected: Vec<&str> = methods.map(|spec| spec.declaration).collect();
    expected.push("on(surface: string, handler: (event: Ui.Event) => void | Promise<void>): void;");
    assert_eq!(declared, expected);
    // A method newer than the first level says since when, and so does the handler.
    let since = interface_lines(&text)
        .into_iter()
        .filter(|line| line.ends_with("@since 1.1 */"));
    assert_eq!(since.count(), expected.len());

    let interface = |event: &str| {
        let start = alloc::format!("Event {{ readonly event: \"{event}\"; ");
        text.lines().find(|line| line.contains(&start))
    };
    for spec in UI_EVENTS {
        let line = interface(spec.name).unwrap_or_else(|| panic!("{}", spec.name));
        let own = spec.members.iter().map(|m| (m.name, m.required));
        let every = [("event", true), ("surface", true), ("dropped", true)];
        for (name, required) in own.chain(every) {
            let mark = if required { "" } else { "?" };
            let member = alloc::format!(" readonly {name}{mark}: ");
            assert_eq!(line.matches(&member).count(), 1, "{line}: {name}");
        }
        assert_eq!(line.matches("readonly ").count(), spec.members.len() + 3);
    }
    assert_eq!(
        text.matches("Event { readonly event: ").count(),
        UI_EVENTS.len()
    );
    // What names a node for `ui.focus` is what its params hold besides the surface, a row never by
    // its key.
    let target = text.lines().find(|line| line.contains(" type Target = "));
    let shapes: Vec<&str> = target
        .unwrap_or_default()
        .split(['=', '|'])
        .skip(1)
        .collect();
    assert_eq!(
        shapes,
        [
            " { key: string; list?: never; row?: never } ",
            " { list: string; row: string; key?: string };"
        ]
    );
    for param in Method::UiFocus.spec().params {
        let named = |shape: &&str| shape.contains(&alloc::format!(" {}", param.name));
        assert_eq!(shapes.iter().all(named), param.name != "surface");
    }

    for reserved in RESERVED_EVENTS {
        assert_eq!(interface(reserved), None, "{reserved}");
    }
    for reserved in RESERVED_METHODS {
        let (space, name) = reserved.split_once('.').unwrap();
        let start = alloc::format!("{name}(");
        let found = space == "ui" && declared.iter().any(|line| line.starts_with(&start));
        assert!(!found, "{reserved}");
    }
    for reserved in RESERVED_MEMBERS {
        let member = alloc::format!("readonly {reserved}");
        let found = text
            .lines()
            .any(|l| l.contains("Event {") && l.contains(&member));
        assert!(!found, "{reserved}");
    }
}

/// What a plugin is told of projects: the two methods, the one event without details, and the
/// three members of a project. Nothing of where one is, of who made it or of who else sees it.
#[test]
fn the_declaration_file_says_three_things_of_a_project() {
    let text = render();
    let declared: Vec<&str> = namespace_lines(&text, "projects")
        .into_iter()
        .map(str::trim_start)
        .filter(|line| !line.starts_with("/**"))
        .collect();
    assert_eq!(
        declared,
        [
            "list(): Promise<Project[]>;",
            "get(project: string): Promise<Project>;",
            "on(event: \"changed\", handler: () => void | Promise<void>): void;",
        ]
    );
    let since = namespace_lines(&text, "projects")
        .into_iter()
        .filter(|line| line.ends_with("@since 1.1 */"));
    assert_eq!(since.count(), declared.len());
    let project = "    interface Project { readonly key: string; readonly name: string; \
                   readonly trusted: boolean }";
    assert_eq!(text.lines().filter(|line| *line == project).count(), 1);
    assert!(above(&text, project.trim_start()).ends_with("@since 1.1 */"));
    // The reason of the one refusal never says which of the two it is.
    let denied = text.lines().filter(|line| line.contains("/** project: "));
    let denied: Vec<&str> = denied.collect();
    assert_eq!(denied.len(), 1);
    assert!(denied[0].contains("not shared with this plugin, or not there; nothing says which"));
}

#[test]
fn the_file_is_deterministic_text() {
    let text = render();
    assert_eq!(text, render());
    assert!(text.starts_with("// geppio-plugin.d.ts: API 1.1. Generated by geppio-plugin-api"));
    assert!(text.ends_with("}\n") && !text.ends_with("\n\n"));
    assert!(!text.contains('\r') && !text.contains('\t'));
    assert!(text.is_ascii());
    let key = alloc::format!(
        "/** Key: 1 to 128 bytes of UTF-8, without control characters, \" or {}. */",
        '\\'
    );
    assert!(text.contains(&key));
    assert!(text.contains(
        "/** Value: not null; at most 32 levels, and 65,536 bytes in the host's JSON encoding \
         (enforced by the host). */"
    ));
    assert!(text.contains(
        "/** afterMs and everyMs: 1,000 to 86,400,000. Replaces a timer of the same name, but \
         one that the module sets with the same numbers while it starts goes on as it was. An \
         event that the timer fired and that waits still comes. Timers last while GeppIO runs, \
         and end before that with an update, with Stop, Pause and Disable, and when failures \
         suspend the plugin; after an end by a slow computer they wait 10 seconds, twice as long \
         each time, up to 10 minutes, and then each that is due fires once (enforced by the \
         host). Set them while the module starts, at its top level or in what that awaits: set \
         later, a timer begins its wait anew at each start. For a long interval, take a shorter \
         one and keep in storage when the job last ran. */"
    ));
    assert!(text.contains(
        "/** Input and result: each at most 253,952 bytes in the host's JSON encoding and 32 \
         levels, and it weighs at most 524,288: about its bytes, 24 for each value in it, lists \
         and objects included, 88 more for each text, list and object, 112 for each new key, \
         about its bytes once more for a text of Latin letters with a character past U+00FF (a \
         dash, an emoji), 24 for a number with a fraction or a control character, 448 for a \
         number written with an exponent, and 2,800 for one of 1e250 or more or under 2.3e-308. \
         One text within those bytes fits"
    ));
    assert!(text.contains(
        "at most 4,096 nodes in 16 levels, the request at most 262,144 bytes; a segmented has at \
         most 32 options and a tabs 64 tabs."
    ));
    assert!(text.contains(
        "/** Only while the plugin handles activate, select, change or submit, less than 2,000 ms \
         after the person did it; otherwise \"unavailable\". Accepted does not say that the focus \
         moved (enforced by the host). @since 1.1 */"
    ));
}

/// What a comment states is what the crate enforces, or marked as the host's.
#[test]
fn comments_state_enforced_limits() {
    use crate::id::StorageKey;
    // The key rule the comment states.
    assert!(StorageKey::parse("a").is_ok());
    assert!(StorageKey::parse(&"k".repeat(128)).is_ok());
    assert!(StorageKey::parse("").is_err());
    assert!(StorageKey::parse(&"k".repeat(129)).is_err());
    for refused in ["a\"b", "a\u{1}b", "a\u{7f}b", "a\u{85}b"] {
        assert!(StorageKey::parse(refused).is_err(), "{refused:?}");
    }
    let backslash = alloc::format!("a{}b", '\\');
    assert!(StorageKey::parse(&backslash).is_err());
    // Every comment that states a limit the crate does not enforce says so.
    let text = render();
    for line in text
        .lines()
        .filter(|line| line.trim_start().starts_with("/**"))
    {
        let hosted = line.contains("(enforced by the host)");
        let crate_rule = line.contains("Key: ")
            || line.contains("Input and result")
            || line.contains("Payload: ")
            || line.contains("Names a node: ")
            || line.contains("@since");
        assert!(hosted || crate_rule, "unmarked: {line}");
    }
}
