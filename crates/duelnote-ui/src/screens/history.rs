//! History: past battles on the spine, newest first, with filters and export.

use std::rc::Rc;

use gpui_kit::{
    component::input::{Input, InputEvent, InputState},
    *,
};

use gpui_component::scroll::ScrollableElement;

use crate::{
    components::*,
    model::{BattleResult, HistoryEntry},
    theme::{color, layout, layout::Breakpoint, radius, space, text},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    /// 0 all, 1 singles, 2 doubles.
    pub format: usize,
    /// 0 any, 1 won, 2 lost.
    pub result: usize,
    /// 0 today, 1 the last 30 days, 2 all time.
    pub time: usize,
}

impl Filters {
    pub fn matches(&self, e: &HistoryEntry, search: &str) -> bool {
        let format = match self.format {
            1 => !e.doubles,
            2 => e.doubles,
            _ => true,
        };
        let result = match self.result {
            1 => e.result == BattleResult::Won,
            2 => e.result == BattleResult::Lost,
            _ => true,
        };
        let time = match self.time {
            0 => e.age_days == 0,
            1 => e.age_days < 30,
            _ => true,
        };
        let search = search.trim().to_lowercase();
        let found = search.is_empty()
            || e.opponent.to_lowercase().contains(&search)
            || e.yours
                .iter()
                .chain(&e.theirs)
                .any(|n| n.to_lowercase().contains(&search));
        format && result && time && found
    }
}

type Open = Rc<dyn Fn(i64, &mut Window, &mut App)>;

pub struct HistoryView {
    entries: Vec<HistoryEntry>,
    filters: Filters,
    search: Entity<InputState>,
    selected: Option<i64>,
    on_open: Option<Open>,
    on_practice: Option<Open>,
    _subscription: Subscription,
}

