//! The writer of the values that plugin code sends: their JSON text, never more than the host can
//! read in a frame, and of a value for another plugin never more than one may be long or weigh. It
//! counts what the answers to calls weigh too, which is what ends a turn before all is run.

use std::cell::{Cell, RefCell};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use rquickjs::function::This;
use rquickjs::qjs;
use rquickjs::{Atom, Ctx, Exception, Function, Object, Value};

use crate::names::Names;

/// What a value may hold so that the host can read any frame it goes out in (`VALUE_DEPTH` and
/// `VALUE_PARTS` of the contract): its levels of lists and objects, and its parts, each list,
/// object, text, number, true, false and null being one. A frame the host cannot read ends the
/// instance.
const LEVELS: u32 = 32;
const PARTS: u32 = 65_520;

/// The levels of a tree for a surface: those of a frame (`FRAME_DEPTH` of the contract) without the
/// two that the request around it takes. One within the limits of a tree has fewer.
const TREE_LEVELS: u32 = 38;

/// How long a value for another plugin may be, what it may weigh, and what its parts weigh beside
/// their text: the contract's numbers of the same names.
const VALUE_BYTES: usize = 253_952;
const VALUE_WEIGHT: usize = 524_288;
const PART_WEIGHT: usize = 24;
const BLOCK_WEIGHT: usize = 88;
const EXPONENT_WEIGHT: usize = 448;
const EXTREME_WEIGHT: usize = 2_800;
const LONG_NUMBER: f64 = 9_007_199_254_740_992.0;

/// Once the answers to calls written in one turn of the host weigh so much, the turn ends and the
/// jobs left wait for the next: sixteen of the heaviest, a quarter of what all the calls that an
/// instance may have at once can bring. So the time of a turn covers them on a slower computer too.
const TURN_ANSWERS: usize = 16 * VALUE_WEIGHT;

thread_local! {
    /// What the answers to calls written since the host's last operation weigh so far.
    static ANSWERED: Cell<usize> = const { Cell::new(0) };
}

/// The host begins an operation: no answer is written in it yet.
pub fn begin_turn() {
    ANSWERED.set(0);
}

/// Whether the answers written since the host's last operation weigh what a turn may write
/// (`TURN_ANSWERS`).
pub fn turn_is_full() -> bool {
    ANSWERED.get() >= TURN_ANSWERS
}

/// What [`writer`] gives in place of a text: the host could not read the value, or would refuse it
/// as too large.
const NO_VALUE: i32 = 1;
const TOO_LARGE: i32 = 2;

/// The prelude's way to write a value that plugin code sends: `write(value, another, answer, tree)`
/// gives the JSON text the language's serialization makes, `undefined` where that makes none, or
/// [`NO_VALUE`] or [`TOO_LARGE`]; it throws nothing. `another`: the value goes to another plugin,
/// so writing ends before the part with which it would be too long or too heavy ([`Scale`]), and
/// many large answers in one delivery take about as long as so many of the most that may be sent.
/// The host weighs it whole. `answer`: it is one to a call, whose parts count for the turn
/// ([`TURN_ANSWERS`]), those before the one that was too much included. `tree`: it is one for a
/// surface, which may have [`TREE_LEVELS`] instead of [`LEVELS`].
///
/// The value is looked at twice, since a member may be written as what it is not: each member as
/// it is reached ([`refused`]), then the text ([`scan`]). Both are native because a value may
/// hold very many members, and all is done within the time of the delivery that sends it.
pub fn writer<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Function<'js>> {
    let refused = refused(ctx)?;
    Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>,
              value: Value<'js>,
              another: bool,
              answer: bool,
              tree: bool|
              -> Value<'js> {
            let levels = if tree { TREE_LEVELS } else { LEVELS };
            let end = Rc::new(Cell::new(NO_VALUE));
            let scale = another.then(|| Scale {
                answer,
                ..Scale::default()
            });
            let written = member(&ctx, refused, scale, &end)
                .and_then(|member| ctx.json_stringify_replacer(value, member))
                .and_then(|text| match text {
                    Some(text) => Ok((scan(&text, levels)?, text.into_value())),
                    None => Ok((None, Value::new_undefined(ctx.clone()))),
                });
            match written {
                Ok((None, text)) => text,
                Ok((Some(found), _)) => Value::new_int(ctx, found),
                Err(_) => {
                    // What was thrown is told by the number alone.
                    let _ = ctx.catch();
                    Value::new_int(ctx, end.get())
                }
            }
        },
    )
}

