//! Review: a finished battle replayed turn by turn, with corrections.

use gpui_kit::*;

use crate::{
    assets::Icon,
    components::*,
    theme::{color, layout, space, text},
};

pub struct ReviewView;

fn match_info() -> Div {
    div()
        .flex()
        .items_baseline()
        .gap(space::S2)
        .child("Win against")
        .child(
            div()
                .flex()
                .items_baseline()
                .child(
                    div()
                        .type_style(text::LABEL, text::STRONG, color::TEXT)
                        .child("Kaito"),
                )
                .child(", doubles"),
        )
}

fn column() -> Div {
    div().flex_1().min_w_0().flex().flex_col().gap(space::S9)
}

impl Render for ReviewView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let you = column()
            .child(
                HealthCurve::new(
                    Side::You,
                    "Your team's health",
                    vec![0.98, 0.94, 0.84, 0.66, 0.61, 0.56, 0.46, 0.42, 0.37, 0.34],
                )
                .marked(Some(4)),
            )
            .child(
                SideSnapshot::new(Side::You, "You after turn 4")
                    .row("Kingambit", 0.977, "171", None)
                    .row("Maushold", 0.389, "58", None),
            )
            .child(
                OptionCard::new("calc-then", "The calc at that moment")
                    .kind(None, "Kowtow Cleave into Armarouge")
                    .range(Some(Range::new(0.98, 1.163)), None)
                    .verdict("Knocked it out, as expected 94% of the time")
                    .best(true)
                    .summary(true),
            );

        let ev = |side, parts: &[(&str, bool)]| {
            SpineItem::Event(SpineEvent::new(side, Rich::parts(parts)))
        };
        let spine = div()
            .w(layout_spine())
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S5)
            .child(TurnDial::custom(
                "Replay",
                "4 / 9",
                "turns",
                4. / 9.,
                color::CHECK,
            ))
            .child(
                div()
                    .flex()
                    .gap(space::S3)
                    .child(Button::new("prev", "Previous").compact())
                    .child(
                        Button::new("play", "Play")
                            .primary()
                            .compact()
                            .leading(Icon::Play),
                    )
                    .child(Button::new("next", "Next").compact()),
            )
            .child(Spine::new(
                "review-spine",
                vec![
                    SpineItem::Turn("Turn 4".into()),
                    ev(Some(Side::Them), &[("Indeedee-F used Follow Me", false)]),
                    SpineItem::Event(
                        SpineEvent::new(Some(Side::Them), Rich::plain("Psychic? Being checked"))
                            .check()
                            .selected(),
                    ),
                    ev(
                        None,
                        &[
                            ("Kingambit lost ", false),
                            ("2%", true),
                            (", Maushold ", false),
                            ("61%", true),
                        ],
                    ),
                    ev(
                        Some(Side::You),
                        &[("Maushold held on with its Focus Sash", false)],
                    ),
                    ev(
                        Some(Side::You),
                        &[("Kowtow Cleave. Armarouge fainted", false)],
                    ),
                    SpineItem::Turn("Turn 5".into()),
                    ev(Some(Side::Them), &[("Garchomp came in", false)]),
                    ev(Some(Side::You), &[("Maushold switched to Pelipper", false)]),
                ],
            ));

        let them = column()
            .child(
                HealthCurve::new(
                    Side::Them,
                    "Their team's health",
                    vec![0.94, 0.83, 0.58, 0.46, 0.33, 0.23, 0.17, 0.11, 0.08, 0.06],
                )
                .marked(Some(4)),
            )
            .child(CorrectionCard::new(
                "What did Armarouge use?",
                EvidenceCrop::new("From your screen, turn 4", None)
                    .placeholder("The opposing Armarouge used Exp nding Force!"),
                vec![
                    "Expanding Force".into(),
                    "Psychic".into(),
                    "Something else".into(),
                ],
            ))
            .child(
                SideSnapshot::new(Side::Them, "Opponent after turn 4")
                    .row("Indeedee-F", 0.64, "64%", None)
                    .row("Armarouge", 0., "0%", None),
            );

        backdrop()
            .font_family(crate::theme::FONT_FAMILY)
            .text_color(color::TEXT)
            .text_size(text::BODY)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .child(AppBar::new(Step::Review, match_info()))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .gap(space::S10)
                            .px(layout::EDGE)
                            .pt(space::S10)
                            .child(you)
                            .child(spine)
                            .child(them),
                    ),
            )
    }
}

fn layout_spine() -> Pixels {
    space::SPINE_WIDTH
}
