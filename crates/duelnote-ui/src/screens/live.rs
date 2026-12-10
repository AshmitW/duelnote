//! The live battle screen: you on the left, the spine in the middle, them on the right.
//! The arrangement follows the window width (see layout.md).

use gpui_kit::{prelude::FluentBuilder, *};

use crate::{
    assets::Icon,
    components::*,
    model::LivePanel,
    theme::{
        color,
        layout::{self, Breakpoint},
        space, text,
    },
};

/// Sections that can close in Narrow.
#[derive(Clone, Copy, Debug, Default)]
struct Open {
    log: bool,
    watch: bool,
    known: bool,
}

pub struct LiveView {
    /// Bumped to replay the arrival animations.
    epoch: u64,
    open: Open,
    /// The calc panel from a live battle; the demo is shown until one arrives.
    panel: Option<LivePanel>,
}

impl LiveView {
    pub fn new() -> Self {
        Self {
            epoch: 0,
            open: Open::default(),
            panel: None,
        }
    }

    pub fn set_panel(&mut self, panel: LivePanel, cx: &mut Context<Self>) {
        self.panel = Some(panel);
        cx.notify();
    }
}

impl Default for LiveView {
    fn default() -> Self {
        Self::new()
    }
}

const TURN: u32 = 7;
const SECONDS_LEFT: u32 = 17;
const TURN_LENGTH: u32 = 45;

fn you_card(epoch: u64, bp: Breakpoint) -> SideCard {
    SideCard::new(
        ("you-active", epoch),
        Side::You,
        "You",
        "Garchomp",
        HealthFigure::Exact {
            current: 142,
            max: 183,
        },
    )
    .previous(Some(1.))
    .dense(bp == Breakpoint::Narrow)
    .tags([
        Tag::new("Life Orb"),
        Tag::new("Attack −1").kind(TagKind::Down),
        Tag::new("Sandstorm, 3 turns"),
    ])
    .bench(vec![
        BenchMate::new("Pelipper", Some(64)),
        BenchMate::new("Archaludon", Some(100)),
        BenchMate::new("Sinistcha", Some(100)),
    ])
}

fn them_card(epoch: u64, bp: Breakpoint) -> SideCard {
    SideCard::new(
        ("them-active", epoch),
        Side::Them,
        "Opponent",
        "Incineroar",
        HealthFigure::Percent(48),
    )
    .previous(Some(0.62))
    .dense(bp == Breakpoint::Narrow)
    .tags([
        Tag::new("Intimidate"),
        Tag::new("Sitrus Berry?").kind(TagKind::Maybe),
    ])
    .bench(vec![
        BenchMate::new("Rillaboom", None).fainted(),
        BenchMate::new("Dragapult", Some(31)),
        BenchMate::unseen(),
    ])
}

fn options(epoch: u64, bp: Breakpoint, panel: Option<&LivePanel>) -> Div {
    let row = bp == Breakpoint::Narrow;
    if let Some(panel) = panel {
        return live_options(epoch, row, panel);
    }
    let cards = [
        OptionCard::new(("opt-eq", epoch), "Earthquake")
            .kind(Some("Ground"), "")
            .range(Some(Range::new(0.46, 0.55)), Some(0.48))
            .verdict("Knocks out 81% of the time")
            .best(true),
        OptionCard::new("opt-rs", "Rock Slide")
            .kind(Some("Rock"), "may flinch")
            .range(Some(Range::new(0.31, 0.37)), Some(0.48))
            .verdict("Two hits to finish"),
        OptionCard::new("opt-dc", "Dragon Claw")
            .kind(Some("Dragon"), "")
            .range(Some(Range::new(0.24, 0.29)), Some(0.48))
            .verdict("Two hits, three after Sitrus"),
        OptionCard::new("opt-pr", "Protect")
            .kind(None, "Status")
            .verdict("Blocks their move")
            .idle(true),
    ]
    .map(|c| c.row(row));
    if row {
        return div().flex().flex_col().gap(space::S3).children(cards);
    }
    div()
        .flex()
        .flex_col()
        .gap(space::S6)
        .child(
            SectionLabel::new("Your options")
                .icon(Icon::Options)
                .note("against Incineroar"),
        )
        .child(div().grid().grid_cols(2).gap(space::S6).children(cards))
}

fn watch_label() -> SectionLabel {
    SectionLabel::new("Watch for")
        .icon(Icon::Threat)
        .note("you can take two more hits")
        .side(Side::Them)
}