/// The classes of the objects that a value may not hold, and that its text would not show: a
/// number, string or boolean in an object of its own, which is written as if it had none, and a
/// JSON text to be written as it stands.
fn refused(ctx: &Ctx<'_>) -> rquickjs::Result<[qjs::JSClassID; 4]> {
    let object: Function = ctx.globals().get("Object")?;
    let json: Object = ctx.globals().get("JSON")?;
    let as_it_stands: Function = json.get("rawJSON")?;
    Ok([
        class_of(&object.call((0,))?),
        class_of(&object.call(("",))?),
        class_of(&object.call((false,))?),
        class_of(&as_it_stands.call(("0",))?),
    ])
}

/// What the serialization calls with each member as it reaches it: it gives the member back, or
/// throws and says why in `end`. It throws at an object of a class in `refused`, at a number that
/// is not finite, which would be written as null, and at the part that is too much for `scale`.
fn member<'js>(
    ctx: &Ctx<'js>,
    refused: [qjs::JSClassID; 4],
    scale: Option<Scale<'js>>,
    end: &Rc<Cell<i32>>,
) -> rquickjs::Result<Function<'js>> {
    let end = Rc::clone(end);
    Function::new(
        ctx.clone(),
        move |holder: This<Value<'js>>,
              key: Value<'js>,
              member: Value<'js>|
              -> rquickjs::Result<Value<'js>> {
            if member.as_float().is_some_and(|number| !number.is_finite())
                || (member.is_object() && refused.contains(&class_of(&member)))
            {
                return Err(Exception::throw_type(
                    member.ctx(),
                    "not a value JSON can carry",
                ));
            }
            if let Some(scale) = &scale
                && let Some(why) = scale.refuses(&holder, &key, &member)?
            {
                end.set(why);
                return Err(Exception::throw_range(member.ctx(), "not to be written"));
            }
            Ok(member)
        },
    )
}

/// What a value for another plugin takes so far. Each part is counted before it is written, as the
/// host counts it but for three things, so that the host's sum is never the smaller one: the last
/// digits of a number with a fraction or of 2^53 and more, a set of keys, and a byte of what is
/// empty. What an object leaves out (`undefined`, a function, a symbol) is no part of the value.
#[derive(Default)]
struct Scale<'js> {
    /// Whether it is an answer to a call.
    answer: bool,
    /// The length of its text, in UTF-8.
    length: Cell<usize>,
    /// What its parts weigh beside their text.
    beside: Cell<usize>,
    /// Whether the value itself came, which is given as a member without a name.
    begun: Cell<bool>,
    /// The names of members it has: the instance that is given the value holds each once.
    names: RefCell<Names<u32, Name<'js>, Text>>,
}

/// A name that a value has: held, so that neither its text nor its number becomes another's.
struct Name<'js> {
    text: Value<'js>,
    _atom: Atom<'js>,
}

/// A text as it is written.
#[derive(Clone, Copy)]
struct Text {
    /// Its length in UTF-8, with its quotes and escapes.
    length: usize,
    /// What its control characters weigh, each time it is written.
    controls: usize,
    /// What it takes beside its length where it is held.
    held: usize,
}

