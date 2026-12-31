use super::*;
use crate::draw::fill::{DRAW_COST, VIEW_COST};
use crate::written::{As, Read};

/// What the blocks of a text are worth, in order.
fn of(text: &str, how: As) -> Vec<Worth> {
    let read = Read::whole(text, how);
    read.from(0).map(|own| own.worth.clone()).collect()
}

/// So many letters from `first` on, in words of seven.
fn words(first: char, letters: usize) -> String {
    let of = |at: usize| match at % 8 {
        7 => ' ',
        nth => char::from_u32(u32::from(first) + (nth + at / 8) as u32 % 20).unwrap_or(first),
    };
    (0..letters).map(of).collect()
}

/// The library ends a block where it is as much as one draw may be, whatever it is written in, so each is
/// there whole. That does not hold for the signs in it that were not drawn yet: those come before it.
#[test]
fn no_block_is_more_than_a_draw() {
    let scripts = [
        ("Latin", 'a'),
        ("Cyrillic", '\u{430}'),
        ("Hebrew", '\u{5d0}'),
        ("Arabic", '\u{628}'),
        ("Hindi", '\u{915}'),
        ("Han", '\u{4e00}'),
        ("Hangul", '\u{ac00}'),
        ("emoji", '\u{1f600}'),
    ];
    let latin = words('a', 4_000);
    for (what, first) in scripts {
        let own = words(first, 9_000);
        let mixed: String = own
            .chars()
            .zip(latin.chars())
            .flat_map(|(a, b)| [a, b])
            .collect();
        let looks: String = own.split(' ').map(|word| format!("**{word}** ")).collect();
        for (how, text) in [("alone", &own), ("mixed", &mixed), ("looks", &looks)] {
            for as_ in [As::Formatted, As::Code] {
                for (nth, worth) in of(text, as_).iter().enumerate() {
                    let fresh = worth.fresh;
                    assert!(fresh <= DRAW_COST, "{what} {how} {as_:?} {nth}: {fresh}");
                    assert!(
                        worth.again <= VIEW_COST / 4,
                        "{what} {how}: {}",
                        worth.again
                    );
                }
            }
        }
    }
}

/// A sign that may cost much is told once for each face that it has in the block, in the order of the
/// text; the letters of an alphabet cost nothing apart.
#[test]
fn a_block_tells_the_signs_that_may_cost_much() {
    let face = |strong, slant, mono| Face::Written {
        size: Size::Text,
        strong,
        slant,
        mono,
    };
    let own = of(
        "\u{4e00}a\u{4e01}\u{4e00} **\u{4e00}b** *\u{4e01}* `\u{4e01}`",
        As::Formatted,
    );
    let [own] = &own[..] else {
        panic!("it is one block");
    };
    let plain = face(false, false, false);
    let signs = [
        (plain, '\u{4e00}'),
        (plain, '\u{4e01}'),
        (face(true, false, false), '\u{4e00}'),
        (face(false, true, false), '\u{4e01}'),
        (face(false, false, true), '\u{4e01}'),
    ];
    assert_eq!(*own.signs, signs);
    let faces = |text: &str, how: As| -> Vec<Face> {
        let all = of(text, how);
        all.iter()
            .flat_map(|own| own.signs.iter().map(|(own, _)| *own))
            .collect()
    };
    let of_heading = |size| Face::Written {
        size,
        strong: true,
        slant: false,
        mono: false,
    };
    assert_eq!(
        faces("# \u{4e00}\n## \u{4e00}\n### \u{4e00}", As::Formatted),
        [Size::Heading(1), Size::Heading(2), Size::Text].map(of_heading)
    );
    let of_code = Face::Written {
        size: Size::Code,
        strong: false,
        slant: false,
        mono: true,
    };
    assert_eq!(faces("\u{4e00}", As::Code), [of_code]);
    assert!(faces("no sign of them", As::Formatted).is_empty());
}

/// What stands beside a block is paid with it, and what a code has around its lines with its first
/// block alone.
#[test]
fn a_block_is_worth_what_is_drawn_with_it() {
    let alone = &of("words", As::Formatted)[0];
    let inside = &of("> - words", As::Formatted)[0];
    assert_eq!(inside.again, alone.again + 2 * cost::LEVEL);
    assert_eq!(inside.fresh, alone.fresh + 2 * cost::LEVEL);
    let rule = &of("---", As::Formatted)[0];
    assert_eq!(
        (rule.again, rule.fresh),
        (cost::PART + cost::DIVIDER, cost::PART + cost::DIVIDER)
    );
    let code = "let own = 1;\n".repeat(200);
    let code = of(&code, As::Code);
    assert!(code.len() > 2 && code[0].lines == code[1].lines);
    assert_eq!(code[0].again, code[1].again + cost::OF_CODE);
    assert_eq!(code[0].fresh, code[1].fresh + cost::OF_CODE);
    assert!(code[0].wide > 0 && code[0].again < code[0].fresh);
}
