//! Draft recovery (`cases/recovery.json`): tokens, SHA-256, the file codec (byte-exact
//! encodings and every rejection), the controls, and in [`coordinator`] and [`editor`] the
//! coordinator scripts (request routing, storage outcomes, tokens in order) and the editor
//! side's debounce and phase machine replayed event by event with the scripted replies.

mod coordinator;
mod editor;

use crate::common::json::{Json, JsonObject, ObjectExt};
use geppio_core::digest::sha256_hex;
use geppio_core::document::recovery::codec::{self, DraftGeneration, GenerationError, StoredDraft};
use geppio_core::document::recovery::controls::{control_label, notice, popover};
use geppio_core::document::recovery::editor::{Phase, RecoveryView};
use geppio_core::document::recovery::{RecoveryChoice, RecoveryStatus};
use geppio_core::document::registry::DocumentId;
use geppio_i18n::{Msg, Text, TextArg};

use crate::common::{
    Cases, EXACT, array, count, flag, fnv1a, get, num, object, pt, pt_arg, pt_text, text,
};

std::thread_local! {
    /// The free-form texts of this thread's cases and the message each stands for.
    static STANDS_FOR: std::cell::RefCell<Vec<(Msg, String)>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

/// The message a case's text stands for. The scripted storage replies and popover
/// states carry free-form texts ("falhou", "x") that the model only passes on, so each
/// distinct text is the message whose pt-BR text it is, or else a Git message set aside
/// for it (recovery never shows one).
pub fn msg_of(text: &str) -> Msg {
    if let Some(msg) = Msg::ALL.into_iter().find(|m| pt(*m) == text) {
        return msg;
    }
    STANDS_FOR.with(|known| {
        let mut known = known.borrow_mut();
        if let Some((msg, _)) = known.iter().find(|(_, t)| t == text) {
            return *msg;
        }
        let msg = Msg::ALL
            .into_iter()
            .filter(|m| m.id().starts_with("git."))
            .nth(known.len())
            .expect("a Git message for each free-form text");
        known.push((msg, text.to_owned()));
        msg
    })
}
/// The case's text of a message: the free-form text it stands for, or its pt-BR text.
pub fn text_of(msg: Msg) -> String {
    STANDS_FOR.with(|known| {
        known
            .borrow()
            .iter()
            .find(|(m, _)| *m == msg)
            .map_or_else(|| pt(msg).to_owned(), |(_, t)| t.clone())
    })
}

pub fn token(n: u64) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}
pub fn spec_text(v: &Json) -> String {
    match v {
        Json::String(s) => s.clone(),
        _ => format!(
            "{}{}{}",
            v.get("prefix").and_then(Json::as_str).unwrap_or(""),
            text(v, "repeat").repeat(num(v, "count") as usize),
            v.get("suffix").and_then(Json::as_str).unwrap_or("")
        ),
    }
}
/// Short texts as themselves, long ones by UTF-16 length, size and FNV-1a.
fn text_out(object: JsonObject, t: &str) -> JsonObject {
    let units = t.encode_utf16().count();
    if units <= 160 {
        object.with("text", t.into())
    } else {
        object
            .with("length", (units as f64).into())
            .with("size", (t.len() as f64).into())
            .with("digest", fnv1a(t).into())
    }
}
fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}
pub fn generation(spec: &Json) -> DraftGeneration {
    DraftGeneration {
        enabled: get(spec, "enabled").as_bool().expect("enabled"),
        records: array(spec, "records")
            .iter()
            .map(|r| StoredDraft {
                key: text(r, "key").to_owned(),
                version: text(r, "version").to_owned(),
                name: text(r, "name").to_owned(),
                bom: flag(r, "bom"),
                text: spec_text(get(r, "text")),
            })
            .collect(),
    }
}
pub fn generation_out(g: &DraftGeneration) -> Json {
    let records = g
        .records
        .iter()
        .map(|r| {
            text_out(
                JsonObject::new()
                    .with("key", r.key.as_str().into())
                    .with("version", r.version.as_str().into())
                    .with("name", r.name.as_str().into())
                    .with("bom", r.bom.into()),
                &r.text,
            )
            .into()
        })
        .collect::<Vec<Json>>();
    JsonObject::new()
        .with("enabled", g.enabled.into())
        .with("records", records.into())
        .into()
}
pub fn status_out(s: &RecoveryStatus) -> Json {
    let choices = s
        .choices
        .iter()
        .map(|c| {
            Json::Array(vec![
                c.key.as_str().into(),
                c.name.as_str().into(),
                c.bom.into(),
            ])
        })
        .collect::<Vec<Json>>();
    let mut object = JsonObject::new()
        .with("epoch", s.epoch.as_str().into())
        .with("enabled", s.enabled.into())
        .with("choices", choices.into())
        .with(
            "error",
            s.error
                .map_or(Json::Null, |m| Json::from(text_of(m).as_str())),
        );
    if let Some(ids) = &s.stale_ids {
        object.insert(
            "staleIds".to_owned(),
            ids.iter()
                .map(|id| (id.0 as f64).into())
                .collect::<Vec<Json>>()
                .into(),
        );
    }
    object.into()
}
pub fn parse_status(v: &Json) -> RecoveryStatus {
    RecoveryStatus {
        epoch: text(v, "epoch").to_owned(),
        enabled: flag(v, "enabled"),
        choices: array(v, "choices")
            .iter()
            .map(|c| {
                let c = c.as_array().expect("choice");
                RecoveryChoice {
                    key: c[0].as_str().unwrap().to_owned(),
                    name: c[1].as_str().unwrap().to_owned(),
                    bom: c[2].as_bool().unwrap(),
                }
            })
            .collect(),
        error: v.get("error").and_then(Json::as_str).map(msg_of),
        stale_ids: v.get("staleIds").and_then(Json::as_array).map(|ids| {
            ids.iter()
                .map(|id| DocumentId(id.as_f64().unwrap() as u64))
                .collect()
        }),
    }
}
pub fn reply_of(v: &Json) -> Result<RecoveryStatus, ()> {
    match v {
        Json::String(s) if s == "reject" => Err(()),
        other => Ok(parse_status(other)),
    }
}
fn bytes_out(bytes: &[u8]) -> Json {
    if bytes.len() <= 4096 {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        JsonObject::new().with("hex", hex.into()).into()
    } else {
        JsonObject::new()
            .with("size", (bytes.len() as f64).into())
            .with("sha256", sha256_hex(bytes).into())
            .into()
    }
}
fn parts(v: &Json) -> Vec<u8> {
    let mut out = Vec::new();
    for part in v.as_array().expect("parts") {
        if let Some(h) = part.get("hex") {
            out.extend(hex(h.as_str().unwrap()));
        } else if let Some(t) = part.get("text") {
            out.extend(t.as_str().unwrap().as_bytes());
        } else if part.get("fill").is_some() {
            out.extend(std::iter::repeat_n(
                num(part, "fill") as u8,
                num(part, "count") as usize,
            ));
        } else {
            out.extend((num(part, "u32") as u32).to_be_bytes());
        }
    }
    out
}

