//! Values waiting in queues and outboxes are held encoded, as the host writes them (compact,
//! object members in key order). One is read back only when its frame is made, by the strict
//! reader (`geppio_format::parse_with`), never by the JSON library's own value deserializer,
//! within the limits of a plugin value.

use geppio_format::{ShapeLimits, parse_with};
use geppio_plugin_api::{Json, limits};

/// The value `text` holds; `None` if it is not a plugin value (it always is: the host wrote
/// it).
pub(crate) fn json(text: &str) -> Option<Json> {
    let shape = ShapeLimits {
        bytes: limits::VALUE_BYTES,
        depth: limits::FRAME_DEPTH,
        values: limits::FRAME_VALUES,
    };
    let document = parse_with(text, shape).ok()?;
    Json::from_host_value(document.value().clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_reads_back_as_it_was_written() {
        let value = serde_json::json!({"b": [1, 2.5, "x"], "a": null, "$serde_json::private::RawValue": "[]"});
        let held = Json::from_host_value(value).unwrap();
        let back = json(&held.encode()).unwrap();
        assert_eq!(back, held, "the marker key is an ordinary key here too");
        assert!(json("{\"a\":1,\"a\":2}").is_none(), "the strict reader");
    }
}
