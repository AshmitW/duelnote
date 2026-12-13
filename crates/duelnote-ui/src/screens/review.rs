//! Review: a finished battle replayed turn by turn, with corrections.

use std::{rc::Rc, time::Duration};

use gpui_kit::{
    component::input::{Input, InputState},
    prelude::FluentBuilder,
    *,
};

use crate::{
    assets::Icon,
    components::*,
    model::{BattleResult, LineSide, ReviewAction, ReviewData, ReviewLine, SnapshotRow},
    theme::{color, glow, layout, radius, space, text},
};

type OnAction = Rc<dyn Fn(i64, ReviewAction, &mut Window, &mut App)>;

/// How long each turn shows while playing.
const PLAY_STEP: Duration = Duration::from_millis(1600);

pub struct ReviewView {
    /// None shows the design demo.
    data: Option<ReviewData>,
    /// The turn showing, as an index into `data.turns`.
    at: usize,
    /// Which unsure line of the turn the correction card is on.
    check: usize,
    chosen: usize,
    fix: Option<Entity<InputState>>,
    /// Brief inline feedback after keeping, removing, fixing or undoing a check.
    feedback: Option<SharedString>,
    playing: Option<Task<()>>,
    on_action: Option<OnAction>,
}

impl Default for ReviewView {
    fn default() -> Self {
        Self::demo_view()
    }
}

impl ReviewView {
    pub fn demo_view() -> Self {
        Self {
            data: None,
            at: 0,
            check: 0,
            chosen: 0,
            fix: None,
            feedback: None,
            playing: None,
            on_action: None,
        }
    }

    /// Shows a battle. Keeps the turn showing when the same battle comes back
    /// after an edit.
    pub fn set_data(&mut self, data: ReviewData, cx: &mut Context<Self>) {
        let same = self.data.as_ref().is_some_and(|d| d.id == data.id);
        if !same {
            self.at = 0;
            self.check = 0;
            self.feedback = None;
            self.playing = None;
        }
        self.at = self.at.min(data.turns.len().saturating_sub(1));
        if let Some(turn) = data.turns.get(self.at) {
            let count = turn.lines.iter().filter(|l| l.check).count();
            if self.check >= count {
                self.check = 0;
            }
        }
        self.chosen = 0;
        self.data = Some(data);
        cx.notify();
    }

    pub fn on_action(&mut self, f: impl Fn(i64, ReviewAction, &mut Window, &mut App) + 'static) {
        self.on_action = Some(Rc::new(f));
    }

    /// Shows the step at `at` (0 is the start).
    pub fn show_turn(&mut self, at: usize, cx: &mut Context<Self>) {
        self.go(at, cx);
    }

    fn go(&mut self, at: usize, cx: &mut Context<Self>) {
        let last = self
            .data
            .as_ref()
            .map_or(0, |d| d.turns.len().saturating_sub(1));
        self.at = at.min(last);
        self.check = 0;
        self.chosen = 0;
        self.feedback = None;
        cx.notify();
    }

