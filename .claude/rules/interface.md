---
paths:
  - "src/geppio/src/**"
  - "src/geppio-app-core/src/**"
  - "src/geppio-plugin-ui/src/**"
---

# Application and interface code

- Compose from GeppUI components and theme tokens; do not hand-roll controls, focus rings, scrollbars or splitters.
- What is drawn above the window's content goes in `geppui::layers::layer`, never at a paint priority of its own.
- Every interactive element has a stable id, a keyboard path, a focus ring and an accessibility name.
- No file, process or waiting work in `render`, event handlers or entity updates.
- Text the user reads exists in English and pt-BR and uses the glossary. Changing existing text or behaviour needs the owner's decision.
- New code for a feature goes in that feature's own module, not into a shared god object.
- See the `building-ui`, `writing-text`, `testing-ui` and `guarding-performance` skills.