impl HistoryView {
    pub fn new(entries: Vec<HistoryEntry>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Opponent or species"));
        let _subscription = cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            entries,
            filters: Filters {
                time: 1,
                ..Filters::default()
            },
            search,
            selected: None,
            on_open: None,
            on_practice: None,
            _subscription,
        }
    }

    pub fn set_entries(&mut self, entries: Vec<HistoryEntry>, cx: &mut Context<Self>) {
        self.entries = entries;
        cx.notify();
    }

    pub fn select(&mut self, id: Option<i64>, cx: &mut Context<Self>) {
        self.selected = id;
        cx.notify();
    }

    /// Called with a battle's id when the user opens its review.
    pub fn on_practice(&mut self, f: impl Fn(i64, &mut Window, &mut App) + 'static) {
        self.on_practice = Some(Rc::new(f));
    }

    pub fn on_open(&mut self, f: impl Fn(i64, &mut Window, &mut App) + 'static) {
        self.on_open = Some(Rc::new(f));
    }

    fn filter_row(&self, cx: &mut Context<Self>) -> Div {
        let shown: Vec<_> = self.visible(cx);
        let won = shown
            .iter()
            .filter(|e| e.result == BattleResult::Won)
            .count();
        let pick = |set: fn(&mut Filters, usize)| {
            cx.listener(move |this: &mut Self, i: &usize, _, cx| {
                set(&mut this.filters, *i);
                cx.notify();
            })
        };
        let format = pick(|f, i| f.format = i);
        let result = pick(|f, i| f.result = i);
        let time = pick(|f, i| f.time = i);
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space::S4)
            .child(
                Segmented::new(
                    "format",
                    &["All", "Singles", "Doubles"],
                    self.filters.format,
                )
                .on_select(move |i, w, cx| format(&i, w, cx)),
            )
            .child(
                Segmented::new(
                    "result",
                    &["Any result", "Won", "Lost"],
                    self.filters.result,
                )
                .on_select(move |i, w, cx| result(&i, w, cx)),
            )
            .child(
                Segmented::new("time", &["Today", "30 days", "All time"], self.filters.time)
                    .on_select(move |i, w, cx| time(&i, w, cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .max_w(px(300.))
                    .h(px(34.))
                    .px(space::S5)
                    .flex()
                    .items_center()
                    .rounded(radius::PILL)
                    .bg(color::VEIL)
                    .text_size(text::SECONDARY)
                    .child(Input::new(&self.search).appearance(false).cleanable(true)),
            )
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_baseline()
                    .gap(space::S1)
                    .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                    .child(count(shown.len()))
                    .child(if shown.len() == 1 {
                        "battle,"
                    } else {
                        "battles,"
                    })
                    .child(count(won))
                    .child("won"),
            )
    }

    fn visible(&self, cx: &App) -> Vec<HistoryEntry> {
        let search = self.search.read(cx).value();
        self.entries
            .iter()
            .filter(|e| self.filters.matches(e, &search))
            .cloned()
            .collect()
    }

    fn actions(&self, entry: &HistoryEntry) -> Div {
        let id = entry.id;
        let open = self.on_open.clone();
        let practice = self.on_practice.clone();
        let log = entry.showdown_log.clone();
        let summary = entry.summary.clone();
        let html = entry.html_replay.clone();
        let file_name = entry.file_name.clone();
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::S2)
            .mb(space::S5)
            .child(
                Button::new("open-review", "Open review")
                    .primary()
                    .compact()
                    .on_click(move |_, window, cx| {
                        if let Some(f) = &open {
                            f(id, window, cx);
                        }
                    }),
            )
            .child(
                Button::new("practice", "Practice turns")
                    .compact()
                    .on_click(move |_, window, cx| {
                        if let Some(f) = &practice {
                            f(id, window, cx);
                        }
                    }),
            )
            .child(
                Button::new("copy-log", "Copy Showdown log")
                    .compact()
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(log.clone()))
                    }),
            )
            .child(
                Button::new("copy-summary", "Copy summary")
                    .compact()
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(summary.clone()))
                    }),
            )
            .child(
                Button::new("save-html", "Save HTML replay")
                    .compact()
                    .on_click(move |_, _, cx| save_html(&html, &file_name, cx)),
            )
    }

    fn list(&self, bp: Breakpoint, cx: &mut Context<Self>) -> Div {
        let stacked = bp <= Breakpoint::Compact;
        let spine = if bp == Breakpoint::Wide {
            layout::SPINE_MAX
        } else {
            space::SPINE_WIDTH
        };
        let shown = self.visible(cx);
        let mut list = div().relative().flex().flex_col();
        if !stacked && !shown.is_empty() {
            list = list.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(0.5))
                    .ml(px(-1.))
                    .w(px(2.))
                    .rounded(px(1.))
                    .bg(color::HAIR),
            );
        }
        if !stacked {
            list = list.child(
                div()
                    .flex()
                    .pb(space::S3)
                    .child(div().flex_1().child(SectionLabel::new("You brought")))
                    .child(div().w(spine))
                    .child(
                        div()
                            .flex_1()
                            .child(SectionLabel::new("They brought").side(Side::Them)),
                    ),
            );
        }
        if shown.is_empty() {
            let message = if self.entries.is_empty() {
                "No battles yet. Battles you play while Duelnote is watching show up here."
            } else {
                "No battles match these filters."
            };
            return list.child(
                div()
                    .pt(space::S12)
                    .flex()
                    .justify_center()
                    .type_style(text::SECONDARY, text::REGULAR, color::SOFT)
                    .child(message),
            );
        }
        let mut day = None;
        for entry in shown {
            if day.as_ref() != Some(&entry.day) {
                day = Some(entry.day.clone());
                list = list.child(day_pill(entry.day.clone()));
            }
            let id = entry.id;
            let selected = self.selected == Some(id);
            let actions = selected.then(|| self.actions(&entry));
            let toggle = cx.listener(move |this, _: &(), _, cx| {
                this.selected = if this.selected == Some(id) {
                    None
                } else {
                    Some(id)
                };
                cx.notify();
            });
            list = list
                .child(
                    HistoryRow::new(entry, spine)
                        .selected(selected)
                        .stacked(stacked)
                        .on_click(move |window, cx| toggle(&(), window, cx)),
                )
                .children(actions);
        }
        list
    }
}

/// Asks where to save the replay page, then writes it.
fn save_html(html: &str, file_name: &str, cx: &mut App) {
    let dir = std::env::home_dir().unwrap_or_else(|| ".".into());
    let chosen = cx.prompt_for_new_path(&dir, Some(file_name));
    let html = html.to_string();
    cx.spawn(async move |_| {
        if let Ok(Ok(Some(path))) = chosen.await
            && let Err(e) = std::fs::write(&path, html)
        {
            eprintln!("couldn't save {}: {e}", path.display());
        }
    })
    .detach();
}