fn phase(key: &str) -> Phase {
    [
        Phase::Loading,
        Phase::Ready,
        Phase::Pending,
        Phase::Confirmed,
        Phase::Failed,
    ]
    .into_iter()
    .find(|p| p.key() == key)
    .expect("a phase")
}
fn button(label: &Text, disabled: bool, title: Option<&TextArg>) -> Json {
    Json::Array(vec![
        pt_text(label).as_str().into(),
        disabled.into(),
        title.map_or(Json::Null, |t| Json::from(pt_arg(t).as_str())),
    ])
}

#[test]
fn tokens_digests_and_the_file_codec_match() {
    let cases = Cases::load("recovery");
    let mut golden = cases.golden("limits", EXACT);
    for case in cases.section("limits") {
        let limits = object([
            ("header", count(codec::HEADER_LIMIT)),
            ("file", count(codec::FILE_LIMIT)),
            ("name", codec::RECOVERY_FILE.into()),
        ]);
        golden.record(&case, limits);
    }
    golden.finish();
    let mut golden = cases.golden("tokens", EXACT);
    for case in cases.section("tokens") {
        golden.record(
            &case,
            codec::document_token(text(&case, "candidate")).into(),
        );
    }
    golden.finish();
    let mut golden = cases.golden("digests", EXACT);
    for case in cases.section("digests") {
        golden.record(&case, sha256_hex(&hex(text(&case, "hex"))).into());
    }
    golden.finish();
    let encode = cases.section("encode");
    let mut golden = cases.golden("encode", EXACT);
    for case in &encode {
        let result = match codec::encode_generation(&generation(get(case, "spec"))) {
            Ok(bytes) => bytes_out(&bytes),
            Err(error) => object([(
                "error",
                match error {
                    GenerationError::Quota => "quota",
                    GenerationError::Invalid => "invalid",
                }
                .into(),
            )]),
        };
        golden.record(case, result);
    }
    golden.finish();
    let mut golden = cases.golden("decode", EXACT);
    let mut rejected = 0;
    for case in cases.section("decode") {
        let input = get(&case, "input");
        let bytes = match input.get("encoded") {
            Some(i) => {
                let spec = get(&encode[i.as_f64().expect("index") as usize], "spec");
                codec::encode_generation(&generation(spec)).expect("a valid generation")
            }
            None => parts(get(input, "parts")),
        };
        let result = match codec::decode_generation(&bytes) {
            Ok(g) => {
                let out = generation_out(&g);
                object([
                    ("ok", true.into()),
                    ("enabled", get(&out, "enabled").clone()),
                    ("records", get(&out, "records").clone()),
                ])
            }
            Err(_) => {
                rejected += 1;
                object([("ok", false.into())])
            }
        };
        golden.record(&case, result);
    }
    golden.finish();
    assert!(rejected >= 40, "{rejected}");
}

