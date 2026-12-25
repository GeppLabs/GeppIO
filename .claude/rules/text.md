---
paths:
  - "src/geppio-i18n/**"
  - "src/geppio-app-core/src/text.rs"
---

# Text catalogs

- Both catalogs change together: the same ids, the same placeholders.
- An id names what the text is for (`area.words_in_snake_case`) and is never renamed lightly.
- Keep the catalogs canonical and free of unused ids: `cargo run --locked -p xtask -- check i18n`. Every id is named as `Msg::…` in non-test source.
- The model returns `Msg` or `Text`; views render with `tr`; libraries take labels from the caller; dates go through `date_time`.
- No sentence literal in non-test Rust source: a literal with a non-ASCII letter needs an entry with its reason in `xtask/i18n-allowlist.txt`.
- Use the terms of `docs/product/glossary.md`.
- Changing a sentence users already read needs the owner's decision in the Issue.
- See the `writing-text` skill and `docs/development/text.md`.
