//! Trees, tables and values for tests, written as a plugin would write them.

use std::collections::BTreeMap;
use std::sync::Arc;

use geppio_plugin_api::bind::{Binding, FieldName};
use geppio_plugin_api::id::Name;
use geppio_plugin_api::protocol::{SourceValue, UiValues};
use geppio_plugin_api::text::Locale;
use geppio_plugin_api::view::kind::Kind;
use geppio_plugin_api::view::{NodeKey, Target};
use geppio_plugin_api::{ApiLevel, Texts, Tree};
use gpui::{App, Global, SharedString};

use crate::prepared::{Piece, Prepared, Run};
use crate::surface::Application;
use crate::values::Values;
use crate::written::Readers;

/// The area of the tests, and the plugin it is of.
pub(crate) const AREA: &str = "area";
pub(crate) const PLUGIN: &str = "Notes";

/// The run that gives the trees of the tests; it hears of everything.
pub(crate) const RUN: Run = Run {
    number: 1,
    hears_from: 0,
};

/// How long the text `long` is: as much as a table may give.
pub(crate) const LONG: usize = geppio_plugin_api::limits::TEXT_VALUE_UNITS;

/// The plugin's texts: `long` is the longest one, `longer` as long with an argument, and `pt`
/// differs in pt-BR.
pub(crate) fn texts() -> Texts {
    let long = "l".repeat(LONG);
    let rest = &long[3..];
    // Both tables have the same keys, as the contract asks.
    let table = |pt: &str| {
        format!(
            r#"{{"kind":"geppio-plugin-texts","version":1,"texts":{{"count":"{{0}} of {{1}}","go":"Go","lines":"One\nTwo","long":"{long}","longer":"{{0}}{rest}","name":"Name","pt":"{pt}","title":"Title"}}}}"#
        )
    };
    let (en, pt_br) = (table("English"), table("Brasil"));
    Texts::parse(en.as_bytes(), Some(pt_br.as_bytes())).expect("the tables of the tests read")
}