    fn toggle_play(&mut self, cx: &mut Context<Self>) {
        if self.playing.take().is_some() {
            cx.notify();
            return;
        }
        let last = self
            .data
            .as_ref()
            .map_or(0, |d| d.turns.len().saturating_sub(1));
        if self.at >= last {
            self.at = 0;
        }
        self.playing = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PLAY_STEP).await;
                let more = this
                    .update(cx, |this, cx| {
                        let last = this
                            .data
                            .as_ref()
                            .map_or(0, |d| d.turns.len().saturating_sub(1));
                        if this.at >= last {
                            this.playing = None;
                            cx.notify();
                            return false;
                        }
                        this.go(this.at + 1, cx);
                        true
                    })
                    .unwrap_or(false);
                if !more {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn act(&mut self, action: ReviewAction, window: &mut Window, cx: &mut Context<Self>) {
        if let (Some(f), Some(data)) = (self.on_action.clone(), &self.data) {
            let id = data.id;
            self.feedback = Some(match &action {
                ReviewAction::Keep { .. } => "Kept reading".into(),
                ReviewAction::Remove { .. } => "Removed reading".into(),
                ReviewAction::Replace { .. } => "Fix saved".into(),
                ReviewAction::Undo => "Undid last fix".into(),
            });
            // Defer outside ReviewView's borrow: handling a fix synchronously
            // reloads the battle and calls `review_view.update(...)`.
            window.defer(cx, move |window, cx| f(id, action, window, cx));
        }
    }

    fn save_fix(&mut self, line: &ReviewLine, window: &mut Window, cx: &mut Context<Self>) {
        let index = line.index;
        let action = match self.chosen {
            0 => ReviewAction::Keep { index },
            1 => ReviewAction::Remove { index },
            _ => {
                let text = self
                    .fix
                    .as_ref()
                    .map(|f| f.read(cx).value().trim().to_string())
                    .unwrap_or_default();
                if text.is_empty() {
                    return;
                }
                ReviewAction::Replace { index, text }
            }
        };
        self.chosen = 0;
        self.act(action, window, cx);
    }
}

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

impl ReviewView {
    fn demo(&self, cx: &App) -> Div {
        let pic = |name: &str| species_picture(name, cx);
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
                    .row("Kingambit", 0.977, "171", pic("Kingambit"))
                    .row("Maushold", 0.389, "58", pic("Maushold")),
            )
            .child(
                OptionCard::new("calc-then", "The calc at that moment")
                    .kind(None, "Kowtow Cleave into Armarouge")
                    .range(Some(Range::new(0.98, 1.163)), None)
                    .verdict("Knocked it out, as expected 94% of the time")
                    .best(true)
                    .summary(true),
            );

