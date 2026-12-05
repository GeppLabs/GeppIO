---
paths:
  - "src/geppio-i18n/**"
  - "src/geppio/src/i18n.rs"
---

# Text catalogs

- Both catalogs change together: the same ids, the same placeholders.
- An id names what the text is for (`area.words_in_snake_case`) and is never renamed lightly.
- Keep the catalogs canonical and free of unused ids: `cargo run --locked -p xtask -- check i18n`.
- Use the terms of `docs/product/glossary.md`.
- Changing a sentence users already read needs the owner's decision in the Issue.
- See the `writing-text` skill and `docs/development/text.md`.
