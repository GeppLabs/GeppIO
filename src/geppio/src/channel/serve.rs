//! The running channel: its threads, the UI task and the commands.
use std::{
    cell::RefCell,
    future::Future,
    io::Write as _,
    path::{Path, PathBuf},
    pin::Pin,
    rc::Rc,
    sync::mpsc,
    task::{Context as TaskContext, Poll, Waker},
    time::{Duration, Instant},
};

use gpui::{App, AppContext as _, AsyncApp, Bounds, FutureExt as _, Pixels, WindowHandle};
use serde_json::{Value, json};

use super::lines::{self, Line};
use super::protocol::{self, Command, MAX_LINE, Request};
use super::{input, measure};
use crate::workbench::Workbench;

/// Consecutive idle frames `wait_idle` asks for.
const QUIET_FRAMES: u32 = 2;
/// The longest wait for one frame. A window that draws none (minimised) fails the request
/// instead of holding the channel, which then still sees its input end.
const FRAME_LIMIT: Duration = Duration::from_secs(5);

/// The test profile the channel serves: its path and the identity it had when the channel
/// started, to which every capture's folders are anchored.
struct Profile {
    path: PathBuf,
    identity: Option<geppio_platform::Identity>,
}

/// Starts the channel for `window`, serving the test profile `profile` (see
/// [`super::profile_for`]).
pub fn start(profile: PathBuf, window: WindowHandle<Workbench>, cx: &mut App) {
    let profile = Profile {
        identity: profile.to_str().and_then(geppio_platform::file_identity),
        path: profile,
    };
    let (sender, receiver) = lines::queue();
    let reader = std::thread::Builder::new()
        .name("automation-input".into())
        .spawn(move || {
            let stdin = std::io::stdin().lock();
            lines::read_lines(stdin, MAX_LINE, |line| sender.send(line));
        });
    let (out, replies) = mpsc::channel::<String>();
    let writer = std::thread::Builder::new()
        .name("automation-output".into())
        .spawn(move || {
            let mut stdout = std::io::stdout().lock();
            for reply in replies {
                if writeln!(stdout, "{reply}")
                    .and_then(|()| stdout.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
    let (Ok(_), Ok(writer)) = (reader, writer) else {
        // Without its threads the channel cannot serve; the test run sees no ready line.
        return;
    };
    cx.spawn(async move |cx| {
        let _ = out.send(protocol::ready());
        while let Some(line) = receiver.next().await {
            let request = match line {
                Line::Text(text) => protocol::parse(&text),
                Line::Oversized => Err(protocol::Refusal {
                    id: None,
                    message: format!("the line is longer than {MAX_LINE} bytes"),
                }),
                Line::NotUtf8 => Err(protocol::Refusal {
                    id: None,
                    message: "the line is not UTF-8".into(),
                }),
            };
            let (reply, quit) = match request {
                Err(refusal) => (protocol::error(refusal.id, &refusal.message, None), false),
                Ok(Request { id, command }) => {
                    let quit = command == Command::Quit;
                    let reply = match run(command, &profile, window, cx).await {
                        Ok(result) => protocol::ok(id, result),
                        Err(Failure(message, details)) => {
                            protocol::error(Some(id), &message, details)
                        }
                    };
                    (reply, quit)
                }
            };
            if out.send(reply).is_err() || quit {
                break;
            }
        }
        // The input ended (the runner is gone) or `quit` was asked: the replies are written,
        // then the application closes.
        drop(out);
        let _ = cx.background_spawn(async move { writer.join() }).await;
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// A failed command: its message and optional details for the error object.
pub(super) struct Failure(pub(super) String, pub(super) Option<Value>);

pub(super) fn fail(message: impl Into<String>) -> Failure {
    Failure(message.into(), None)
}

async fn run(
    command: Command,
    profile: &Profile,
    window: WindowHandle<Workbench>,
    cx: &mut AsyncApp,
) -> Result<Value, Failure> {
    let gone = || fail("the window is closed");
    let input = matches!(
        command,
        Command::Click { .. }
            | Command::Hover(_)
            | Command::Press(_)
            | Command::Type(_)
            | Command::Measure { .. }
            | Command::Wheel { .. }
            | Command::Drag { .. }
    );
    if input {
        // What `stats` counts since the last input starts again here.
        window
            .update(cx, |workbench, _, _| workbench.automation.paints.input())
            .map_err(|_| gone())?;
    }
    match command {
        Command::Tree => on_window(window, cx, |window, _| tree(window)),
        Command::State => window
            .update(cx, |workbench, window, cx| {
                let now = geppui::now(cx);
                workbench.app_state(now, window, cx)
            })
            .map_err(|_| gone()),
        Command::Click { target, held } => {
            pointer(&target, Some(held), window, cx)?;
            drawn(window, cx).await
        }
        Command::Hover(target) => {
            pointer(&target, None, window, cx)?;
            drawn(window, cx).await
        }
        Command::Press(keys) => {
            let strokes = cx
                .update(|cx| input::keystrokes(&keys, cx))
                .ok_or_else(|| fail(format!("`{keys}` is not a keystroke sequence")))?;
            for stroke in strokes {
                on_window(window, cx, |window, cx| input::press(stroke, window, cx))?;
            }
            drawn(window, cx).await
        }
        Command::Type(text) => {
            for c in text.chars() {
                on_window(window, cx, |window, cx| {
                    input::press(input::typed(c), window, cx)
                })?;
            }
            drawn(window, cx).await
        }
        Command::WaitIdle { timeout_ms } => wait_idle(window, timeout_ms, cx).await,
        Command::Capture(relative) => capture(profile, &relative, window, cx).await,
        Command::Measure { input, repeat } => measure::measure(input, repeat, window, cx).await,
        Command::Wheel {
            target,
            delta,
            steps,
            timed,
            rest,
        } => measure::wheel(&target, delta, steps, timed, rest, window, cx).await,
        Command::Drag {
            target,
            path,
            timed,
        } => measure::drag(&target, &path, timed, window, cx).await,
        Command::Stats => measure::stats(window, cx),
        Command::Quit => Ok(json!({})),
    }
}

/// A click with `held` modifiers on, or (`None`) the pointer over, the centre of the element
/// `target`.
fn pointer(
    target: &str,
    click: Option<protocol::Held>,
    window: WindowHandle<Workbench>,
    cx: &mut AsyncApp,
) -> Result<Value, Failure> {
    on_window(window, cx, |window, cx| {
        let bounds = locate(target, window)?;
        match click {
            Some(held) => input::click(bounds, held, window, cx),
            None => input::hover(bounds, window, cx),
        }
        Ok(json!({}))
    })?
}

/// Replies once the window drew a frame after the input: hover and other per-frame effects
/// of the input are then applied.
async fn drawn(window: WindowHandle<Workbench>, cx: &mut AsyncApp) -> Result<Value, Failure> {
    next_frame(window, true, cx).await?;
    Ok(json!({}))
}

/// Waits for the window's next frame, for at most [`FRAME_LIMIT`]. With `redraw` the window
/// is marked for redrawing, so the frame is drawn anew; without it the frame only presents
/// what is already drawn (a timed step of the measuring commands drew it) and draws again
/// only if something else changed. A frame that does not come is reported with what the
/// window did meanwhile, which tells its causes apart: a window not shown (minimised or
/// hidden), a thread that answered late (blocked), or frames drawn without this request's (a
/// lost request).
pub(super) async fn next_frame(
    window: WindowHandle<Workbench>,
    redraw: bool,
    cx: &mut AsyncApp,
) -> Result<(), Failure> {
    let drawn = FrameDrawn::default();
    let signal = drawn.clone();
    let asked = Instant::now();
    let renders = window
        .update(cx, |workbench, _, _| workbench.automation.renders)
        .map_err(|_| fail("the window is closed"))?;
    on_window(window, cx, |window, _| {
        window.on_next_frame(move |_, _| signal.set());
        if redraw {
            window.refresh();
        }
    })?;
    let executor = cx.background_executor().clone();
    if drawn.with_timeout(FRAME_LIMIT, &executor).await.is_ok() {
        return Ok(());
    }
    let seen = window
        .update(cx, |workbench, window, _| {
            format!(
                "answered after {} ms; {} frames rendered meanwhile; window {}, {}",
                asked.elapsed().as_millis(),
                workbench.automation.renders.wrapping_sub(renders),
                if window.is_visible() {
                    "shown"
                } else {
                    "not shown"
                },
                if window.is_window_active() {
                    "active"
                } else {
                    "inactive"
                },
            )
        })
        .unwrap_or_else(|_| "the window is closed".to_owned());
    Err(fail(format!(
        "the window drew no frame within 5 s ({seen})"
    )))
}

/// Runs `f` on the window without holding its root view: the input `f` dispatches reaches
/// the view's own handlers, which update it.
pub(super) fn on_window<R>(
    window: WindowHandle<Workbench>,
    cx: &mut AsyncApp,
    f: impl FnOnce(&mut gpui::Window, &mut App) -> R,
) -> Result<R, Failure> {
    cx.update_window(window.into(), |_, window, cx| f(window, cx))
        .map_err(|_| fail("the window is closed"))
}

/// Logical pixels, rounded to hundredths for stable output.
fn px(value: Pixels) -> f64 {
    (f64::from(f32::from(value)) * 100.0).round() / 100.0
}

fn tree(window: &gpui::Window) -> Value {
    let elements: Vec<Value> = geppui::automation::elements(window)
        .into_iter()
        .map(|e| {
            let b = e.bounds;
            let mut element = json!({
                "id": e.id.as_ref(),
                "bounds": [px(b.origin.x), px(b.origin.y), px(b.size.width), px(b.size.height)],
                "role": e.role.map(geppui::automation::role_name),
                "name": e.name.as_ref().map(|n| n.as_ref()),
                "states": e.states,
            });
            if let Some(live) = e.live {
                element["live"] = json!(super::live_name(live));
            }
            element
        })
        .collect();
    json!({ "elements": elements })
}

/// The bounds of the one element `target` on screen, inside the window.
pub(super) fn locate(target: &str, window: &gpui::Window) -> Result<Bounds<Pixels>, Failure> {
    let shown = geppui::automation::elements(window);
    let matches: Vec<Bounds<Pixels>> = shown
        .iter()
        .filter(|e| e.id == target)
        .map(|e| e.bounds)
        .collect();
    let viewport = Bounds::new(gpui::Point::default(), window.viewport_size());
    let ids = || {
        let mut ids: Vec<&str> = shown.iter().map(|e| e.id.as_ref()).collect();
        ids.sort_unstable();
        ids.dedup();
        Some(json!({ "ids": ids }))
    };
    match matches.as_slice() {
        [bounds] if viewport.contains(&bounds.center()) && !bounds.is_empty() => Ok(*bounds),
        [_] => Err(Failure(format!("`{target}` is outside the window"), ids())),
        [] => Err(Failure(format!("no element `{target}` on screen"), ids())),
        _ => Err(Failure(
            format!("`{target}` is on screen more than once"),
            ids(),
        )),
    }
}

/// Replies once two consecutive frames found the window idle ([`super::busy_reasons`]):
/// each round draws a frame and waits until it is drawn, so the wait follows the frames and
/// never sleeps.
async fn wait_idle(
    window: WindowHandle<Workbench>,
    timeout_ms: u64,
    cx: &mut AsyncApp,
) -> Result<Value, Failure> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let (mut quiet, mut frames) = (0, 0u32);
    loop {
        next_frame(window, true, cx).await?;
        frames += 1;
        let reasons = window
            .update(cx, |workbench, window, cx| {
                let now = geppui::now(cx);
                let state = workbench.app_state(now, window, cx);
                let mut reasons = super::busy_reasons(workbench.automation.animating, &state);
                // A Git query deferred until the disk is free starts on the next frame.
                if workbench.git_wants_drain(crate::disk_follow::disk_now(cx)) {
                    reasons.push("git");
                }
                reasons
            })
            .map_err(|_| fail("the window is closed"))?;
        quiet = if reasons.is_empty() { quiet + 1 } else { 0 };
        if quiet >= QUIET_FRAMES {
            return Ok(json!({ "frames": frames }));
        }
        if Instant::now() >= deadline {
            return Err(Failure(
                format!("not idle after {timeout_ms} ms"),
                Some(json!({ "busy": reasons })),
            ));
        }
    }
}

/// Resolves once the frame it was handed to is drawn.
#[derive(Clone, Default)]
struct FrameDrawn(Rc<RefCell<(bool, Option<Waker>)>>);

impl FrameDrawn {
    fn set(&self) {
        let mut state = self.0.borrow_mut();
        state.0 = true;
        if let Some(waker) = state.1.take() {
            waker.wake();
        }
    }
}

impl Future for FrameDrawn {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<()> {
        let mut state = self.0.borrow_mut();
        if state.0 {
            Poll::Ready(())
        } else {
            state.1 = Some(cx.waker().clone());
            Poll::Pending
        }
    }
}

/// Writes the window's last frame as a PNG file at `relative` inside the test profile.
async fn capture(
    profile: &Profile,
    relative: &str,
    window: WindowHandle<Workbench>,
    cx: &mut AsyncApp,
) -> Result<Value, Failure> {
    let path = protocol::capture_path(&profile.path, relative).map_err(fail)?;
    let image = window
        .update(cx, |_, window, _| window.render_to_image())
        .map_err(|_| fail("the window is closed"))?
        .map_err(|e| fail(format!("the frame could not be captured: {e}")))?;
    let (width, height) = image.dimensions();
    let rgba = image.into_raw();
    let (folder, anchor) = (profile.path.clone(), profile.identity);
    let written = cx
        .background_spawn(
            async move { write_capture(&folder, anchor, &path, width, height, &rgba) },
        )
        .await;
    written.map_err(fail)?;
    Ok(json!({ "path": relative, "width": width, "height": height }))
}

/// Encodes and writes the capture through handles. The profile is held as the folder whose
/// identity the channel recorded when it started; each folder between it and the file is
/// created when missing and then held in turn as a plain folder directly inside the one held
/// before it (a link, a junction, another object or a path that resolves elsewhere is
/// refused), so none of them can be renamed, moved or replaced while the file is created new
/// inside the last one and written through its own handle. A write that fails leaves no file.
fn write_capture(
    profile: &Path,
    anchor: Option<geppio_platform::Identity>,
    path: &Path,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(), String> {
    let png = super::png::encode_rgba(width, height, rgba)
        .map_err(|e| format!("the frame could not be encoded: {e:?}"))?;
    let relative = path
        .strip_prefix(profile)
        .map_err(|_| "the capture path left the profile".to_owned())?;
    let text = |p: &Path| {
        p.to_str()
            .map(str::to_owned)
            .ok_or_else(|| "the capture path is not Unicode".to_owned())
    };
    let anchor = anchor.ok_or_else(|| "the test profile could not be identified".to_owned())?;
    let mut leaf = geppio_platform::pin_folder(&text(profile)?, anchor).ok_or_else(|| {
        "the test profile is no longer the folder the channel started with".to_owned()
    })?;
    // The ancestors of `leaf`, held until the file is written.
    let mut held = Vec::new();
    let mut folder = profile.to_path_buf();
    if let Some(parent) = relative.parent() {
        for part in parent.components() {
            folder.push(part);
            if std::fs::symlink_metadata(&folder).is_err() {
                std::fs::create_dir(&folder)
                    .map_err(|e| format!("the capture folder could not be created: {e}"))?;
            }
            let pin = text(Path::new(part.as_os_str()))
                .ok()
                .and_then(|name| geppio_platform::pin_child(&leaf, &name))
                .ok_or_else(|| "a folder of the capture path is not a plain folder".to_owned())?;
            held.push(std::mem::replace(&mut leaf, pin));
        }
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "the capture path has no file name".to_owned())?;
    let mut file = geppio_platform::create_in(&leaf, name).map_err(|outcome| match outcome {
        geppio_platform::CreateOutcome::Exists => "the capture file already exists".to_owned(),
        _ => "the capture file could not be created".to_owned(),
    })?;
    let mut handle = file
        .file()
        .ok_or_else(|| "the capture file is closed".to_owned())?;
    handle
        .write_all(&png)
        .and_then(|()| handle.flush())
        .map_err(|e| format!("the capture could not be written: {e}"))?;
    file.keep();
    file.close();
    drop(held);
    Ok(())
}
