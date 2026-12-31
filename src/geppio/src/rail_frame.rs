//! The frame of the rail in both experiences: the primary area (the header cell and the
//! scrolling tools column), the footer, and the account controls at its foot.
use geppui::{Accessible, AutomationId, Ring, anchor_probe, icon_button};
use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::bars::TOOLS_TOP;
use crate::i18n::{Msg, Tr};
use crate::workbench::Workbench;

impl Workbench {
    /// The account controls at the foot of both rails: the profile avatar, which
    /// opens the profile menu beside the rail, and the Settings gear, pressed while Settings
    /// is open. The theme toggle left the rail: theme lives in the profile menu and Settings.
    pub(crate) fn rail_account(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        tr: Tr,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> [AnyElement; 2] {
        let profile_open = self.menu == Some(crate::panels::Menu::Profile);
        let settings_open = self.menu == Some(crate::panels::Menu::Settings);
        let focus = &self.triggers.profile;
        let ring = Ring::of(focus, px(2.0), window, cx);
        // Around the avatar while its menu is open; the ring of the focus takes the same place.
        let opened =
            profile_open && !(focus.is_focused(window) && window.last_input_was_keyboard());
        let width = m.px(2.0);
        let avatar = geppui::titled(
            div()
                .automation_id("rail-profile")
                .accessible(gpui::Role::Button, tr.t(Msg::RailProfileMenu))
                .accessible_expanded(profile_open)
                .track_focus(focus)
                .relative()
                .mt(m.px(2.0))
                .flex()
                .items_center()
                .justify_center()
                .size(m.px(32.0))
                .rounded_full()
                .cursor_pointer()
                .hover(move |s| s.bg(t.control_hover))
                .when(opened, |el| {
                    el.child(
                        div()
                            .absolute()
                            .inset(-width)
                            .rounded_full()
                            .border(width)
                            .border_color(t.accent_border),
                    )
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.menu == Some(crate::panels::Menu::Profile) {
                        this.set_menu(None, None, Some(window), cx)
                    } else {
                        let trigger = this.triggers.profile.clone();
                        this.set_menu(Some(crate::panels::Menu::Profile), Some(trigger), None, cx)
                    }
                }))
                .child(anchor_probe(&self.profile_anchor))
                .child(
                    gpui::img("avatar.png")
                        .size(m.px(26.0))
                        .rounded_full()
                        .flex_none(),
                ),
            "rail-profile",
            Some("Dev".into()),
        )
        .ring(ring);
        let gear = div().mt(m.px(2.0)).child(
            icon_button("rail-settings", "cog-6-tooth")
                .label(tr.t(Msg::SettingsTitle))
                .color(if settings_open { t.accent } else { t.text })
                .pressed(settings_open)
                .on_click(cx.listener(|this, _, _, cx| {
                    let trigger = this.controls.handle("rail-settings", cx);
                    this.set_menu(Some(crate::panels::Menu::Settings), Some(trigger), None, cx)
                })),
        );
        [avatar.into_any_element(), gear.into_any_element()]
    }

    /// The rail panel of both experiences: the primary area (the header cell
    /// and the scrolling tools column; hovering it opens the peek) and the footer. `column`
    /// holds absolutely placed buttons, the column height and its scroll handle.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rail_frame(
        &self,
        m: geppui::Metrics,
        t: geppui::Theme,
        rail: geppio_core::Rect,
        header: Option<AnyElement>,
        column: (Vec<AnyElement>, f32, &gpui::ScrollHandle),
        zones: Vec<AnyElement>,
        footer: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let (buttons, column_h, scroll) = column;
        geppio_app_core::place::abs(m, rail)
            .bg(t.region)
            .child(
                div()
                    .id("rail-primary")
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(m.px(geppio_core::shell::RAIL as f32))
                    .h(m.px((rail.h * 2.0 / 3.0) as f32))
                    .on_hover(
                        cx.listener(|this, hovered: &bool, _, cx| this.peek_hover(*hovered, cx)),
                    )
                    .children(header)
                    .child(
                        div()
                            .id("rail-tools")
                            .absolute()
                            .left_0()
                            .top(m.px(TOOLS_TOP))
                            .w(m.px(geppio_core::shell::RAIL as f32))
                            .h(m.px(((rail.h * 2.0 / 3.0) as f32 - TOOLS_TOP).max(0.0)))
                            // `--scrollbar-size: 5px; --scrollbar-inset: 0`, with the end arrows.
                            .child(
                                geppui::scroll_area("rail-tools-viewport", scroll)
                                    .gutter(5.0, 5.0)
                                    .child(
                                        div()
                                            .relative()
                                            .w_full()
                                            .h(m.px(column_h))
                                            .children(buttons),
                                    ),
                            ),
                    )
                    .children(zones),
            )
            .child(
                div()
                    .absolute()
                    .left(m.px(8.0))
                    .bottom(m.px(9.0))
                    .flex()
                    .flex_col()
                    .gap(m.px(9.0))
                    .children(footer),
            )
    }
}
