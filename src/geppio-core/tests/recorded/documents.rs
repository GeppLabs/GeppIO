//! Documents (`cases/documents.json`): limits, messages, names and languages; the codec,
//! line endings and cursors; editor text and simultaneous changes; the history budget; and
//! draft acceptance, alone and over edit sequences. Case offsets are UTF-16 units of the LF
//! model and convert to UTF-8 offsets here. A text of more than 160 UTF-16 units is recorded
//! by its length, UTF-8 size and digest.

use crate::common::json::{Json, JsonObject};
use geppio_core::document::{
    self, DOCUMENT_LANGUAGES, DocumentError, EndingsLedger, TextChange, codec,
    draft::ModelStep,
    edits::{apply_document_changes, apply_editor_text},
    eol, history, session, status,
};

use crate::common::{Cases, EXACT, array, count, flag, fnv1a, get, num, object, pt, pt_text, text};

/// Texts up to this many UTF-16 units are recorded as themselves.
const SHORT_TEXT: usize = 160;

fn spec_text(v: &Json) -> String {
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
fn byte_list(v: Option<&Json>) -> Vec<u8> {
    v.and_then(Json::as_array)
        .map(|items| {
            items
                .iter()
                .map(|b| b.as_f64().expect("byte") as u8)
                .collect()
        })
        .unwrap_or_default()
}
fn spec_bytes(v: &Json) -> Vec<u8> {
    if let Some(t) = v.get("text") {
        return t.as_str().expect("text").as_bytes().to_vec();
    }
    if v.get("bytes").is_some() {
        return byte_list(v.get("bytes"));
    }
    let mut out = byte_list(v.get("prefix"));
    if v.get("fill").is_some() {
        out.extend(std::iter::repeat_n(
            num(v, "fill") as u8,
            num(v, "count") as usize,
        ));
        out.extend(byte_list(v.get("suffix")));
    } else {
        out.extend(
            text(v, "repeat")
                .repeat(num(v, "count") as usize)
                .into_bytes(),
        );
    }
    out
}
/// `value` plus the text: inline, or by UTF-16 length, UTF-8 size and digest.
fn with_text(value: Json, t: &str) -> Json {
    let Json::Object(mut object) = value else {
        panic!("an object")
    };
    let units = t.encode_utf16().count();
    if units <= SHORT_TEXT {
        object.insert("text".to_owned(), t.into());
    } else {
        object.insert("length".to_owned(), count(units));
        object.insert("size".to_owned(), count(t.len()));
        object.insert("digest".to_owned(), fnv1a(t).into());
    }
    Json::Object(object)
}
fn refusal(error: DocumentError) -> Json {
    object([("ok", false.into()), ("code", error.code().into())])
}
/// The UTF-8 offset of UTF-16 offset `units` in `model`; past the end by the excess.
fn utf8_offset(model: &str, units: usize) -> usize {
    let mut count = 0;
    for (at, c) in model.char_indices() {
        if count >= units {
            assert_eq!(count, units, "case offset inside a surrogate pair");
            return at;
        }
        count += c.len_utf16();
    }
    assert!(units >= count, "case offset inside a surrogate pair");
    model.len() + (units - count)
}
/// A case change `[offset, length, text]` in UTF-16 units of `model`.
fn change(model: &str, v: &Json) -> TextChange {
    let items = v.as_array().expect("change");
    let offset = items[0].as_f64().expect("offset") as usize;
    let length = items[1].as_f64().expect("length") as usize;
    let start = utf8_offset(model, offset);
    let end = utf8_offset(model, offset + length);
    TextChange::new(start, end - start, items[2].as_str().expect("text"))
}

#[test]
fn limits_messages_names_and_languages_match() {
    let cases = Cases::load("documents");
    let mut golden = cases.golden("limits", EXACT);
    for case in cases.section("limits") {
        let limits = object([
            ("document", count(document::DOCUMENT_LIMIT)),
            ("count", count(document::SESSION_COUNT)),
            ("bytes", count(document::SESSION_BYTES)),
            ("historyBytes", count(history::HISTORY_BYTES)),
            ("historyVersions", count(history::HISTORY_VERSIONS)),
        ]);
        golden.record(&case, limits);
    }
    golden.finish();
    let mut golden = cases.golden("languages", EXACT);
    for case in cases.section("languages") {
        let labels = DOCUMENT_LANGUAGES
            .iter()
            .map(|l| pt(l.label()).into())
            .collect();
        golden.record(&case, Json::Array(labels));
    }
    golden.finish();
    let mut golden = cases.golden("messages", EXACT);
    for case in cases.section("messages") {
        let code = DocumentError::parse(text(&case, "code")).expect("known code");
        golden.record(&case, pt(code.message()).into());
    }
    golden.finish();
    let mut golden = cases.golden("untitled", EXACT);
    for case in cases.section("untitled") {
        let names = (0..num(&case, "count") as usize)
            .map(|index| match session::admits_untitled(index) {
                Ok(()) => pt_text(&session::untitled_name(index + 1)).into(),
                Err(error) => object([("code", error.code().into())]),
            })
            .collect();
        golden.record(&case, Json::Array(names));
    }
    golden.finish();
    let mut golden = cases.golden("language", EXACT);
    for case in cases.section("language") {
        let label = pt(document::document_language(text(&case, "file")).label());
        golden.record(&case, label.into());
    }
    golden.finish();
}

#[test]
fn decoding_and_saving_match() {
    let cases = Cases::load("documents");
    let decode = cases.section("decode");
    let mut golden = cases.golden("decode", EXACT);
    for case in &decode {
        let result = match codec::decode(&spec_bytes(get(case, "input"))) {
            Ok(decoded) => with_text(
                object([("ok", true.into()), ("bom", decoded.bom.into())]),
                &decoded.text,
            ),
            Err(error) => refusal(error),
        };
        golden.record(case, result);
    }
    golden.finish();
    let save = cases.section("save");
    let mut golden = cases.golden("save", EXACT);
    for case in &save {
        let draft = spec_text(get(case, "text"));
        let result = match codec::encode(&draft, flag(case, "bom")) {
            Ok(bytes) => {
                let written = codec::decode(&bytes).expect("written bytes decode");
                with_text(
                    object([
                        ("ok", true.into()),
                        ("written", count(bytes.len())),
                        ("bom", bytes.starts_with(&codec::BOM).into()),
                    ]),
                    &written.text,
                )
            }
            Err(error) => refusal(error),
        };
        golden.record(case, result);
    }
    golden.finish();
    assert!(decode.len() >= 80 && save.len() >= 30);
}

#[test]
fn endings_patterns_and_cursors_match() {
    let cases = Cases::load("documents");
    let mut golden = cases.golden("eol", EXACT);
    for case in cases.section("eol") {
        let exact = text(&case, "text");
        let result = object([
            ("eol", pt(eol::document_eol(exact).label()).into()),
            ("model", Json::String(eol::editor_text(exact).into())),
            ("endings", eol::model_endings(exact).into()),
        ]);
        golden.record(&case, result);
    }
    golden.finish();
    let mut golden = cases.golden("patterns", EXACT);
    for case in cases.section("patterns") {
        let applied = eol::apply_model_endings(text(&case, "model"), text(&case, "pattern"));
        golden.record(&case, Json::String(applied));
    }
    golden.finish();
    let mut golden = cases.golden("cursor", EXACT);
    let mut positions = 0;
    for case in cases.section("cursor") {
        let exact = text(&case, "text");
        let model = eol::editor_text(exact);
        let boundaries: Vec<usize> = std::iter::once(0)
            .chain(model.chars().scan(0, |units, c| {
                *units += c.len_utf16();
                Some(*units)
            }))
            .collect();
        let mut at_offsets = Vec::new();
        for offset in array(&case, "offsets") {
            let offset = offset.as_f64().expect("offset") as usize;
            let at = status::document_cursor(exact, offset);
            if boundaries.contains(&offset) {
                let native = status::cursor_at(&model, utf8_offset(&model, offset));
                assert_eq!(
                    (native.line, native.column),
                    (at.line, at.column),
                    "{exact:?} at {offset}"
                );
            }
            at_offsets.push(Json::Array(vec![count(at.line), count(at.column)]));
            positions += 1;
        }
        golden.record(&case, Json::Array(at_offsets));
    }
    golden.finish();
    assert!(positions >= 150, "{positions} positions");
}

#[test]
fn editor_text_and_simultaneous_changes_match() {
    let cases = Cases::load("documents");
    let editor = cases.section("editorText");
    let mut golden = cases.golden("editorText", EXACT);
    for case in &editor {
        let next = apply_editor_text(text(case, "previous"), text(case, "next"));
        golden.record(case, next.as_str().into());
    }
    golden.finish();
    let changes = cases.section("changes");
    let mut golden = cases.golden("changes", EXACT);
    let mut refused = 0;
    for case in &changes {
        let previous = text(case, "previous");
        let model = eol::editor_text(previous);
        let list: Vec<TextChange> = array(case, "changes")
            .iter()
            .map(|c| change(&model, c))
            .collect();
        let result = apply_document_changes(previous, &list, text(case, "fallback"));
        refused += usize::from(result.is_err());
        golden.record(case, result.map_or(Json::Null, |t| t.as_str().into()));
    }
    golden.finish();
    assert!(editor.len() >= 150 && changes.len() >= 200 && refused >= 4);
}

#[test]
fn history_budgets_match() {
    let cases = Cases::load("documents");
    let mut golden = cases.golden("budgets", EXACT);
    let mut ops = 0;
    for case in cases.section("budgets") {
        let (bytes, versions) = (num(&case, "bytes") as i64, num(&case, "versions") as i64);
        let mut result = JsonObject::new();
        match history::DocumentHistoryBudget::new(bytes, versions) {
            Err(_) => {
                result.insert("valid".to_owned(), false.into());
            }
            Ok(mut budget) => {
                result.insert("valid".to_owned(), true.into());
                if let Some(script) = case.get("script").and_then(Json::as_array) {
                    let mut results = Vec::new();
                    for op in script {
                        let items = op.as_array().expect("op");
                        let (name, id) = (
                            items[0].as_str().expect("op"),
                            items[1].as_str().expect("id"),
                        );
                        results.push(match name {
                            "release" => {
                                budget.release(id);
                                Json::Null
                            }
                            "retain" => budget
                                .retain(id, items[2].as_f64().expect("value") as i64)
                                .into(),
                            _ => budget
                                .fits(id, items[2].as_f64().expect("value") as i64)
                                .into(),
                        });
                        ops += 1;
                    }
                    result.insert("results".to_owned(), Json::Array(results));
                }
            }
        }
        golden.record(&case, Json::Object(result));
    }
    golden.finish();
    assert!(ops >= 150, "{ops} operations");
}

#[test]
fn draft_acceptance_matches() {
    let cases = Cases::load("documents");
    let mut golden = cases.golden("accept", EXACT);
    for case in cases.section("accept") {
        let disk = spec_text(get(&case, "disk"));
        let value = spec_text(get(&case, "value"));
        let proposed = session::restore_disk_text(&value, &disk);
        let accepted = session::accepts_draft(proposed, flag(&case, "bom"), 0);
        let draft = if accepted { proposed } else { disk.as_str() };
        let result = object([
            ("accepted", accepted.into()),
            ("dirty", (draft != disk).into()),
            (
                "error",
                if accepted {
                    Json::Null
                } else {
                    pt(session::DRAFT_REFUSED).into()
                },
            ),
        ]);
        golden.record(&case, with_text(result, draft));
    }
    golden.finish();
}

/// One state of the replayed model: its LF text, alternative version id and the change
/// (UTF-8, in the previous state's coordinates) that produced it.
struct State {
    model: String,
    id: u64,
    change: Option<TextChange>,
}

/// Replays one draft script; each step is skipped (an undo at the start, a redo at the end)
/// or gives its version, verdict and the draft.
fn draft_script(case: &Json, counts: &mut (usize, usize, usize)) -> Json {
    let disk = spec_text(get(case, "disk"));
    let bom = flag(case, "bom");
    let mut states = vec![State {
        model: eol::editor_text(&disk).into_owned(),
        id: 1,
        change: None,
    }];
    let (mut at, mut issued) = (0, 1);
    let mut exact = disk.clone();
    let mut ledger = EndingsLedger::new(1, &disk);
    let mut observed = Vec::new();
    for step in array(case, "steps") {
        let kind = text(step, "kind");
        if (kind == "undo" && at == 0) || (kind == "redo" && at + 1 == states.len()) {
            observed.push(object([("skipped", true.into())]));
            continue;
        }
        let (change, model_step) = match kind {
            "edit" => {
                let model = &states[at].model;
                let change = change(model, get(step, "change"));
                let next = format!(
                    "{}{}{}",
                    &model[..change.offset],
                    eol::editor_text(&change.text),
                    &model[change.offset + change.length..]
                );
                states.truncate(at + 1);
                issued += 1;
                states.push(State {
                    model: next,
                    id: issued,
                    change: Some(change.clone()),
                });
                at += 1;
                (change, ModelStep::Edit)
            }
            "undo" => {
                let forward = states[at].change.clone().expect("forward change");
                let before = &states[at - 1].model;
                at -= 1;
                let inverse = TextChange::new(
                    forward.offset,
                    eol::editor_text(&forward.text).len(),
                    &before[forward.offset..forward.offset + forward.length],
                );
                (inverse, ModelStep::Undo)
            }
            _ => {
                at += 1;
                let forward = states[at].change.clone().expect("forward change");
                (forward, ModelStep::Redo)
            }
        };
        let version = states[at].id;
        let candidate = ledger
            .candidate(
                &exact,
                &disk,
                &[change],
                model_step,
                version,
                &states[at].model,
            )
            .expect("a valid change");
        counts.1 += usize::from(candidate.known);
        let proposed = session::restore_disk_text(&candidate.text, &disk);
        let accepted = session::accepts_draft(proposed, bom, 0);
        if accepted {
            exact = proposed.to_owned();
            ledger.record(version, &exact);
        } else {
            // The presentation undoes the refused change; it stays redoable.
            at -= 1;
            counts.2 += 1;
        }
        let result = object([
            ("version", count(version)),
            ("accepted", accepted.into()),
            ("dirty", (exact != disk).into()),
        ]);
        observed.push(with_text(result, &exact));
        counts.0 += 1;
    }
    Json::Array(observed)
}

#[test]
fn draft_sequences_match() {
    let cases = Cases::load("documents");
    let mut golden = cases.golden("drafts", EXACT);
    let mut counts = (0, 0, 0);
    for case in cases.section("drafts") {
        golden.record(&case, draft_script(&case, &mut counts));
    }
    golden.finish();
    let (steps, known, refused) = counts;
    assert!(
        steps >= 200 && known >= 30 && refused >= 5,
        "{steps} {known} {refused}"
    );
}
