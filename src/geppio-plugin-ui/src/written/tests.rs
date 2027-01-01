use geppio_plugin_api::limits::{AREA_BLOCKS, UI_TEXT_UNITS};
use geppio_plugin_api::text::{combining, invisible, joiner};
use geppui::rich_text::BlockKind;

use super::*;
use crate::testkit::{a_flag, a_text, bind, column, of_field, prepared, set};

/// The fields that a tree shows with a format.
fn shows(fields: &[&str]) -> [Reads; 1] {
    let places = fields.iter().map(|own| (bind(own), As::Formatted));
    [places.collect()]
}

/// What was read of a field of `status`.
fn of<'a>(values: &'a Values, field: &str) -> &'a Arc<Read> {
    let place = (bind(field), As::Formatted);
    values.read(&place).expect("it was read")
}

fn blocks(read: &Read) -> Vec<Block> {
    read.from(0).map(|own| own.block.clone()).collect()
}

/// So many paragraphs, each of which says its number.
fn paragraphs(count: usize) -> String {
    let all: Vec<String> = (0..count).map(|n| format!("paragraph {n}")).collect();
    all.join("\n\n")
}

/// How many blocks of `own` are not the ones that `before` has at their places.
fn new_in(own: &Read, before: &Read) -> usize {
    let is_new = |number: &usize| {
        let (own, had) = (own.passage(*number), before.passage(*number));
        !own.zip(had).is_some_and(|(own, had)| own.is(had))
    };
    (0..own.count()).filter(is_new).count()
}

/// Reads what `shown` show of `values` to its end, in so many turns.
fn read_all(readers: &mut Readers, values: Values, shown: &[Reads]) -> (Values, usize) {
    let (mut values, mut turns) = (values, 0);
    while turns == 0 || readers.is_behind() {
        values = readers.read(&values, shown).unwrap_or(values);
        turns += 1;
        assert!(turns < 200, "it never ends");
    }
    (values, turns)
}

/// What `readers` hold.
fn held(readers: &Readers) -> usize {
    readers.of.values().map(Reading::weight).sum()
}

/// A text that comes in pieces is read once: each piece costs itself and the block that it goes on in,
/// and what stands before that is the same as it was, not a copy.
#[test]
fn a_text_that_grows_is_read_once() {
    let (all, shown) = (paragraphs(300), shows(&["status.a"]));
    let mut readers = Readers::default();
    let mut values = Values::default();
    let mut before: Option<Arc<Read>> = None;
    let ends = (0..all.len()).step_by(29).chain([all.len()]);
    for end in ends.skip(1) {
        values = set(&values, &[("a", a_text(&all[..end]))]);
        values = readers.read(&values, &shown).expect("it is another text");
        let read = of(&values, "status.a").clone();
        assert_eq!((read.size(), read.goes_on()), (end, false));
        if let Some(before) = &before {
            assert!(!read.is(before));
            let first = read.first_new(before);
            // The last paragraph, or the one that the piece ended in.
            assert!(first + 2 >= before.count(), "{first} of {}", before.count());
            let whole = first / TOGETHER;
            let same = zip(&read.groups, &before.groups).take(whole);
            for (own, had) in same {
                assert!(Arc::ptr_eq(own, had));
            }
        }
        before = Some(read);
    }
    let read = of(&values, "status.a");
    assert_eq!(read.count(), 300);
    assert_eq!(blocks(read), blocks(&Read::whole(&all, As::Formatted)));
    for number in [0, 63, 64, 299] {
        let own = read.passage(number).unwrap();
        assert_eq!(&*own.block.text, format!("paragraph {number}"));
        assert_eq!(read.from(number).count(), 300 - number);
    }
    assert!(read.passage(300).is_none());
}