/// Option cards from a live battle's calc panel.
fn live_options(epoch: u64, row: bool, panel: &LivePanel) -> Div {
    let cards: Vec<OptionCard> = panel
        .options
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let card = OptionCard::new(("opt-live", epoch * 8 + i as u64), o.name.clone())
                .kind(None, "")
                .verdict(o.verdict.clone())
                .best(o.best)
                .idle(o.idle)
                .row(row);
            match o.targets.as_slice() {
                [one] => card.range((!o.idle).then(|| Range::new(one.low, one.high)), one.health),
                many => card.targets(
                    many.iter()
                        .map(|t| TargetRange {
                            target: t.target.clone().into(),
                            range: Some(Range::new(t.low, t.high)),
                            knocks_out: t.knocks_out,
                        })
                        .collect(),
                ),
            }
        })
        .collect();
    let mut targets: Vec<&str> = panel
        .options
        .iter()
        .flat_map(|o| o.targets.iter().map(|t| t.target.as_str()))
        .collect();
    targets.dedup();
    let label = SectionLabel::new("Your options")
        .icon(Icon::Options)
        .note(format!("against {}", targets.join(" and ")));
    let grid = if row {
        div().flex().flex_col().gap(space::S3).children(cards)
    } else {
        div().grid().grid_cols(2).gap(space::S6).children(cards)
    };
    div()
        .flex()
        .flex_col()
        .gap(space::S6)
        .child(label)
        .child(grid)
}

fn threats(panel: Option<&LivePanel>) -> Div {
    if let Some(panel) = panel {
        return div()
            .flex()
            .flex_col()
            .gap(space::S4)
            .children(panel.threats.iter().map(|t| {
                let note = if t.seen {
                    "Seen this battle".to_string()
                } else {
                    format!("Not seen yet, in {:.0}% of sets", t.chance * 100.)
                };
                ThreatCard::new(t.name.clone(), Some(Range::new(t.low, t.high)))
                    .kind(None, &note)
                    .unseen(!t.seen)
            }));
    }
    div()
        .flex()
        .flex_col()
        .gap(space::S4)
        .child(
            ThreatCard::new("Flare Blitz", Some(Range::new(0.27, 0.33)))
                .kind(Some("Fire"), "Seen on turn 3"),
        )
        .child(
            ThreatCard::new("Knock Off", Some(Range::new(0.22, 0.27)))
                .kind(
                    Some("Dark"),
                    "Not seen yet, in 88% of sets. Takes your Life Orb",
                )
                .unseen(true),
        )
}

fn known() -> SoFarPanel {
    SoFarPanel::new(
        "Incineroar so far",
        vec![
            Known::seen("Intimidate"),
            Known::likely("Sitrus Berry", 61),
            Known::likely("Leftovers", 24),
            Known::likely("Bulky spread", 70),
        ],
    )
}

/// The demo log, newest first; `newest_turns` keeps only that many turns.
fn log_items(newest_turns: Option<usize>) -> Vec<SpineItem> {
    let ev =
        |side, parts: &[(&str, bool)]| SpineItem::Event(SpineEvent::new(side, Rich::parts(parts)));
    let newest = |side, parts: &[(&str, bool)]| {
        SpineItem::Event(SpineEvent::new(side, Rich::parts(parts)).newest())
    };
    let all = vec![
        SpineItem::Turn("Turn 7".into()),
        newest(
            Some(Side::Them),
            &[("Flare Blitz. Garchomp lost ", false), ("22%", true)],
        ),
        newest(
            Some(Side::You),
            &[("Rough Skin hurt Incineroar ", false), ("8%", true)],
        ),
        SpineItem::Turn("Turn 6".into()),
        ev(
            Some(Side::You),
            &[("Earthquake. Incineroar lost ", false), ("44%", true)],
        ),
        SpineItem::Event(
            SpineEvent::new(Some(Side::Them), Rich::plain("Fake Out? Check later")).check(),
        ),
        ev(None, &[("The sandstorm rages", false)]),
        SpineItem::Turn("Turn 5".into()),
        ev(
            Some(Side::You),
            &[("Rock Slide. Rillaboom lost ", false), ("41%", true)],
        ),
        ev(Some(Side::Them), &[("Rillaboom fainted", false)]),
        SpineItem::Turn("Turn 4".into()),
        ev(Some(Side::You), &[("Garchomp came in for Pelipper", false)]),
    ];
    let Some(n) = newest_turns else { return all };
    let mut turns = 0;
    all.into_iter()
        .take_while(|i| {
            if matches!(i, SpineItem::Turn(_)) {
                turns += 1;
            }
            turns <= n
        })
        .collect()
}

fn dial_block() -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(space::S3)
        .flex_none()
        .child(TurnDial::turn(TURN, SECONDS_LEFT, TURN_LENGTH))
        .child(Clocks::new("4:12", "3:58"))
}

fn match_info() -> Div {
    div()
        .flex()
        .items_baseline()
        .gap(space::S2)
        .child("Singles against")
        .child(
            div()
                .type_style(text::LABEL, text::STRONG, color::TEXT)
                .child("Mira"),
        )
}

