//! An area that comes back on screen: nothing held its lines meanwhile, so it fills its view again, and
//! no frame of that is more than any other.

use std::sync::Arc;

use geppui::testing::{ViewTest, counted};
use gpui::TestAppContext;

use super::filling::{HINDI, LATIN, frames, of_signs, page, tall};
use super::{
    Host, draws, fill, focus_on, in_surface, name, next_frame, on_surface, one_frame, show, told,
};
use crate::draw::cost;
use crate::draw::fill::{DRAW_COST, NEW_COST};
use crate::testkit::{button, column, node, piece, prepared, text};
use crate::values::Values;
use crate::words::LINE_COST;

/// Takes the area off the screen, or puts it there, and draws the window once.
fn place(host: &mut ViewTest<Host>, size: Option<(f32, f32)>) {
    let view = host.view().clone();
    host.cx().update(|_, cx| {
        view.update(cx, |host, cx| {
            host.size = size;
            cx.notify();
        });
    });
}

/// Takes the area off the screen for two frames, does something meanwhile, and brings it back: what
/// each frame laid out of lines, until its view is there. The framework has the lines of a frame until
/// the second one after it.
fn away_and_back(
    host: &mut ViewTest<Host>,
    meanwhile: impl FnOnce(&mut ViewTest<Host>),
) -> Vec<usize> {
    let size = host.read(|host, _| host.size);
    let before = draws(host);
    place(host, None);
    place(host, None);
    assert!(!host.exists("area"));
    meanwhile(host);
    assert_eq!(draws(host), before, "nobody sees it");
    told(host);
    let mut before = host.shaped_lines();
    place(host, size);
    let mut lines = Vec::new();
    loop {
        let own = told(host);
        let [frame] = &own[..] else {
            panic!("it is one frame: {own:?}");
        };
        let most = DRAW_COST.max(frame.again + NEW_COST);
        assert!(frame.new + frame.again <= most, "{frame:?}");
        assert!(!lines.is_empty() || frame.again == 0, "{frame:?}");
        let now = host.shaped_lines();
        lines.push(now - before);
        before = now;
        if !next_frame(host) {
            host.assert_quiet();
            return lines;
        }
    }
}

/// All that was in view is new, for its lines are laid out again: in as many frames as when it came
/// first, whether the tree is the one that it had or one that came meanwhile, and that is there from the
/// first frame on.
#[gpui::test]
fn an_area_that_comes_back_fills_its_view_again(cx: &mut TestAppContext) {
    let (rows, across, letters) = (57, 6, 40);
    // One text costs at least this. The last one of a frame may be there in part, which is another line
    // than the whole of it, and so is the sign at the end of those that are cut.
    let most = DRAW_COST / (cost::TEXT + LINE_COST + letters);
    let all = rows * across;
    let is_filled = |lines: &[usize]| {
        let laid: usize = lines.iter().sum();
        (all..=all + lines.len()).contains(&laid) && lines.iter().all(|own| *own <= most)
    };
    for first in [LATIN, HINDI] {
        let mut cx = counted(cx);
        let mut host = tall(&mut cx, rows);
        show(&mut host, &page(rows, across, first, letters));
        assert!(frames(&mut host) > 1);
        // One that is painted again beside something else is no other.
        host.update(|_, _, cx| cx.notify());
        host.update(|host, _, cx| host.surface.area.update(cx, |_, cx| cx.notify()));
        assert!(told(&mut host).iter().all(|own| own.new == 0));

        let lines = away_and_back(&mut host, |_| {});
        assert!(is_filled(&lines), "{lines:?}");

        // A tree of the same texts but for one, that came while nobody saw it.
        let other = page(rows, across, first, letters).replacen("0000", "9999", 1);
        let next = prepared(&other);
        let lines = away_and_back(&mut host, |host| {
            one_frame(host, |surface, cx| surface.show(Some(next), cx));
        });
        let says = name(&mut host, "area-t0").unwrap_or_default();
        assert!(says.starts_with("9999"), "{says}");
        assert!(is_filled(&lines), "{lines:?}");
    }
}