/// A plugin says what a text is, not what came: one that does not begin with what was read is another
/// text, and so is one that was away.
#[test]
fn another_text_is_read_from_its_beginning() {
    let shown = shows(&["status.a"]);
    let mut readers = Readers::default();
    let mut now = |values: &Values, text| {
        let values = set(values, &[("a", text)]);
        readers.read(&values, &shown).expect("it is another one")
    };
    let first = now(&Values::default(), a_text("one\n\ntwo"));
    let next = now(&first, a_text("One\n\ntwo\n\nthree"));
    let [had, own] = [&first, &next].map(|own| of(own, "status.a"));
    assert_eq!((own.first_new(had), new_in(own, had)), (0, 2));
    let shorter = now(&next, a_text("One\n\nt"));
    let own = of(&shorter, "status.a");
    assert_eq!((own.first_new(of(&next, "status.a")), own.count()), (1, 2));
    let gone = now(&shorter, a_flag(true));
    assert!(gone.read(&(bind("status.a"), As::Formatted)).is_none());
    let back = now(&gone, a_text("One\n\nt and more"));
    let whole = Read::whole("One\n\nt and more", As::Formatted);
    assert_eq!(blocks(of(&back, "status.a")), blocks(&whole));
}

/// A turn reads so much of all the texts and no more, wherever that ends; what is left comes in the
/// next ones, and until then the text says that it goes on.
#[test]
fn a_turn_has_an_end() {
    // Two letters of three bytes each and one of one: no turn ends between two.
    let long = "\u{4e00}\u{4e01}x".repeat(TURN / 7 - 10);
    let (short, shown) = ("x".repeat(9_000), shows(&["status.a", "status.b"]));
    let mut values = set(
        &Values::default(),
        &[("a", a_text(&long)), ("b", a_text(&short))],
    );
    let mut readers = Readers::default();
    let mut sizes = Vec::new();
    loop {
        values = readers.read(&values, &shown).unwrap_or(values);
        let both = ["status.a", "status.b"].map(|own| of(&values, own));
        assert_eq!(readers.is_behind(), both.iter().any(|own| own.goes_on()));
        sizes.push(both.map(|own| own.size()));
        if !readers.is_behind() {
            break;
        }
    }
    let rest = TURN - long.len();
    assert_eq!(sizes, [[long.len(), rest], [long.len(), short.len()]]);
    assert_eq!(readers.read(&values, &shown), None, "nothing is left");

    // One that is longer than a turn by itself, in letters.
    let one = "\u{4e00}".repeat(UI_TEXT_UNITS);
    let mut values = set(&Values::default(), &[("a", a_text(&one))]);
    let (mut readers, mut turns, shown) = (Readers::default(), 0, shows(&["status.a"]));
    while turns == 0 || readers.is_behind() {
        values = readers
            .read(&values, &shown)
            .expect("a turn reads some of it");
        turns += 1;
    }
    assert_eq!(turns, 7, "three bytes each, and the end of the last turn");
    assert_eq!(of(&values, "status.a").size(), one.len());
}

/// A turn is for the lines too, each of which may be a block, and for what it compares to see that a text
/// went on. A text whose turn does not come shows what it did.
#[test]
fn a_turn_counts_more_than_letters() {
    let shown = shows(&["status.a", "status.b"]);
    let mut readers = Readers::default();
    let letters = "a\n\n".repeat(UI_TEXT_UNITS / 3);
    let values = set(&Values::default(), &[("a", a_text(&letters))]);
    let first = readers.read(&values, &shown).unwrap();
    let own = of(&first, "status.a");
    assert_eq!(own.count(), TURN / (3 + 2 * LINE) + 1);
    assert!(own.goes_on() && !own.is_cut());

    let (long, short) = ("x".repeat(200_000), "y".repeat(TURN));
    let one = [("a", a_text(&long)), ("b", a_text("before"))];
    let (values, _) = read_all(&mut readers, set(&first, &one), &shown);
    let more = [
        ("a", a_text(&(long.clone() + "more"))),
        ("b", a_text(&short)),
    ];
    let next = readers.read(&set(&values, &more), &shown).unwrap();
    let left = TURN - long.len() / COMPARED - "more".len();
    assert_eq!(of(&next, "status.a").size(), long.len() + 4);
    assert_eq!(of(&next, "status.b").size(), left);

    // Another one as long as a turn, and the other field has another text too.
    let more = [("a", a_text(&"z".repeat(TURN))), ("b", a_text("after"))];
    let (values, _) = read_all(&mut readers, next, &shown);
    let next = readers.read(&set(&values, &more), &shown).unwrap();
    let (was, waits) = (of(&values, "status.b"), of(&next, "status.b"));
    assert_eq!(blocks(waits), blocks(was));
    assert!(waits.goes_on() && !was.goes_on() && readers.is_behind());
    let (values, _) = read_all(&mut readers, next, &shown);
    assert_eq!(
        blocks(of(&values, "status.b")),
        blocks(&Read::whole("after", As::Formatted))
    );
}

