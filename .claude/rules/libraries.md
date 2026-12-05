---
paths:
  - "src/geppui/**"
  - "src/geppui-*/**"
  - "examples/geppui-consumer/**"
---

# Library code (`geppui-*`)

- Knows nothing about GeppIO: no product names, regions, bars or product colours.
- No fixed user-facing text. Labels come from the caller through a labels struct or argument with English defaults (`EditorLabels`, `Dialog::close_label`, the validation message).
- No `unsafe`, no FFI.
- Public items are documented. Ids and themes are supplied by the consumer.
- A change to the public API must still build `examples/geppui-consumer`.
- See the `structuring-crates` and `building-ui` skills and `docs/architecture/crates.md`.