fn column() -> Div {
    div().flex_1().min_w_0().flex().flex_col().gap(space::S9)
}

impl LiveView {
    fn standard(&self, bp: Breakpoint) -> AnyElement {
        let e = self.epoch;
        let (side_max, spine_w) = if bp == Breakpoint::Wide {
            (Some(layout::SIDE_MAX), layout::SPINE_MAX)
        } else {
            (None, space::SPINE_WIDTH)
        };
        let side = |id: &'static str, content: Div| {
            column()
                .id(id)
                .overflow_y_scroll()
                .pb(space::S8)
                .when_some(side_max, |el, m| el.max_w(m))
                .child(content.flex().flex_col().gap(space::S9))
        };
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .justify_center()
            .gap(space::S10)
            .px(layout::EDGE)
            .pt(space::S10)
            .child(side(
                "you-col",
                div()
                    .child(you_card(e, bp))
                    .child(options(e, bp, self.panel.as_ref())),
            ))
            .child(
                div()
                    .w(spine_w)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(space::S3)
                    .child(dial_block())
                    .child(Spine::new(("spine", e), log_items(None))),
            )
            .child(side(
                "them-col",
                div()
                    .child(them_card(e, bp))
                    .child(watch_label())
                    .child(threats(self.panel.as_ref()))
                    .child(known()),
            ))
            .into_any_element()
    }

    fn compact(&self, bp: Breakpoint) -> AnyElement {
        let e = self.epoch;
        div()
            .id("compact")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(layout::EDGE)
            .pt(space::S10)
            .pb(space::S10)
            .flex()
            .flex_col()
            .gap(space::S9)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::S6)
                    .child(column().child(you_card(e, bp)))
                    .child(dial_block())
                    .child(column().child(them_card(e, bp))),
            )
            .child(
                div()
                    .flex()
                    .gap(space::S9)
                    .child(column().child(options(e, bp, self.panel.as_ref())))
                    .child(
                        column()
                            .child(watch_label())
                            .child(threats(self.panel.as_ref()))
                            .child(known()),
                    ),
            )
            .child(
                Spine::new(("spine", e), log_items(None))
                    .fill(false)
                    .fade(false),
            )
            .into_any_element()
    }

    fn narrow(&self, bp: Breakpoint, cx: &mut Context<Self>) -> AnyElement {
        let e = self.epoch;
        let open = self.open;
        let toggle = |f: fn(&mut Open)| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                f(&mut this.open);
                cx.notify();
            })
        };
        let log_toggle = toggle(|o| o.log = !o.log);
        let watch_toggle = toggle(|o| o.watch = !o.watch);
        let known_toggle = toggle(|o| o.known = !o.known);
        let log = Spine::new(
            ("spine", e),
            log_items(if open.log { None } else { Some(2) }),
        )
        .fill(false)
        .fade(!open.log);
        div()
            .id("narrow")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(layout::EDGE_NARROW)
            .pt(space::S8)
            .pb(space::S10)
            .flex()
            .flex_col()
            .gap(space::S5)
            .child(them_card(e, bp))
            .child(you_card(e, bp))
            .child(InlineTimer::new(TURN, SECONDS_LEFT))
            .child(options(e, bp, self.panel.as_ref()))
            .child(div().mt(space::S4).child(log))
            .child(
                div().flex().justify_center().child(
                    Button::new("log-all", if open.log { "Show less" } else { "Show all" })
                        .compact()
                        .on_click(log_toggle),
                ),
            )
            .child(
                Disclosure::new("watch", "Watch for", open.watch)
                    .icon(Icon::Threat)
                    .on_toggle(watch_toggle),
            )
            .when(open.watch, |el| el.child(threats(self.panel.as_ref())))
            .child(
                Disclosure::new("known", "Incineroar so far", open.known)
                    .icon(Icon::Known)
                    .on_toggle(known_toggle),
            )
            .when(open.known, |el| el.child(known()))
            .into_any_element()
    }
}

impl Render for LiveView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bp = Breakpoint::for_width(window.viewport_size().width);
        let body = match bp {
            Breakpoint::Narrow => self.narrow(bp, cx),
            Breakpoint::Compact => self.compact(bp),
            Breakpoint::Standard | Breakpoint::Wide => self.standard(bp),
        };
        let bar = AppBar::new(Step::Battle, match_info()).narrow(bp == Breakpoint::Narrow);
        backdrop()
            .id("live")
            .font_family(crate::theme::FONT_FAMILY)
            .text_color(color::TEXT)
            .text_size(text::BODY)
            .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                if ev.click_count() == 3 {
                    this.epoch += 1;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .child(bar)
                    .child(body),
            )
    }
}