/// A field is read once as a code, in however many languages it shows.
#[test]
fn a_thousand_languages_are_one_reading() {
    let codes: Vec<String> = (0..1_000)
        .map(|n| {
            let language = format!(r#""language":"l{n}""#);
            of_field("codeBlock", &format!("c{n}"), "a", &language)
        })
        .collect();
    let codes: Vec<&str> = codes.iter().map(String::as_str).collect();
    let tree = prepared(&column("", &codes));
    let values = set(
        &Values::default(),
        &[("a", a_text(&"x = 1\n".repeat(40_000)))],
    );
    let mut readers = Readers::default();
    let shown = [tree.written().clone()];
    let (values, _) = read_all(&mut readers, values, &shown);
    let own = values
        .read(&(bind("status.a"), As::Code))
        .expect("it was read");
    assert_eq!((readers.of.len(), held(&readers)), (1, own.weight()));
    assert_eq!(own.count(), 40_000_usize.div_ceil(64));
}

/// What is held of all the texts of a plugin has an end. One for which there is no room is cut there: it
/// does not say that more comes, no turn is asked for it, and it goes on once there is room again.
#[test]
fn what_is_held_has_an_end() {
    let fields = ["a", "b", "c", "d"];
    let own = "a\n\n".repeat(UI_TEXT_UNITS / 3);
    let texts = fields.map(|field| (field, a_text(&own)));
    let shown = shows(&["status.a", "status.b", "status.c", "status.d"]);
    let mut readers = Readers::default();
    let mut values = set(&Values::default(), &texts);
    let mut turns = 0;
    while turns == 0 || readers.is_behind() {
        values = readers.read(&values, &shown).expect("each turn reads some");
        assert!(held(&readers) <= MOST, "{}", held(&readers));
        for own in &shown[0].0[..] {
            let own = values.read(own).expect("a turn has each of them");
            assert!(!(own.is_cut() && own.goes_on()), "{turns}");
        }
        turns += 1;
    }
    let all = |values: &Values| {
        fields.map(|own| {
            let own = of(values, &format!("status.{own}"));
            assert!(own.is_cut() && !own.goes_on());
            own.count()
        })
    };
    let [first, second, third, last] = all(&values);
    // The first ones have all the room there is, to the last block.
    assert_eq!(first, AREA_BLOCKS);
    assert!(
        first > second && second > third && third >= last,
        "{second}, {third}, {last}"
    );
    let is_full = |readers: &Readers| MOST - held(readers) < 3 * BLOCK;
    assert!(is_full(&readers), "{}", held(&readers));
    // With no room for both, another text does not wait until there is as much of it.
    let mut values = set(&values, &[("a", a_text(&own.replace('a', "b")))]);
    let mut least = AREA_BLOCKS;
    while least == AREA_BLOCKS || readers.is_behind() {
        values = readers.read(&values, &shown).expect("each turn reads some");
        assert!(held(&readers) <= MOST, "{}", held(&readers));
        least = least.min(of(&values, "status.a").count());
    }
    assert!(least < first && all(&values)[0] == first, "{least}");
    assert!(is_full(&readers), "{}", held(&readers));
    // The field that has the most of it goes, and the others have its room.
    let values = set(&values, &[("a", None)]);
    let shown = shows(&["status.b", "status.c", "status.d"]);
    let (values, _) = read_all(&mut readers, values, &shown);
    assert_eq!(of(&values, "status.b").count(), AREA_BLOCKS);
    assert!(of(&values, "status.c").count() > third);
    assert!(is_full(&readers) && held(&readers) <= MOST);
    // A tree has as much for the texts that are written in it.
    let mut room = 1_000;
    let read = Read::fixed(&own, As::Formatted, &mut room);
    assert!(read.is_cut() && !read.goes_on() && read.count() == 2);
    assert_eq!(room, 1_000 - read.weight());
}

/// A line may be a block of its own, and is none in most texts: what there is room for is read in
/// one turn all the same, for a text of many lines too.
#[test]
fn a_text_is_cut_only_where_there_is_no_room() {
    let room = 400 * 1024;
    let lines = "a line of a code\n".repeat(6_000);
    let words = paragraphs(1_200);
    for (own, how) in [(&words, As::Formatted), (&lines, As::Code)] {
        let whole = Read::whole(own, how);
        assert!(own.len() + own.matches('\n').count() * BLOCK > room);
        for (most, is_cut) in [
            (room, false),
            (whole.weight() + 3 * BLOCK, false),
            (whole.weight() / 2, true),
        ] {
            let mut left = most;
            let read = Read::fixed(own, how, &mut left);
            assert_eq!((read.is_cut(), read.goes_on()), (is_cut, false));
            assert_eq!(left, most - read.weight());
            if is_cut {
                assert!(left < 3 * BLOCK, "{left}");
            } else {
                assert_eq!(blocks(&read), blocks(&whole));
            }
        }
    }
}

/// A text that changes at its end, as by a sign that stands for more to come, is read from its beginning
/// each time, and all but the block at the end stays the same one. An empty one is empty.
#[test]
fn a_text_that_changes_at_its_end_keeps_its_blocks() {
    let shown = shows(&["status.a"]);
    let mut readers = Readers::default();
    let begins = paragraphs(200);
    let says = |words: usize| format!("{begins}\n\n{}|", "word ".repeat(words));
    let values = set(&Values::default(), &[("a", a_text(&says(0)))]);
    let mut values = readers.read(&values, &shown).unwrap();
    let mut new = 0;
    for words in 1..=100 {
        let next = set(&values, &[("a", a_text(&says(words)))]);
        let next = readers.read(&next, &shown).unwrap();
        let (own, before) = (of(&next, "status.a"), of(&values, "status.a"));
        assert_eq!(
            blocks(own),
            blocks(&Read::whole(&says(words), As::Formatted))
        );
        new += new_in(own, before);
        // Groups with nothing new in them are not even other groups.
        let same = zip(&own.groups, &before.groups);
        assert_eq!(same.filter(|(own, had)| Arc::ptr_eq(own, had)).count(), 3);
        values = next;
    }
    assert_eq!(new, 100);
    let values = set(&values, &[("a", a_text(""))]);
    let values = readers.read(&values, &shown).unwrap();
    let own = of(&values, "status.a");
    assert!(own.is_empty() && !own.goes_on() && own.weight() == 0);
}

/// A long text that changes at its end takes more than a turn to be read again. What there was of it stays
/// until there is as much of the new one, so nothing goes from the screen to come back.
#[test]
fn a_long_text_does_not_shrink_while_it_is_read_again() {
    let shown = shows(&["status.a"]);
    let mut readers = Readers::default();
    let begins = format!("{}\n\n", "Some words of it. ".repeat(6)).repeat(2_000);
    let says = |words: usize| format!("{begins}{}|", "word ".repeat(words));
    let values = set(&Values::default(), &[("a", a_text(&says(0)))]);
    let (mut values, _) = read_all(&mut readers, values, &shown);
    for words in 1..=10 {
        let before = of(&values, "status.a").clone();
        values = set(&values, &[("a", a_text(&says(words)))]);
        for turn in 1.. {
            values = readers.read(&values, &shown).unwrap_or(values);
            let own = of(&values, "status.a");
            assert_eq!(own.goes_on(), readers.is_behind(), "{words}, {turn}");
            if !readers.is_behind() {
                assert!(turn > 1, "it is more than a turn");
                assert_eq!((own.count(), new_in(own, &before)), (2_001, 1));
                break;
            }
            assert_eq!(new_in(own, &before), 0, "{words}, {turn}");
            assert_eq!(own.count(), before.count());
        }
    }
    // One that is another again before there was as much of it shows as it comes.
    for (sign, is_there) in [("1", false), ("2", true)] {
        let next = set(&values, &[("a", a_text(&format!("{sign}{}", says(0))))]);
        values = readers
            .read(&next, &shown)
            .expect("a turn reads some of it");
        let first = &of(&values, "status.a").passage(0).unwrap().block.text;
        assert_eq!(first.starts_with(sign), is_there, "{sign}");
    }
}

/// A text that was cut while two of another one were held has a turn to go on in when one of the two went,
/// though nobody sets anything.
#[test]
fn a_text_has_the_room_that_came() {
    let shown = shows(&["status.a", "status.b", "status.c"]);
    // Each of these lines is a block, so a turn reads many of them.
    let says = |sign: &str, count: usize| a_text(&format!("# {sign}\n").repeat(count));
    let mut readers = Readers::default();
    let fields = [("b", says("x", 9_500)), ("c", says("w", 14_000))];
    let values = set(&Values::default(), &fields);
    let (values, _) = read_all(&mut readers, values, &shown);
    let values = set(&values, &[("b", says("y", 9_500))]);
    let values = readers.read(&values, &shown).expect("there is another");
    let own = of(&values, "status.b");
    assert_eq!((own.count(), own.goes_on()), (9_500, true));
    assert_eq!(&*own.passage(0).unwrap().block.text, "x");
    let values = set(&values, &[("a", says("z", 3_000))]);
    let values = readers.read(&values, &shown).expect("both go on");
    assert!(of(&values, "status.a").is_cut() && !of(&values, "status.b").goes_on());
    assert!(readers.is_behind());
    let (values, turns) = read_all(&mut readers, values, &shown);
    let own = of(&values, "status.a");
    assert_eq!((own.count(), own.is_cut(), turns), (3_000, false, 1));
}

/// So it has one when another text got shorter or went. That is a turn more for each of those and no other:
/// texts that stay cut do not keep each other awake.
#[test]
fn a_text_has_the_room_of_one_that_got_shorter() {
    let shown = shows(&["status.a", "status.b", "status.c", "status.d"]);
    let says = |sign: &str, count: usize| a_text(&format!("{sign}\n\n").repeat(count));
    let begins = || {
        let fields = [("b", says("x", 16_000)), ("d", says("w", 14_000))];
        let mut readers = Readers::default();
        let values = set(&Values::default(), &fields);
        let (values, _) = read_all(&mut readers, values, &shown);
        (readers, values)
    };
    for shorter in [says("y", 1), None] {
        let (mut readers, values) = begins();
        let values = set(&values, &[("a", says("z", 3_000)), ("b", shorter)]);
        let values = readers.read(&values, &shown).expect("it has a beginning");
        assert!(of(&values, "status.a").is_cut() && readers.is_behind());
        let (values, turns) = read_all(&mut readers, values, &shown);
        let own = of(&values, "status.a");
        assert_eq!((own.count(), own.is_cut(), turns), (3_000, false, 1));
    }
    // The last one gives its room back when the first was cut for want of it, long before.
    let (mut readers, values) = begins();
    let (long, short) = (|sign| says(sign, 20_000), |sign| says(sign, 1));
    let fields = [
        ("a", long("z")),
        ("b", short("y")),
        ("c", long("v")),
        ("d", short("u")),
    ];
    let (values, turns) = read_all(&mut readers, set(&values, &fields), &shown);
    let both = ["status.a", "status.c"].map(|own| of(&values, own));
    assert!(both.iter().all(|own| own.is_cut() && own.count() > 12_000));
    // A paragraph is a sign and two lines. One turn more than that takes ended where there was no
    // room.
    let cost = both.iter().map(|own| own.size() / 3 * (3 + 2 * LINE));
    assert_eq!(turns, cost.sum::<usize>().div_ceil(TURN) + 1);
}

/// What no tree shows is not read, and what was read of it is let go of.
#[test]
fn only_what_shows_is_read() {
    let mut readers = Readers::default();
    let values = set(
        &Values::default(),
        &[("a", a_text("one")), ("b", a_text("two"))],
    );
    let read = readers.read(&values, &shows(&["status.a"])).unwrap();
    assert!(read.read(&(bind("status.b"), As::Formatted)).is_none());
    let next = readers.read(&read, &shows(&["status.b"])).unwrap();
    assert!(next.read(&(bind("status.a"), As::Formatted)).is_none());
    assert_eq!(readers.of.len(), 1);
    let none = readers.read(&next, &[]).unwrap();
    assert_eq!((none, readers.of.len()), (values, 0));
}

/// One text may be shown with its format and as a code: it is read for each.
#[test]
fn a_code_is_one_whatever_is_in_it() {
    let text = "# no heading\n```\nno end of it\n```\n\n- no item";
    let read = Read::whole(text, As::Code);
    assert_eq!(read.count(), 1);
    let own = &read.passage(0).unwrap().block;
    assert!(matches!(own.kind, BlockKind::Code(None)), "{own:?}");
    assert!(own.goes_on.is_none() && own.text.contains("# no heading"));
    let formatted = Read::whole(text, As::Formatted);
    assert!(formatted.count() > 1);
    let field = |how| (bind("status.a"), how);
    let places = [field(As::Formatted), field(As::Code)];
    let shown = [Reads::from_iter(places.clone())];
    let values = set(&Values::default(), &[("a", a_text(text))]);
    let values = Readers::default().read(&values, &shown).unwrap();
    let counts = places.map(|own| values.read(&own).unwrap().count());
    assert_eq!(counts, [formatted.count(), 1]);
}

/// A text in a tree comes anew with each tree. What was laid out of it stays there when it is the same
/// one, or goes on from it.
#[test]
fn a_text_in_the_next_tree_is_known_by_what_it_says() {
    let read = |text: &str| Read::whole(text, As::Formatted);
    let (first, same, more) = (read("a\n\nb"), read("a\n\nb"), read("a\n\nb c"));
    assert!(same.is(&first) && !more.is(&first));
    assert_eq!(same.first_new(&first), 2);
    assert_eq!(more.first_new(&first), 1);
    let empty = read(" \n");
    assert!(empty.is_empty() && !first.is_empty());
}

/// Nothing is read twice for a value that came again as it was, or for another field.
#[test]
fn a_change_of_something_else_reads_nothing() {
    let shown = shows(&["status.a"]);
    let mut readers = Readers::default();
    let values = set(&Values::default(), &[("a", a_text("one"))]);
    let values = readers.read(&values, &shown).unwrap();
    let before = of(&values, "status.a").clone();
    for change in [("b", a_text("two")), ("a", a_text("one"))] {
        let values = set(&values, &[change]);
        assert_eq!(readers.read(&values, &shown), None);
        assert!(Arc::ptr_eq(of(&values, "status.a"), &before));
    }
}

/// Two tables say which characters nobody sees and which stand over the letter before them: that of the
/// library, for a text with a format, and the contract's, for every other one. They say the same of every
/// character, or a plugin would find in one of the two what the other does not let through. How many marks
/// stand over one letter is each one's own: three of the library's, and four of the contract's.
#[test]
fn the_library_and_the_contract_know_the_same_characters() {
    // No character is in the planes between, and the last two are for private use as a whole.
    let all = (0..0x4_0000)
        .chain(0xe_0000..0xf_0100)
        .chain(0x10_ff00..=0x10_ffff);
    let all = all.filter_map(char::from_u32);
    // Of these the format goes by the sign and the lines, and both by what a joiner stands after.
    let apart = |own: &char| (' '..='~').contains(own) || "\t\n\r".contains(*own) || joiner(*own);
    let all: Vec<char> = all.filter(|own| !apart(own)).collect();
    for text in all.chunks(50_000) {
        let mut reader = Reader::new();
        for lines in text.chunks(32) {
            for own in lines {
                reader.push(&format!("x{own}{own}{own}{own}x\n"));
            }
            reader.push("\n");
        }
        reader.read();
        let lines = reader.blocks().iter().flat_map(|own| own.text.split('\n'));
        let mut count = 0;
        for (own, line) in zip(text, lines) {
            let stay = match (invisible(*own), combining(*own)) {
                (true, _) => 0,
                (false, true) => 3,
                (false, false) => 4,
            };
            let shown: String = (0..4)
                .map(|nth| if nth < stay { *own } else { '\u{fffd}' })
                .collect();
            assert_eq!(line, format!("x{shown}x"), "U+{:04X}", u32::from(*own));
            count += 1;
        }
        assert_eq!(count, text.len());
    }
}