        let ev = |side, actor: Option<&str>, parts: &[(&str, bool)]| {
            SpineItem::Event(SpineEvent::new(side, Rich::parts(parts)).picture(actor.and_then(pic)))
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
                    ev(
                        Some(Side::Them),
                        Some("Indeedee-F"),
                        &[("Indeedee-F used Follow Me", false)],
                    ),
                    SpineItem::Event(
                        SpineEvent::new(Some(Side::Them), Rich::plain("Psychic? Being checked"))
                            .picture(pic("Armarouge"))
                            .check()
                            .selected(),
                    ),
                    ev(
                        None,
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
                        Some("Maushold"),
                        &[("Maushold held on with its Focus Sash", false)],
                    ),
                    ev(
                        Some(Side::You),
                        Some("Kingambit"),
                        &[("Kowtow Cleave. Armarouge fainted", false)],
                    ),
                    SpineItem::Turn("Turn 5".into()),
                    ev(
                        Some(Side::Them),
                        Some("Garchomp"),
                        &[("Garchomp came in", false)],
                    ),
                    ev(
                        Some(Side::You),
                        Some("Pelipper"),
                        &[("Maushold switched to Pelipper", false)],
                    ),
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
                    .row("Indeedee-F", 0.64, "64%", pic("Indeedee-F"))
                    .row("Armarouge", 0., "0%", pic("Armarouge")),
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
                    .child(AppBar::new(Step::Review, match_info()).back(Page::History))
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

fn snapshot(side: Side, title: String, rows: &[SnapshotRow], cx: &App) -> SideSnapshot {
    rows.iter().fold(SideSnapshot::new(side, title), |s, r| {
        let fraction = if r.fainted { 0. } else { r.fraction };
        s.row(&r.name, fraction, &r.label, species_picture(&r.name, cx))
    })
}

/// "A better move?": what would have done better on this turn, with a way to
/// the next turn that had one.
fn better_card(
    b: &crate::model::BetterMove,
    data: &ReviewData,
    at: usize,
    cx: &mut Context<ReviewView>,
) -> AnyElement {
    let flagged: Vec<usize> = data
        .turns
        .iter()
        .enumerate()
        .filter(|(_, t)| t.better.is_some())
        .map(|(i, _)| i)
        .collect();
    let next = flagged
        .iter()
        .copied()
        .find(|&i| i > at)
        .or_else(|| flagged.first().copied().filter(|&i| i != at));
    let note = format!(
        "{} {} in this battle",
        flagged.len(),
        if flagged.len() == 1 { "turn" } else { "turns" }
    );
    let jump = cx.listener(move |this: &mut ReviewView, _: &ClickEvent, _, cx| {
        if let Some(i) = next {
            this.go(i, cx);
        }
    });
    NoticeCard::new("A better move?", b.why.clone())
        .detail(vec![
            ("You used".into(), b.used.clone().into()),
            ("Better".into(), b.better.clone().into()),
        ])
        .note(note)
        .ko()
        .action(Button::new("better-next", "Next").compact().on_click(jump))
        .into_any_element()
}

fn spine_item(line: &ReviewLine, selected: bool, cx: &App) -> SpineItem {
    let side = match line.side {
        LineSide::You => Some(Side::You),
        LineSide::Them => Some(Side::Them),
        LineSide::Neither => None,
    };
    let pic = line.actor.as_deref().and_then(|a| species_picture(a, cx));
    let mut ev = SpineEvent::new(side, Rich::plain(line.text.clone())).picture(pic);
    if line.check {
        ev = ev.check();
    }
    if selected {
        ev = ev.selected();
    }
    SpineItem::Event(ev)
}

impl ReviewView {
    fn real(&mut self, data: &ReviewData, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let at = self.at.min(data.turns.len().saturating_sub(1));
        let Some(turn) = data.turns.get(at) else {
            return div()
                .flex_1()
                .flex()
                .justify_center()
                .pt(space::S12)
                .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                .child("Nothing was read from this battle.");
        };
        let checks: Vec<&ReviewLine> = turn.lines.iter().filter(|l| l.check).collect();
        let current = checks.get(self.check).copied();
        let after = if turn.turn == 0 {
            "at the start".to_string()
        } else {
            format!("after turn {}", turn.turn)
        };

        let you = column()
            .child(
                HealthCurve::new(Side::You, "Your team's health", data.your_curve.clone())
                    .marked(Some(at)),
            )
            .child(snapshot(Side::You, format!("You {after}"), &turn.yours, cx))
            .children(turn.calc.as_ref().map(|c| {
                OptionCard::new("calc-then", "The calc at that moment")
                    .kind(None, &c.what)
                    .range(Some(Range::new(c.low, c.high)), None)
                    .verdict(c.verdict.clone())
                    .best(c.knocked_out)
                    .summary(true)
            }))
            .children(turn.better.as_ref().map(|b| better_card(b, data, at, cx)));

        let mut items = Vec::new();
        for (i, t) in data.turns.iter().enumerate().skip(at).take(2) {
            let flag = if t.better.is_some() {
                " · better move"
            } else {
                ""
            };
            items.push(SpineItem::Turn(if t.turn == 0 {
                "Start".into()
            } else {
                format!("Turn {}{flag}", t.turn).into()
            }));
            for line in &t.lines {
                let selected = i == at && current.is_some_and(|c| c.index == line.index);
                items.push(spine_item(line, selected, cx));
            }
        }
        let total = data.turns.last().map_or(0, |t| t.turn);
        let playing = self.playing.is_some();
        let spine = div()
            .w(layout_spine())
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S5)
            .child(TurnDial::custom(
                "Replay",
                &format!("{} / {total}", turn.turn),
                "turns",
                if total == 0 {
                    1.
                } else {
                    turn.turn as f32 / total as f32
                },
                color::CHECK,
            ))
            .child(
                div()
                    .flex()
                    .gap(space::S3)
                    .child(
                        Button::new("prev", "Previous")
                            .compact()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.playing = None;
                                this.go(this.at.saturating_sub(1), cx)
                            })),
                    )
                    .child(
                        Button::new("play", if playing { "Pause" } else { "Play" })
                            .primary()
                            .compact()
                            .leading(Icon::Play)
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_play(cx))),
                    )
                    .child(Button::new("next", "Next").compact().on_click(cx.listener(
                        |this, _, _, cx| {
                            this.playing = None;
                            this.go(this.at + 1, cx)
                        },
                    ))),
            )
            .when(data.can_undo, |el| {
                el.child(Button::new("undo", "Undo last fix").compact().on_click(
                    cx.listener(|this, _, window, cx| this.act(ReviewAction::Undo, window, cx)),
                ))
            })
            .child(Spine::new("review-spine", items));

        let mut them = column().child(
            HealthCurve::new(Side::Them, "Their team's health", data.their_curve.clone())
                .marked(Some(at)),
        );
        if let Some(line) = current.cloned() {
            if self.chosen == 2 && self.fix.is_none() {
                self.fix = Some(
                    cx.new(|cx| InputState::new(window, cx).placeholder("What the game said")),
                );
            }
            let field = (self.chosen == 2)
                .then(|| self.fix.as_ref().map(|f| Input::new(f).appearance(false)))
                .flatten();
            let left = checks.len() - self.check;
            let save_line = line.clone();
            let pick_line = line.clone();
            let expanding = self.chosen == 2;
            let mut card = CorrectionCard::new(
                "Is this what the game said?",
                EvidenceCrop::new(
                    if turn.turn == 0 {
                        "From your screen, at the start".to_string()
                    } else {
                        format!("From your screen, turn {}", turn.turn)
                    },
                    line.crop.clone(),
                )
                .placeholder(line.text.clone()),
                vec![
                    "Yes, keep it".into(),
                    "It wasn't there".into(),
                    "Something else".into(),
                ],
            )
            .read_as(line.text.clone())
            .status(self.feedback.clone())
            .chosen(expanding.then_some(2))
            .explain(if left > 1 {
                format!("This reading was unsure. {left} to check on this turn.")
            } else {
                "This reading was unsure. Last one on this turn.".to_string()
            })
            .on_choose({
                let this = cx.entity().downgrade();
                move |i, window, cx| {
                    this.update(cx, |this, cx| match i {
                        0 => {
                            this.chosen = 0;
                            this.act(
                                ReviewAction::Keep {
                                    index: pick_line.index,
                                },
                                window,
                                cx,
                            );
                        }
                        1 => {
                            this.chosen = 0;
                            this.act(
                                ReviewAction::Remove {
                                    index: pick_line.index,
                                },
                                window,
                                cx,
                            );
                        }
                        _ => {
                            this.chosen = 2;
                            cx.notify();
                        }
                    })
                    .ok();
                }
            })
            .on_skip({
                let this = cx.entity().downgrade();
                move |_, cx| {
                    this.update(cx, |this, cx| {
                        this.check += 1;
                        this.chosen = 0;
                        cx.notify();
                    })
                    .ok();
                }
            });
            if expanding {
                card = card.on_save({
                    let this = cx.entity().downgrade();
                    move |window, cx| {
                        this.update(cx, |this, cx| this.save_fix(&save_line, window, cx))
                            .ok();
                    }
                });
            }
            if let Some(field) = field {
                card = card.field(field);
            }
            them = them.child(card);
        } else if let Some(msg) = self.feedback.clone() {
            them = them.child(
                div()
                    .rounded(radius::PANEL)
                    .bg(color::OK_WASH)
                    .shadow(vec![glow::ring(color::OK_EDGE, 1.)])
                    .px(space::S8)
                    .py(space::S5)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(space::S4)
                    .child(
                        div()
                            .type_style(text::SECONDARY, text::STRONG, color::HP_OK)
                            .child(format!("{msg} · All readings checked on this turn")),
                    ),
            );
        }
        let them = them.child(snapshot(
            Side::Them,
            format!("Opponent {after}"),
            &turn.theirs,
            cx,
        ));

        div()
            .flex()
            .flex_1()
            .min_h_0()
            .gap(space::S10)
            .px(layout::EDGE)
            .pt(space::S10)
            .child(you)
            .child(spine)
            .child(them)
    }
}

fn review_info(data: &ReviewData) -> Div {
    let result = match data.result {
        BattleResult::Won => "Win against",
        BattleResult::Lost => "Loss to",
        BattleResult::Unfinished => "Unfinished against",
    };
    div()
        .flex()
        .items_baseline()
        .gap(space::S2)
        .child(result)
        .child(
            div()
                .flex()
                .items_baseline()
                .child(
                    div()
                        .type_style(text::LABEL, text::STRONG, color::TEXT)
                        .child(data.opponent.clone()),
                )
                .child(if data.doubles {
                    ", doubles"
                } else {
                    ", singles"
                }),
        )
}

impl Render for ReviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(data) = self.data.clone() else {
            return self.demo(cx);
        };
        let body = self.real(&data, window, cx);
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
                    .child(AppBar::new(Step::Review, review_info(&data)).back(Page::History))
                    .child(body),
            )
    }
}