impl<'js> Scale<'js> {
    /// Counts `member`, which `holder` has as `key`: why it is not to be written, when the value
    /// may not go to another plugin with it.
    fn refuses(
        &self,
        holder: &Value<'js>,
        key: &Value<'js>,
        member: &Value<'js>,
    ) -> rquickjs::Result<Option<i32>> {
        let itself = !self.begun.replace(true);
        let listed = !itself && is_list(holder)?;
        // What most members are is asked first: there may be very many.
        let number = member.as_number();
        let left_out = number.is_none()
            && (member.is_undefined() || member.is_function() || member.is_symbol());
        if left_out && !listed {
            return Ok(None);
        }
        // The text of the member, and what it weighs beside: `null` where a list has none.
        let (mut length, mut beside) = if let Some(number) = number {
            (digits(number), slowness(number))
        } else if left_out || member.is_null() {
            ("null".len(), 0)
        } else if member.is_object() {
            // One bracket: the other stands for the comma that the first in it has not.
            (1, BLOCK_WEIGHT)
        } else if member.is_string() {
            match text(member, self.room())? {
                Ok(text) => (text.length, text.held + text.controls),
                Err(why) => return Ok(Some(why)),
            }
        } else if member.as_bool() == Some(false) {
            ("false".len(), 0)
        } else {
            ("true".len(), 0)
        };
        beside += PART_WEIGHT;
        if !itself {
            length += ",".len();
        }
        if !itself && !listed {
            let (name, new) = match self.name(key)? {
                Ok(name) => name,
                Err(why) => return Ok(Some(why)),
            };
            length += name.length + ":".len();
            beside += name.controls;
            if new {
                beside += PART_WEIGHT + name.held;
            }
        }
        self.length.set(self.length.get() + length);
        self.beside.set(self.beside.get() + beside);
        if self.answer {
            ANSWERED.set(ANSWERED.get() + length + beside);
        }
        let length = self.length.get();
        let fits = length <= VALUE_BYTES && length + self.beside.get() <= VALUE_WEIGHT;
        Ok((!fits).then_some(TOO_LARGE))
    }

    /// The most characters that a text may still have: each takes a byte at least.
    fn room(&self) -> usize {
        let length = self.length.get();
        let weight = length + self.beside.get();
        let bytes = VALUE_BYTES.saturating_sub(length);
        bytes.min(VALUE_WEIGHT.saturating_sub(weight))
    }

    /// The text of the name `key`, and whether the value has it for the first time.
    fn name(&self, key: &Value<'js>) -> rquickjs::Result<Result<(Text, bool), i32>> {
        let mut names = self.names.borrow_mut();
        // The engine gives a name by the one text it holds of it, but for those that are numbers.
        if let Some(known) = names.expected(|name| name.text.as_raw() == key.as_raw()) {
            return Ok(Ok((known, false)));
        }
        let atom = Atom::from_value(key.ctx().clone(), key)?;
        let number = number_of(&atom);
        if let Some(known) = names.find(&number) {
            return Ok(Ok((known, false)));
        }
        let known = match text(key, self.room())? {
            Ok(known) => known,
            Err(why) => return Ok(Err(why)),
        };
        let name = Name {
            text: key.clone(),
            _atom: atom,
        };
        names.add(number, name, known);
        Ok(Ok((known, true)))
    }
}

/// The number the engine has for a name, which the library tells only to a hasher.
fn number_of(name: &Atom<'_>) -> u32 {
    struct Number(u32);
    impl Hasher for Number {
        fn write(&mut self, _: &[u8]) {}
        fn write_u32(&mut self, number: u32) {
            self.0 = number;
        }
        fn finish(&self) -> u64 {
            self.0.into()
        }
    }
    let mut number = Number(0);
    name.hash(&mut number);
    number.0
}

/// Whether the serialization writes the members of `holder` as a list: it is one, or a proxy that
/// stands for one.
fn is_list(holder: &Value<'_>) -> rquickjs::Result<bool> {
    if holder.is_array() {
        return Ok(true);
    }
    if !holder.is_proxy() {
        return Ok(false);
    }
    let mut stands_for = holder.clone();
    while let Some(proxy) = stands_for.as_proxy() {
        stands_for = proxy.target()?.into_value();
    }
    Ok(stands_for.is_array())
}

/// How `value`, a text, is written, or why it is not: [`TOO_LARGE`] when it has more characters, of
/// whatever kind, than there is `room` for, and [`NO_VALUE`] for a lone surrogate, which the host
/// could not read.
fn text(value: &Value<'_>, room: usize) -> rquickjs::Result<Result<Text, i32>> {
    let units = characters(value);
    if units > room {
        return Ok(Err(TOO_LARGE));
    }
    let Some(value) = value.as_string() else {
        return Ok(Err(NO_VALUE));
    };
    let written = value.clone().to_cstring()?;
    let bytes = written.as_bytes();
    let (mut escapes, mut controls, mut wide) = (0, 0, false);
    for (at, byte) in bytes.iter().enumerate() {
        match byte {
            b'"' | b'\\' | 8 | b'\t' | b'\n' | 12 | b'\r' => escapes += 1,
            0..=31 => controls += 1,
            // The first byte of a surrogate, which only a lone one has here.
            0xed if bytes.get(at + 1).is_some_and(|next| *next >= 0xa0) => {
                return Ok(Err(NO_VALUE));
            }
            // The first byte of a character past U+00FF.
            0xc4.. => wide = true,
            _ => {}
        }
    }
    // A control character is written by its number, in six characters (`\u001b`).
    let length = bytes.len() + 2 + escapes + 5 * controls;
    let second_bytes = if wide {
        2 * PART_WEIGHT + (2 * units).saturating_sub(bytes.len())
    } else {
        0
    };
    Ok(Ok(Text {
        length,
        controls: controls * PART_WEIGHT,
        held: BLOCK_WEIGHT + second_bytes,
    }))
}