fn count(n: usize) -> Div {
    div()
        .type_style(text::LABEL, text::STRONG, color::TEXT)
        .child(n.to_string())
}

impl Render for HistoryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bp = Breakpoint::for_width(window.viewport_size().width);
        let edge = if bp == Breakpoint::Narrow {
            layout::EDGE_NARROW
        } else {
            layout::EDGE
        };
        let filters = self.filter_row(cx);
        let list = self.list(bp, cx);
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
                    .child(
                        AppBar::new(Step::Review, div())
                            .page(Page::History)
                            .narrow(bp == Breakpoint::Narrow),
                    )
                    .child(div().px(edge).pt(space::S9).child(filters))
                    .child(
                        div()
                            .id("history-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .px(edge)
                            .pt(space::S7)
                            .pb(space::S10)
                            .child(list),
                    ),
            )
    }
}

/// Sample battles for the demo and screenshots, with made-up names.
pub fn demo_entries() -> Vec<HistoryEntry> {
    let e = |id,
             result,
             doubles,
             turns,
             time: &str,
             day: &str,
             age,
             yours: &[&str],
             opp: &str,
             theirs: &[&str],
             note: Option<&str>,
             to_check| HistoryEntry {
        id,
        result,
        doubles,
        turns,
        time: time.into(),
        day: day.into(),
        age_days: age,
        yours: yours.iter().map(|s| s.to_string()).collect(),
        opponent: opp.into(),
        theirs: theirs.iter().map(|s| s.to_string()).collect(),
        note: note.map(Into::into),
        to_check,
        showdown_log: String::new(),
        summary: String::new(),
        html_replay: String::new(),
        file_name: format!("duelnote-{id}.html"),
    };
    use BattleResult::*;
    vec![
        e(
            5,
            Won,
            true,
            7,
            "21:42",
            "Today",
            0,
            &["Pawmot", "Maushold", "Latias", "Garchomp"],
            "Rin",
            &["Incineroar", "Raichu", "Corviknight", "Venusaur"],
            None,
            2,
        ),
        e(
            4,
            Lost,
            true,
            2,
            "20:58",
            "Today",
            0,
            &["Garchomp", "Greninja", "Pawmot"],
            "Noel",
            &["Latios", "Armarouge"],
            Some("Ran out of time"),
            0,
        ),
        e(
            3,
            Lost,
            false,
            8,
            "18:10",
            "Yesterday",
            1,
            &["Metagross", "Annihilape", "Pawmot"],
            "みなと",
            &["Regidrago", "Tatsugiri", "Basculegion"],
            None,
            0,
        ),
        e(
            2,
            Won,
            false,
            5,
            "17:31",
            "Yesterday",
            1,
            &["Latias", "Dragapult", "Mimikyu"],
            "Teo",
            &["Aggron", "Basculegion"],
            None,
            0,
        ),
        e(
            1,
            Unfinished,
            true,
            3,
            "16:05",
            "Yesterday",
            1,
            &["Kingambit", "Maushold", "Sinistcha", "Pelipper"],
            "Kaito",
            &["Indeedee", "Armarouge", "Dondozo", "Tatsugiri"],
            None,
            5,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::{Filters, demo_entries};

    #[test]
    fn filters_narrow_the_list() {
        let all = demo_entries();
        let count = |f: Filters, s: &str| all.iter().filter(|e| f.matches(e, s)).count();
        let every = Filters {
            time: 2,
            ..Filters::default()
        };
        assert_eq!(count(every, ""), 5);
        assert_eq!(count(Filters { format: 1, ..every }, ""), 2);
        assert_eq!(count(Filters { result: 1, ..every }, ""), 2);
        assert_eq!(count(Filters { time: 0, ..every }, ""), 2);
        assert_eq!(count(every, "basculeg"), 2);
        assert_eq!(count(every, "KAITO"), 1);
        assert_eq!(count(Filters { result: 2, ..every }, "pawmot"), 2);
    }
}
