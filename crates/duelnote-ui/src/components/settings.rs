//! Settings rows and the groups they sit in.

use gpui_kit::{prelude::FluentBuilder, *};

use super::primitives::TextStyleExt;
use crate::theme::{color, radius, space, text};

/// One setting: a title, a short line under it, and its control on the right.
#[derive(IntoElement)]
pub struct SettingRow {
    title: SharedString,
    line: Option<SharedString>,
    control: Option<AnyElement>,
}

impl SettingRow {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            line: None,
            control: None,
        }
    }

    pub fn line(mut self, line: impl Into<SharedString>) -> Self {
        self.line = Some(line.into());
        self
    }

    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap(space::S9)
            .py(space::S6)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .type_style(text::BODY, text::REGULAR, color::TEXT)
                            .child(self.title),
                    )
                    .when_some(self.line, |el, line| {
                        el.child(
                            div()
                                .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                                .child(line),
                        )
                    }),
            )
            .children(self.control)
    }
}

/// A titled group of setting rows on one panel, with hairlines between rows.
#[derive(IntoElement)]
pub struct SettingGroup {
    title: SharedString,
    rows: Vec<SettingRow>,
    /// Below the rows on the same panel, such as a list of devices.
    extra: Option<AnyElement>,
    /// On the heading's right, such as "Reset to recommended".
    action: Option<AnyElement>,
}

impl SettingGroup {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            rows: Vec::new(),
            extra: None,
            action: None,
        }
    }

    pub fn row(mut self, row: SettingRow) -> Self {
        self.rows.push(row);
        self
    }

    pub fn extra(mut self, extra: impl IntoElement) -> Self {
        self.extra = Some(extra.into_any_element());
        self
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }
}

impl RenderOnce for SettingGroup {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let mut panel = div()
            .flex()
            .flex_col()
            .px(space::S9)
            .py(space::S2)
            .rounded(radius::PANEL)
            .bg(color::VEIL);
        for (i, row) in self.rows.into_iter().enumerate() {
            if i > 0 {
                panel = panel.child(div().h(px(1.)).bg(color::HAIR));
            }
            panel = panel.child(row);
        }
        if let Some(extra) = self.extra {
            panel = panel.child(div().h(px(1.)).bg(color::HAIR)).child(extra);
        }
        div()
            .flex()
            .flex_col()
            .gap(space::S4)
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .px(space::S2)
                    .child(
                        div()
                            .type_style(text::LABEL, text::STRONG, color::TEXT)
                            .child(self.title),
                    )
                    .children(self.action),
            )
            .child(panel)
    }
}

/// A small status pill with a coloured dot: green when fine, red when not.
pub fn status_tag(ok: bool, label: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(space::S2)
        .px(space::S4)
        .py(px(4.))
        .rounded(radius::PILL)
        .bg(color::VEIL_2)
        .type_style(text::CAPTION, text::REGULAR, color::SOFT)
        .child(div().size(px(6.)).rounded(radius::PILL).bg(if ok {
            color::HP_OK
        } else {
            color::HP_LOW
        }))
        .child(label.into())
}