/// How long the text of `number` is at least: a whole number's digits, and what every other has.
fn digits(number: f64) -> usize {
    let sign = usize::from(number < 0.0);
    let size = number.abs();
    if size >= LONG_NUMBER || number.fract() != 0.0 {
        return sign + "0.1".len();
    }
    // Whole and under 2^53, so nothing is lost.
    let whole = size as u64;
    sign + whole.checked_ilog10().map_or(1, |last| last as usize + 1)
}

/// What a number weighs for the time it takes to write: more when its text has an exponent, and the
/// most for the largest, and for the smallest, for which the engine tries nearly every length.
fn slowness(number: f64) -> usize {
    let size = number.abs();
    if size >= 1e250 || number.is_subnormal() {
        EXTREME_WEIGHT
    } else if size >= 1e21 || (size > 0.0 && size < 1e-6) {
        EXPONENT_WEIGHT
    } else if number.fract() != 0.0 || size >= LONG_NUMBER {
        PART_WEIGHT
    } else {
        0
    }
}

/// The length of a text, in UTF-16 units.
fn characters(text: &Value<'_>) -> usize {
    let mut length = 0;
    // SAFETY: `text` is a live value of this instance's context, and `length` outlives the call; of
    // a text the engine reads the length it keeps, and runs no code of the plugin.
    let read =
        unsafe { qjs::JS_GetLength(text.ctx().as_raw().as_ptr(), text.as_raw(), &mut length) };
    if read < 0 {
        // Nothing of the engine's may stay thrown behind a call that goes on.
        let _ = text.ctx().catch();
        return 0;
    }
    usize::try_from(length).unwrap_or(0)
}

/// Why the host could not read `text`, a value as the serialization wrote it: [`NO_VALUE`] for a
/// lone surrogate or more than `levels` lists and objects one in another, and [`TOO_LARGE`] for
/// more than [`PARTS`] values, every list, object and scalar, as the contract's strict reader
/// counts them.
fn scan(text: &rquickjs::String<'_>, levels: u32) -> rquickjs::Result<Option<i32>> {
    let text = text.clone().to_cstring()?;
    let mut rest = text.as_bytes().iter();
    let (mut level, mut count) = (0, 1);
    while let Some(byte) = rest.next() {
        match byte {
            b'"' => {
                while let Some(byte) = rest.next() {
                    match byte {
                        b'"' => break,
                        // A lone surrogate is written by its number, and nothing else begins so.
                        b'\\' if rest.as_slice().starts_with(b"ud") => return Ok(Some(NO_VALUE)),
                        b'\\' => {
                            rest.next();
                        }
                        _ => {}
                    }
                }
            }
            b'[' | b'{' => {
                level += 1;
                if level > levels {
                    return Ok(Some(NO_VALUE));
                }
                // The first part in it; a comma stands before each other.
                if !matches!(rest.as_slice().first(), Some(b']' | b'}')) {
                    count += 1;
                }
            }
            b']' | b'}' => level -= 1,
            b',' => count += 1,
            _ => {}
        }
        if count > PARTS {
            return Ok(Some(TOO_LARGE));
        }
    }
    Ok(None)
}

/// The engine's class of an object; no object's of any other value.
fn class_of(value: &Value<'_>) -> qjs::JSClassID {
    // SAFETY: `value` is a live value of this instance's context; the call only reads its tag
    // and, of an object, its class.
    unsafe { qjs::JS_GetClassID(value.as_raw()) }
}