/// What was drawn of its signs is there still: a page of them takes three frames, and took as many as
/// it has lines at the least.
#[gpui::test]
fn an_area_that_comes_back_knows_its_signs(cx: &mut TestAppContext) {
    let (texts, signs) = (43, 40);
    let mut host = tall(cx, 43);
    show(&mut host, &of_signs(texts, signs));
    assert!(frames(&mut host) >= texts);
    place(&mut host, None);
    place(&mut host, Some((640.0, 18.0 * 43.0)));
    assert_eq!(frames(&mut host), 3);
}

/// An area that nobody draws any more, for it is off the screen or closed, keeps nothing of what goes:
/// neither the tree that it showed nor the one that came after, nor their values. Nor does it keep the
/// nodes that the person was in.
#[gpui::test]
fn what_goes_does_not_wait_for_a_draw(cx: &mut TestAppContext) {
    let mut host = tall(cx, 43);
    let trees = ["first", "second"].map(|own| {
        let go = button("go", "");
        prepared(&column("", &[&text("t", own, ""), &go]))
    });
    let go = Arc::downgrade(piece(&trees[0], "area-go"));
    let values = [Arc::new(Values::default()), Arc::new(Values::default())];
    let kept = (
        trees.each_ref().map(Arc::downgrade),
        values.each_ref().map(Arc::downgrade),
    );
    let ([first, second], [one, other]) = (trees, values);
    one_frame(&mut host, |surface, cx| {
        surface.show(Some(first), cx);
        surface.set(one, cx);
    });
    focus_on(&mut host, Some(node("go")));
    assert!(in_surface(&mut host) && !on_surface(&mut host));
    place(&mut host, None);
    one_frame(&mut host, |surface, cx| {
        surface.show(Some(second), cx);
        surface.set(other, cx);
    });
    let before = draws(&host);
    let is_there = || {
        let trees = kept.0.each_ref().map(|own| own.strong_count() > 0);
        (trees, kept.1.each_ref().map(|own| own.strong_count() > 0))
    };
    assert_eq!(is_there(), ([true, true], [true, true]));
    one_frame(&mut host, |surface, cx| {
        surface.show(None, cx);
        surface.set(Arc::default(), cx);
    });
    host.cx().run_until_parked();
    assert_eq!(is_there(), ([false, false], [false, false]));
    assert_eq!(go.strong_count(), 0);
    assert_eq!(draws(&host), before);
}

/// What the plugin asked of the focus is over with the area that leaves the screen, also when it was
/// asked for in a tree that waits: it does not go anywhere as the person comes back, much later.
#[gpui::test]
fn a_focus_does_not_wait_for_an_area_to_come_back(cx: &mut TestAppContext) {
    let next = column("", &[&text("t", "x", ""), &button("go", "")]);
    let size = Some((640.0, 18.0 * 43.0));
    // The tree came while the area was away, and then before that.
    for was_there in [false, true] {
        let mut host = tall(cx, 43);
        show(&mut host, &of_signs(16, 40));
        if !was_there {
            fill(&mut host);
            place(&mut host, None);
        }
        let next = prepared(&next);
        one_frame(&mut host, |surface, cx| surface.show(Some(next), cx));
        focus_on(&mut host, Some(node("go")));
        if was_there {
            assert!(!host.exists("area-go"), "it waits");
            place(&mut host, None);
        }
        fill(&mut host);
        place(&mut host, size);
        assert!(
            host.exists("area-go"),
            "it is there from the first frame on"
        );
        fill(&mut host);
        assert!(!in_surface(&mut host), "was there: {was_there}");
        // Nothing of it is left for what comes later.
        show(&mut host, &column("", &[&button("go", "")]));
        fill(&mut host);
        assert!(!in_surface(&mut host) && !on_surface(&mut host));
    }
    // One that comes on screen with its tree by the same act takes it.
    let mut host = tall(cx, 43);
    place(&mut host, None);
    let view = host.view().clone();
    let next = prepared(&next);
    host.cx().update(|window, cx| {
        view.update(cx, |host, cx| {
            host.surface.show(Some(next), cx);
            host.surface.focus_on(Some(node("go")), 0, window, cx);
            host.size = size;
            cx.notify();
        });
    });
    fill(&mut host);
    assert!(in_surface(&mut host) && !on_surface(&mut host));
    assert_eq!(name(&mut host, "area-go").as_deref(), Some("Go"));
}