#[test]
fn control_labels_and_popovers_match() {
    let cases = Cases::load("recovery");
    let mut golden = cases.golden("controls", EXACT);
    for case in cases.section("controls") {
        let status = match get(&case, "status") {
            Json::Null => None,
            s => Some(parse_status(s)),
        };
        let phase = phase(text(&case, "phase"));
        let mut observed = Vec::new();
        for p in array(&case, "popovers") {
            let view = RecoveryView {
                status: status.clone(),
                phase,
                message: p.get("message").and_then(Json::as_str).map(msg_of),
                busy: flag(p, "busy"),
            };
            let (blocked, full) = (flag(p, "blocked"), flag(p, "full"));
            let ours = popover(&view, blocked, full);
            let choices = ours
                .choices
                .iter()
                .map(|c| button(&c.button.label, !c.button.enabled, c.button.title.as_ref()))
                .collect();
            let retry = ours.retry.map_or(Json::Null, |r| {
                Json::Array(vec![pt_text(&r.label).into(), (!r.enabled).into()])
            });
            let note = notice(&view, blocked).map_or(Json::Null, |n| {
                button(&n.label, !n.enabled, n.title.as_ref())
            });
            observed.push(object([
                ("label", pt_text(&control_label(&view)).into()),
                (
                    "message",
                    ours.message.map_or(Json::Null, |m| text_of(m).into()),
                ),
                ("hint", ours.hint.map_or(Json::Null, |m| text_of(m).into())),
                ("choices", Json::Array(choices)),
                ("later", ours.later.is_some().into()),
                (
                    "toggle",
                    button(
                        &ours.toggle.label,
                        !ours.toggle.enabled,
                        ours.toggle.title.as_ref(),
                    ),
                ),
                (
                    "clear",
                    button(
                        &ours.clear.label,
                        !ours.clear.enabled,
                        ours.clear.title.as_ref(),
                    ),
                ),
                ("retry", retry),
                ("notice", note),
            ]));
        }
        golden.record(&case, Json::Array(observed));
    }
    golden.finish();
}