/// The tree of a view file that holds `view`.
pub(crate) fn tree(view: &str) -> Tree {
    let file = format!(r#"{{"kind":"geppio-plugin-view","version":1,"view":{view}}}"#);
    Tree::parse_file(file.as_bytes(), ApiLevel::CURRENT)
        .unwrap_or_else(|error| panic!("{error}: {view}"))
}

/// `view` ready to be drawn, in English.
pub(crate) fn prepared(view: &str) -> Arc<Prepared> {
    prepared_by(view, RUN)
}

/// The same, given by another run of the plugin.
pub(crate) fn prepared_by(view: &str, run: Run) -> Arc<Prepared> {
    let prepared = Prepared::new(&tree(view), &texts(), Locale::En, AREA, run);
    Arc::new(prepared)
}

/// A column of these nodes, with the fields `more`.
pub(crate) fn column(more: &str, children: &[&str]) -> String {
    stack("column", more, children)
}

/// A row of these nodes, with the fields `more`.
pub(crate) fn row(more: &str, children: &[&str]) -> String {
    stack("row", more, children)
}

fn stack(kind: &str, more: &str, children: &[&str]) -> String {
    let comma = if more.is_empty() { "" } else { "," };
    let children = children.join(",");
    format!(r#"{{"kind":"{kind}"{comma}{more},"children":[{children}]}}"#)
}

/// The text `data` under the key `key`, with the fields `more`.
pub(crate) fn text(key: &str, data: &str, more: &str) -> String {
    let comma = if more.is_empty() { "" } else { "," };
    format!(r#"{{"kind":"text","key":"{key}","text":{{"data":"{data}"}}{comma}{more}}}"#)
}

/// A `richText` under the key `key` that shows `text`, with the fields `more`.
pub(crate) fn rich(key: &str, text: &str, more: &str) -> String {
    let text = format!(r#"{{"data":{}}}"#, quoted(text));
    written("richText", key, &text, more)
}

/// A `codeBlock` of this code.
pub(crate) fn code(key: &str, text: &str, more: &str) -> String {
    let text = format!(r#"{{"data":{}}}"#, quoted(text));
    written("codeBlock", key, &text, more)
}

/// A `richText` or a `codeBlock` that shows what the plugin sets for `field` of `status`.
pub(crate) fn of_field(kind: &str, key: &str, field: &str, more: &str) -> String {
    let text = format!(r#"{{"bind":"status.{field}"}}"#);
    written(kind, key, &text, more)
}

/// The `copyButton` of the text `of`.
pub(crate) fn copy_button(key: &str, of: &str) -> String {
    format!(r#"{{"kind":"copyButton","key":"{key}","of":"{of}"}}"#)
}

fn written(kind: &str, key: &str, text: &str, more: &str) -> String {
    let comma = if more.is_empty() { "" } else { "," };
    format!(r#"{{"kind":"{kind}","key":"{key}","text":{text}{comma}{more}}}"#)
}

/// `text` as a tree writes one.
fn quoted(text: &str) -> String {
    let mut own = String::from('"');
    for sign in text.chars() {
        match sign {
            '"' | '\\' => own.extend(['\\', sign]),
            '\n' => own.push_str("\\n"),
            _ if sign < ' ' => own.push_str(&format!("\\u{:04x}", u32::from(sign))),
            _ => own.push(sign),
        }
    }
    own.push('"');
    own
}

/// The values of a plugin whose texts are read as the application reads them, turn by turn.
#[derive(Default)]
pub(crate) struct Sets {
    values: Values,
    readers: Readers,
}

impl Sets {
    /// Sets these fields of `status`, for an area that shows `tree`, and reads all of them.
    pub(crate) fn set(
        &mut self,
        tree: &Prepared,
        fields: &[(&str, Option<SourceValue>)],
    ) -> Values {
        self.values = set(&self.values, fields);
        loop {
            let shown = std::slice::from_ref(tree.written());
            if let Some(read) = self.readers.read(&self.values, shown) {
                self.values = read;
            }
            if !self.readers.is_behind() {
                return self.values.clone();
            }
        }
    }
}

/// A button under the key `key`, with the fields `more`.
pub(crate) fn button(key: &str, more: &str) -> String {
    control("button", key, more)
}

/// A text field, named "Name".
pub(crate) fn field(key: &str, more: &str) -> String {
    let comma = if more.is_empty() { "" } else { "," };
    format!(r#"{{"kind":"textField","key":"{key}","label":{{"text":"name"}}{comma}{more}}}"#)
}

/// A `toggle` or a `checkbox`, off unless `more` says another `value`.
pub(crate) fn switch(kind: &str, key: &str, more: &str) -> String {
    if more.contains(r#""value""#) {
        return control(kind, key, more);
    }
    let comma = if more.is_empty() { "" } else { "," };
    control(kind, key, &format!(r#""value":false{comma}{more}"#))
}

/// A `segmented` of options that say their key.
pub(crate) fn segmented(key: &str, options: &[&str], more: &str) -> String {
    choice("segmented", key, options, more)
}

/// A `select` of options that say their key.
pub(crate) fn select(key: &str, options: &[&str], more: &str) -> String {
    choice("select", key, options, more)
}

/// A node of `kind` whose options say their key.
pub(crate) fn choice(kind: &str, key: &str, options: &[&str], more: &str) -> String {
    let options: Vec<String> = options
        .iter()
        .map(|own| format!(r#"{{"key":"{own}","label":{{"data":"{own}"}}}}"#))
        .collect();
    let comma = if more.is_empty() { "" } else { "," };
    let options = options.join(",");
    control(kind, key, &format!(r#""options":[{options}]{comma}{more}"#))
}

/// A list of rows, each its key, its fields besides its name, which is its key, and what is in it.
pub(crate) fn list(key: &str, rows: &[(&str, &str, &[&str])], more: &str) -> String {
    let rows: Vec<String> = rows
        .iter()
        .map(|(key, more, children)| {
            let comma = if more.is_empty() { "" } else { "," };
            let children = children.join(",");
            format!(
                r#"{{"kind":"listItem","key":"{key}","name":{{"data":"{key}"}}{comma}{more},"children":[{children}]}}"#
            )
        })
        .collect();
    let comma = if more.is_empty() { "" } else { "," };
    let rows = rows.join(",");
    control("list", key, &format!(r#""children":[{rows}]{comma}{more}"#))
}

/// `tabs` of which `open` is open, each its key, which it says, and what is in it.
pub(crate) fn tabs(key: &str, open: &str, tabs: &[(&str, &[&str])], more: &str) -> String {
    let tabs: Vec<String> = tabs
        .iter()
        .map(|(key, children)| {
            let children = children.join(",");
            format!(
                r#"{{"kind":"tab","key":"{key}","label":{{"data":"{key}"}},"children":[{children}]}}"#
            )
        })
        .collect();
    let comma = if more.is_empty() { "" } else { "," };
    let tabs = tabs.join(",");
    control(
        "tabs",
        key,
        &format!(r#""value":"{open}","children":[{tabs}]{comma}{more}"#),
    )
}

/// A node of `kind` that says "Go", or is named so.
fn control(kind: &str, key: &str, more: &str) -> String {
    let comma = if more.is_empty() { "" } else { "," };
    format!(r#"{{"kind":"{kind}","key":"{key}","label":{{"text":"go"}}{comma}{more}}}"#)
}

/// A `scroll` under the key `key` of these nodes.
pub(crate) fn scroll(key: &str, children: &[&str]) -> String {
    stack("scroll", &format!(r#""key":"{key}""#), children)
}

/// The node of `id` in `prepared`.
pub(crate) fn piece<'a>(prepared: &'a Prepared, id: &str) -> &'a Arc<Piece> {
    let mut pieces = prepared.pieces();
    pieces
        .find(|piece| &**piece.id() == id)
        .unwrap_or_else(|| panic!("no node has the id {id}"))
}

pub(crate) fn bind(text: &str) -> Binding {
    Binding::parse(text).expect("a binding of the tests reads")
}

pub(crate) fn key(text: &str) -> NodeKey {
    NodeKey::parse(text).expect("a key of the tests reads")
}

pub(crate) fn node(text: &str) -> Target {
    Target::node(key(text))
}

/// A text or a flag that a plugin sets.
pub(crate) fn a_text(text: &str) -> Option<SourceValue> {
    Some(SourceValue::text(text).expect("it is not too long"))
}

pub(crate) fn a_flag(on: bool) -> Option<SourceValue> {
    Some(SourceValue::Flag(on))
}

/// `values` after the plugin sets fields of the source `status`; `None` removes one.
pub(crate) fn set(values: &Values, fields: &[(&str, Option<SourceValue>)]) -> Values {
    let source = Name::parse_endpoint("status").expect("the source's name reads");
    let changes: UiValues = fields
        .iter()
        .map(|(field, value)| {
            let field = FieldName::parse(field).expect("the field's name reads");
            (field, value.clone())
        })
        .collect();
    values.with(&BTreeMap::from([(source, changes)]))
}

/// The number of the last act of the person, in the tests.
#[derive(Default)]
struct Acts(u64);

impl Global for Acts {}

/// The application of the tests: it calls an area by the plugin's name, a kind its word after "a",
/// and counts from 1.
pub(crate) fn application() -> Application {
    Application {
        area: |plugin: &SharedString, _: &App| SharedString::from(format!("area of {plugin}")),
        loading: |_: &App| SharedString::from("nothing yet"),
        kind: |kind: Kind, _: &App| SharedString::from(format!("a {}", kind.word())),
        act: |cx: &mut App| {
            let acts = cx.default_global::<Acts>();
            acts.0 += 1;
            acts.0
        },
        last: |cx: &App| cx.try_global::<Acts>().map_or(0, |acts| acts.0),
    }
}
