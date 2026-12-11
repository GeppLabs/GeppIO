//! Whole numbers as the user reads them, per language: the digits in groups of three, with
//! a comma between the groups in English (`100,000`) and a full stop in pt-BR (`100.000`).

use crate::Locale;

/// `n` with its digits in groups of three as `locale` writes them: `100,000` in English and
/// `100.000` in pt-BR. A number below 1,000 has no separator.
pub fn number(locale: Locale, n: u64) -> String {
    let separator = match locale {
        Locale::En => ',',
        Locale::PtBr => '.',
    };
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(digit);
    }
    out
}
