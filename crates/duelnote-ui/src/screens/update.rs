//! The update-needed screen: the battle store was written by a newer
//! Duelnote, so the whole app asks for an update and leaves the data alone.

use gpui_kit::*;

use crate::{
    assets::MARK,
    components::*,
    model::NewerData,
    theme::{color, radius, space, text},
};

pub struct UpdateNeeded {
    data: NewerData,
}

impl UpdateNeeded {
    pub fn new(data: NewerData) -> Self {
        Self { data }
    }

    /// The mockup's versions, for screenshots.
    pub fn demo() -> Self {
        Self::new(NewerData {
            this_version: "1.51.0".into(),
            written_by: Some("1.58.0".into()),
            releases: "https://github.com/AshmitW/duelnote/releases/latest".into(),
        })
    }

    fn fact(label: &str, value: String, tint: Rgba) -> Div {
        div()
            .flex()
            .justify_between()
            .gap(space::S7)
            .py(space::S6)
            .child(
                div()
                    .type_style(text::BODY, text::REGULAR, color::SOFT)
                    .child(label.to_string()),
            )
            .child(
                div()
                    .type_style(text::BODY, text::STRONG, tint)
                    .child(value),
            )
    }
}

impl Render for UpdateNeeded {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let url = self.data.releases.clone();
        let shown = url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .to_string();
        let brand = div()
            .absolute()
            .top(px(18.))
            .left(px(28.))
            .flex()
            .items_center()
            .gap(space::S4)
            .type_style(px(15.), text::STRONG, color::TEXT)
            .child(img(MARK).size(px(26.)).rounded(px(7.)))
            .child("Duelnote");
        let facts = div()
            .w(px(640.))
            .max_w_full()
            .px(space::S10)
            .py(space::S1)
            .rounded(radius::PANEL)
            .bg(color::VEIL)
            .child(Self::fact(
                "This Duelnote",
                self.data.this_version.clone(),
                color::TEXT,
            ))
            .child(div().h(px(1.)).bg(color::HAIR))
            .child(Self::fact(
                "Your data was last saved by",
                self.data
                    .written_by
                    .clone()
                    .unwrap_or_else(|| "a newer version".into()),
                color::HP_WARN,
            ));
        backdrop()
            .font_family(crate::theme::FONT_FAMILY)
            .text_color(color::TEXT)
            .text_size(text::BODY)
            .child(brand)
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(space::S10)
                    .px(space::S12)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(space::S4)
                            .text_center()
                            .child(img(MARK).size(px(56.)).rounded(px(14.)).mb(space::S5))
                            .child(
                                div()
                                    .type_style(text::HERO, text::STRONG, color::TEXT)
                                    .child("Update Duelnote"),
                            )
                            .child(
                                div()
                                    .max_w(px(560.))
                                    .type_style(text::BODY, text::REGULAR, color::SOFT)
                                    .child(
                                        "Your battles and teams were saved by a newer Duelnote than this one. Update to keep using them. Nothing has been changed.",
                                    ),
                            ),
                    )
                    .child(facts)
                    .child(
                        div()
                            .type_style(text::SECONDARY, text::REGULAR, color::MUTE)
                            .child("Your data stays where it is until a newer Duelnote opens it."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(space::S5)
                            .child(
                                Button::new("update-download", "Download the latest version")
                                    .primary()
                                    .on_click(move |_, _, cx| cx.open_url(&url)),
                            )
                            .child(
                                div()
                                    .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                                    .child(format!("Opens {shown}")),
                            ),
                    ),
            )
    }
}
