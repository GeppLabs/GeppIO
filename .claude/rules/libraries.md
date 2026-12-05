---
paths:
  - "src/geppui/**"
  - "src/geppui-*/**"
  - "examples/geppui-consumer/**"
---

# Library code (`geppui-*`)

- Knows nothing about GeppIO: no product names, regions, bars or product colours.
- No fixed user-facing text. Labels come from the caller through `geppui::Labels` (installed once by the host; English defaults; it holds `EditorLabels`) or an argument. `xtask check policy` refuses the product's names in the libraries and `check i18n` refuses catalog text there.
- Colours and fonts come from the appearance (`Appearance`, `Theme`, `Fonts`): the built-in light and dark themes plus any custom theme the host registers; never a fixed font name or a colour chosen outside the theme. A component renders with defaults when the host installed nothing; it never panics.
- Element ids derive from the id the caller passes, so two instances in one window never collide. Focus handles come from the window's registry (`focus::Registry`), which forgets what is no longer drawn.
- Test hooks (the frozen clock, probes) compile only with the `test-support` or `automation` feature.
- No `unsafe`, no FFI.
- Public items are documented. Ids and themes are supplied by the consumer.
- A change to the public API must still build `examples/geppui-consumer`.
- See the `structuring-crates` and `building-ui` skills and `docs/architecture/crates.md`.
