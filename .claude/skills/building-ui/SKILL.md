---
name: building-ui
description: Guides building or changing GeppIO screens with GeppUI components, theme tokens, focus and accessibility. Use when creating or editing a view, a control, a dialog, a list, a popover, keyboard handling or motion, or when about to hand-roll a button, focus ring, scrollbar, splitter or list.
---

# Building interface

Read first: `docs/architecture/crates.md` (library rules) and the public API of `geppui`, in `../GeppUI/src/geppui` (GeppUI's repository: a new or changed component is delivered there first, then recorded here).

## Use the library

- Compose from GeppUI components. Anything a person presses is a `Pressable` (hover, pressed, disabled, focus ring, keyboard activation, automation id, role, name and states in one place); a scrolling surface uses the shared `scrollbar`; a text input with a border is an `input_frame`; an empty surface is an `empty_state`; rows of data are a `list` (or a `tree` for nested rows) over a provider, which builds only the rows on screen, owns the focus and the keys, and reports the cursor row to assistive technology: never one focusable element per row, and never a loop over every row while rendering. If you need a control that does not exist, add it to GeppUI and use it; do not hand-roll it in a screen.
- Colours, spacing and motion come from theme tokens and `Metrics`. No literal colours or pixel constants in screens.
- Sizes are logical pixels through `Metrics`, so the interface scale and device-pixel snapping keep working.
- Motion is interruptible and honours reduced motion.
- What a window shows to work with, as a widget, in GeppIO Code or in a floating window, is an entry of `geppio_app_core::surfaces` (GeppIO's in `src/geppio/src/surfaces.rs`). A host asks the registry and never matches on a surface.
- What goes above a window's content is a layer of its one stack: a GeppUI popover, dialog or list by itself, anything else in `geppui::layers::layer` with a band. GeppIO's own bands, for what follows the pointer while something is dragged and for the cover that keeps the pointer, are in `src/geppio-app-core/src/layers.rs`. The framework's `deferred`, `with_priority` and `defer_draw` are for the code of `geppui::layers` alone: `xtask check` refuses them everywhere else, in that file too.
- A child of full height fills its parent only when the parent has a height of its own. In a row whose height comes from its content, leave a bar's height out, and it stretches with the row.

## Every interactive element has

- a stable id (see the `testing-ui` skill);
- a visible keyboard focus ring and a keyboard path (Tab order, Enter/Space, arrows where a list or menu). A GeppUI component draws its ring; a control that draws itself puts `geppui::Ring` around itself last, or has `geppio_app_core::ui::ring_inside` as a child of its own where the edge of a scroller would cut the ring. `check policy` refuses one that is drawn as a shadow;
- keys as data: a GeppUI component declares actions and a key context and takes its keys from the installed `geppui::Keymap` (defaults in `geppui::keymap`, the application's in `src/geppio/src/keymap.rs`); never a key if-chain inside a component for something that is an action;
- an accessibility role, name and state;
- its label from the application's text (see the `writing-text` skill), never a literal in a library.

## Every message has one way to be said

- The window has one voice, an element outside the panels (`src/geppio/src/said.rs` over `geppui::Announcer`): it says a message when the thing happens, once however many places show it, and also when none does. A message that a place keeps is a `Notice` (`refused`, `done`, or `shown` when another message says its words); one that leaves nothing on screen is said with `Workbench::say`.
- Where a message is drawn it is only read: `Announce::Quiet` on its element, or on a component that takes one (a message bar, the toast). It gives the role, the name and the setting together; a role or a setting alone says nothing, and `xtask check` refuses one given by hand.
- `Alert`, at once: why something the person asked for was not done. `Status`, after what is being said: what an operation did. Nothing: what comes and goes by itself ("Loading…", a count that runs, the state of a document).
- Only what a person opens and finds once, a menu, a dialog or the reports' window, says its own message where it is drawn (`Announce::say` on that element).
- A message about a file or a folder that the person may not be looking at names it. What a program can repeat many times a second is said once, and again when it has rested (`document_follow/news.rs`).
- A control stays outside the element that is said: its name would be said with the message.
- In a test, `testkit::tests_said::Voice` gives what the window said, and `says` how an element is said.

## Behaviour

- No I/O, process start or waiting in `render`, event handlers or `cx.update`; use the background executor and deliver the result as an event (see the `guarding-performance` skill).
- Long lists are virtual: render only visible rows.
- A dialog takes focus when it opens, keeps Tab inside, also from a focus that was behind it (`geppui::layers::focus_next` and `focus_previous`, which the Workbench calls on Tab), and returns focus to its trigger when it closes.
- A control that has the focus may leave the screen: a button in a box that closes, a section that gives way to another. Give the focus to the place where the person goes on (the entry of the section just left, the widget just placed). Where none is given, the nearest element around it, or the Workbench, takes it (`geppui::focus::keep`), so Escape and the shortcuts go on working.
- State that several screens need lives in a shared service or model, not duplicated per screen.

## Visible changes

Changing what the user sees or how it behaves needs the owner's decision in the Issue first. List appearance problems you notice; do not fix them unasked.

## Before finishing

Run the `verifying-changes` checks, then `testing-ui`. Ask `architecture-reviewer` when you added a GeppUI component and `visual-reviewer` when pixels may have moved.
