//! Visual Team Builder (Option C: form-scoped left card + steady Loadout right
//! card), two-way Showdown paste mode, Compare spreads mode and the 18×18 Type
//! chart modal.

use std::rc::Rc;

use gpui_component::scroll::ScrollableElement;
use gpui_kit::{
    component::input::{Input, InputEvent, InputState, Textarea, TextareaState},
    prelude::FluentBuilder,
    *,
};

use crate::{
    components::*,
    model::{
        Backend, BuilderCatalog, BuilderMember, DexSpeciesInfo, NATURES, PasteCheck,
        PopularSpreadInfo, STAT_LABELS, STAT_LONG_LABELS, SampleSetInfo, SpeciesBuilderExtras,
        champions_stats, dex_id, nature_mods,
    },
    theme::{color, glow, layout, layout::Breakpoint, radius, space, text},
};

const SP_MAX: u16 = 32;
const SP_TOTAL_MAX: u16 = 66;
/// Bar scale maximum at Level 50 (covers high stats like Palafin-Hero 233 & Mega Z 223).
const STAT_BAR_MAX: f32 = 250.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuilderMode {
    Visual,
    Paste,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Popover {
    Species,
    Nature { for_compare: bool },
    Item,
    Move(usize),
    SmogonSets,
    PasteSet,
}

#[derive(Clone, Debug)]
struct CompareState {
    nature: String,
    sps: [u16; 6],
}

type SaveCallback = Rc<dyn Fn(Option<i64>, String, bool, String, &mut Window, &mut App)>;
type CancelCallback = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct TeamBuilderView {
    backend: Rc<dyn Backend>,
    catalog: Rc<BuilderCatalog>,
    /// Saved team id being edited, or `None` for a new team.
    id: Option<i64>,
    name: Entity<InputState>,
    doubles: bool,
    mode: BuilderMode,
    members: Vec<BuilderMember>,
    slot: usize,
    nickname: Entity<InputState>,
    /// Active form tab on the left card (`None` = base form).
    active_form: Option<String>,
    matchups_attack: bool,
    compare: Option<CompareState>,
    popover: Option<Popover>,
    popover_search: Entity<InputState>,
    typechart_open: bool,
    typechart_highlight: bool,
    paste: Entity<TextareaState>,
    paste_check: Option<PasteCheck>,
    mon_paste: Entity<TextareaState>,
    mon_paste_check: Option<Result<BuilderMember, String>>,
    extras_cache: Option<(String, bool, SpeciesBuilderExtras)>,
    error: Option<String>,
    on_save: Option<SaveCallback>,
    on_cancel: Option<CancelCallback>,
    _subs: Vec<Subscription>,
}

impl TeamBuilderView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        backend: Rc<dyn Backend>,
        id: Option<i64>,
        initial_name: String,
        doubles: bool,
        initial_paste: String,
        start_mode: BuilderMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let catalog = backend.builder_catalog();
        let name = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("Team name (optional)");
            s.set_value(initial_name, window, cx);
            s
        });
        let mut members = if initial_paste.trim().is_empty() {
            Vec::new()
        } else {
            backend
                .parse_builder_team(&initial_paste)
                .unwrap_or_default()
        };
        if members.is_empty() && start_mode == BuilderMode::Visual {
            members.push(default_member(&catalog));
        }
        let first_nick = members
            .first()
            .and_then(|m| m.nickname.clone())
            .unwrap_or_default();
        let nickname = cx.new(|cx| {
            let mut s = InputState::new(window, cx).placeholder("Optional");
            s.set_value(first_nick, window, cx);
            s
        });
        let popover_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search…"));
        let paste_text = if !initial_paste.trim().is_empty() {
            initial_paste
        } else if !members.is_empty() {
            backend.format_builder_team(&members)
        } else {
            String::new()
        };
        let paste_check = (!paste_text.trim().is_empty()).then(|| backend.check_paste(&paste_text));
        let paste = cx.new(|cx| {
            let mut s = TextareaState::new(window, cx).placeholder(
                "Paste a Showdown export here, or switch to Visual to build interactively.",
            );
            s.set_value(paste_text, window, cx);
            s
        });
        let mon_paste = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder(
                "Garchomp (F) @ Garchompite Z\nAbility: Rough Skin\nSPs: 2 HP / 32 Atk / 32 Spe\nJolly Nature\n- Earthquake\n- Scale Shot\n- Swords Dance\n- Protect",
            )
        });

        let sub_nick = cx.subscribe(&nickname, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let v = state.read(cx).value().trim().to_string();
                if let Some(m) = this.members.get_mut(this.slot) {
                    m.nickname = (!v.is_empty()).then_some(v);
                }
                cx.notify();
            }
        });
        let sub_pop = cx.subscribe(&popover_search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let sub_paste = cx.subscribe(&paste, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = state.read(cx).value().to_string();
                this.paste_check =
                    (!text.trim().is_empty()).then(|| this.backend.check_paste(&text));
                if let Ok(parsed) = this.backend.parse_builder_team(&text) {
                    this.members = parsed;
                    if this.slot >= this.members.len() {
                        this.slot = this.members.len().saturating_sub(1);
                    }
                    this.error = None;
                }
                cx.notify();
            }
        });
        let sub_mon_paste = cx.subscribe(&mon_paste, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = state.read(cx).value().to_string();
                this.mon_paste_check = this.validate_mon_paste(&text);
                cx.notify();
            }
        });

        let active_form = members
            .first()
            .and_then(|m| equipped_mega_form(&catalog, m));

        Self {
            backend,
            catalog,
            id,
            name,
            doubles,
            mode: start_mode,
            members,
            slot: 0,
            nickname,
            active_form,
            matchups_attack: false,
            compare: None,
            popover: None,
            popover_search,
            typechart_open: false,
            typechart_highlight: true,
            paste,
            paste_check,
            mon_paste,
            mon_paste_check: None,
            extras_cache: None,
            error: None,
            on_save: None,
            on_cancel: None,
            _subs: vec![sub_nick, sub_pop, sub_paste, sub_mon_paste],
        }
    }

    pub fn on_save(
        &mut self,
        f: impl Fn(Option<i64>, String, bool, String, &mut Window, &mut App) + 'static,
    ) {
        self.on_save = Some(Rc::new(f));
    }

    pub fn on_cancel(&mut self, f: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_cancel = Some(Rc::new(f));
    }

    pub fn set_error(&mut self, err: String, cx: &mut Context<Self>) {
        self.error = Some(err);
        cx.notify();
    }

    /// Demo helpers for deterministic DP-5 verification shots.
    pub fn preview_form_for_demo(&mut self, form: Option<&str>, cx: &mut Context<Self>) {
        self.active_form = form.map(ToString::to_string);
        cx.notify();
    }

    pub fn open_compare_for_demo(&mut self, cx: &mut Context<Self>) {
        self.compare = Some(CompareState {
            nature: "Adamant".into(),
            sps: [32, 32, 0, 0, 0, 2],
        });
        cx.notify();
    }

    pub fn open_typechart_for_demo(&mut self, cx: &mut Context<Self>) {
        self.typechart_open = true;
        self.typechart_highlight = true;
        cx.notify();
    }

    pub fn open_paste_set_for_demo(
        &mut self,
        sample: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.popover = Some(Popover::PasteSet);
        let text = sample.to_string();
        self.mon_paste_check = self.validate_mon_paste(&text);
        self.mon_paste
            .update(cx, |s, cx| s.set_value(text, window, cx));
        cx.notify();
    }

    fn validate_mon_paste(&self, text: &str) -> Option<Result<BuilderMember, String>> {
        if text.trim().is_empty() {
            return None;
        }
        let parsed = self.backend.parse_builder_team(text);
        let learnset = parsed
            .as_ref()
            .ok()
            .and_then(|v| v.first())
            .map(|m| {
                let canonical_sp = self
                    .catalog
                    .species(&m.species)
                    .map(|s| {
                        if s.battle_only {
                            self.catalog
                                .species
                                .iter()
                                .find(|b| {
                                    !b.battle_only
                                        && b.battle_forms
                                            .iter()
                                            .any(|f| f.eq_ignore_ascii_case(&s.name))
                                })
                                .map(|b| b.name.as_str())
                                .unwrap_or(s.name.as_str())
                        } else {
                            s.name.as_str()
                        }
                    })
                    .unwrap_or(m.species.as_str());
                self.backend
                    .species_extras(canonical_sp, self.doubles)
                    .learnset
            })
            .unwrap_or_default();
        Some(validate_single_member(parsed, &self.catalog, &learnset))
    }

    fn apply_mon_paste(
        &mut self,
        member: BuilderMember,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let nick = member.nickname.clone().unwrap_or_default();
        if let Some(slot) = self.members.get_mut(self.slot) {
            *slot = member;
        } else {
            self.members.push(member);
            self.slot = self.members.len() - 1;
        }
        self.nickname
            .update(cx, |s, cx| s.set_value(nick, window, cx));
        self.active_form = self
            .members
            .get(self.slot)
            .and_then(|m| equipped_mega_form(&self.catalog, m));
        self.compare = None;
        self.extras_cache = None;
        self.popover = None;
        self.mon_paste_check = None;
        cx.notify();
    }

    fn extras(&mut self) -> SpeciesBuilderExtras {
        let species = self
            .members
            .get(self.slot)
            .map(|m| m.species.clone())
            .unwrap_or_default();
        if let Some((ref sp, d, ref cached)) = self.extras_cache
            && sp == &species
            && d == self.doubles
        {
            return cached.clone();
        }
        let fetched = self.backend.species_extras(&species, self.doubles);
        self.extras_cache = Some((species, self.doubles, fetched.clone()));
        fetched
    }

    fn select_slot(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.members.len() {
            return;
        }
        self.slot = index;
        self.popover = None;
        self.compare = None;
        self.matchups_attack = false;
        let nick = self.members[index].nickname.clone().unwrap_or_default();
        self.nickname
            .update(cx, |s, cx| s.set_value(nick, window, cx));
        self.active_form = equipped_mega_form(&self.catalog, &self.members[index]);
        cx.notify();
    }

    fn add_member(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.members.len() >= 6 {
            return;
        }
        let next = next_unused_member(&self.catalog, &self.members);
        self.members.push(next);
        let idx = self.members.len() - 1;
        self.select_slot(idx, window, cx);
        self.open_popover(Popover::Species, "Search Champions species…", window, cx);
    }

    fn remove_active_member(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.members.len() <= 1 {
            return;
        }
        self.members.remove(self.slot);
        let idx = self.slot.min(self.members.len() - 1);
        self.select_slot(idx, window, cx);
    }

    fn set_species(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let ability = self
            .catalog
            .species(&name)
            .and_then(|s| s.abilities.first().map(|(a, _)| a.clone()));
        if let Some(m) = self.members.get_mut(self.slot) {
            m.species = name;
            m.ability = ability;
            m.item = None;
            m.moves.clear();
            m.sps = [0; 6];
            m.nature = Some("Jolly".into());
        }
        self.active_form = None;
        self.compare = None;
        self.popover = None;
        self.extras_cache = None;
        self.nickname
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        cx.notify();
    }

    fn set_item(&mut self, item: Option<String>, cx: &mut Context<Self>) {
        if let Some(m) = self.members.get_mut(self.slot) {
            m.item = item.clone();
            if let Some(ref it) = item
                && let Some(mega) = self.catalog.mega_form_for_item(&m.species, it)
            {
                self.active_form = Some(mega.name.clone());
            }
        }
        self.popover = None;
        cx.notify();
    }

    fn set_move(&mut self, move_slot: usize, move_name: Option<String>, cx: &mut Context<Self>) {
        if let Some(m) = self.members.get_mut(self.slot) {
            while m.moves.len() <= move_slot {
                m.moves.push(String::new());
            }
            match move_name {
                Some(name) => m.moves[move_slot] = name,
                None => m.moves[move_slot].clear(),
            }
            while m.moves.last().is_some_and(|s| s.is_empty()) {
                m.moves.pop();
            }
        }
        self.popover = None;
        cx.notify();
    }

    fn apply_sample_set(&mut self, set: &SampleSetInfo, cx: &mut Context<Self>) {
        if let Some(m) = self.members.get_mut(self.slot) {
            m.ability = set.ability.clone().or(m.ability.clone());
            m.item = set.item.clone();
            m.nature = set.nature.clone();
            m.sps = set.sps;
            m.moves = set.moves.clone();
            self.active_form = equipped_mega_form(&self.catalog, m);
        }
        self.compare = None;
        self.popover = None;
        cx.notify();
    }

    fn open_popover(
        &mut self,
        which: Popover,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.popover == Some(which) {
            self.popover = None;
            cx.notify();
            return;
        }
        self.popover = Some(which);
        if which == Popover::PasteSet {
            self.mon_paste_check = None;
            self.mon_paste.update(cx, |s, cx| {
                s.set_value(String::new(), window, cx);
                s.focus(window, cx);
            });
        } else {
            self.popover_search.update(cx, |s, cx| {
                s.set_placeholder(placeholder, window, cx);
                s.set_value(String::new(), window, cx);
                s.focus(window, cx);
            });
        }
        cx.notify();
    }

    fn switch_mode(&mut self, mode: BuilderMode, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.popover = None;
        match mode {
            BuilderMode::Paste => {
                let text = self.backend.format_builder_team(&self.members);
                self.paste_check =
                    (!text.trim().is_empty()).then(|| self.backend.check_paste(&text));
                self.paste.update(cx, |s, cx| s.set_value(text, window, cx));
                self.mode = BuilderMode::Paste;
            }
            BuilderMode::Visual => {
                let text = self.paste.read(cx).value().to_string();
                if !text.trim().is_empty()
                    && let Ok(parsed) = self.backend.parse_builder_team(&text)
                {
                    self.members = parsed;
                    if self.slot >= self.members.len() {
                        self.slot = self.members.len().saturating_sub(1);
                    }
                    self.select_slot(self.slot, window, cx);
                } else if self.members.is_empty() {
                    self.members.push(default_member(&self.catalog));
                    self.select_slot(0, window, cx);
                }
                self.mode = BuilderMode::Visual;
            }
        }
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        let paste = match self.mode {
            BuilderMode::Visual => self.backend.format_builder_team(&self.members),
            BuilderMode::Paste => self.paste.read(cx).value().to_string(),
        };
        if let Err(err) = self.backend.check_paste(&paste) {
            self.error = Some(err);
            cx.notify();
            return;
        }
        self.error = None;
        if let Some(cb) = self.on_save.clone() {
            cb(self.id, name, self.doubles, paste, window, cx);
        }
    }

    fn adjust_sp(&mut self, stat: usize, delta: i32, for_compare: bool, cx: &mut Context<Self>) {
        let sps = if for_compare {
            let Some(cmp) = self.compare.as_mut() else {
                return;
            };
            &mut cmp.sps
        } else {
            let Some(m) = self.members.get_mut(self.slot) else {
                return;
            };
            &mut m.sps
        };
        let total: u16 = sps.iter().sum();
        let cur = sps[stat] as i32;
        let next = if delta > 0 {
            let room = SP_TOTAL_MAX.saturating_sub(total) as i32;
            (cur + delta.min(room)).min(SP_MAX as i32)
        } else {
            (cur + delta).max(0)
        };
        sps[stat] = next as u16;
        cx.notify();
    }

    fn toggle_max_sp(&mut self, stat: usize, for_compare: bool, cx: &mut Context<Self>) {
        let sps = if for_compare {
            let Some(cmp) = self.compare.as_mut() else {
                return;
            };
            &mut cmp.sps
        } else {
            let Some(m) = self.members.get_mut(self.slot) else {
                return;
            };
            &mut m.sps
        };
        if sps[stat] > 0 {
            sps[stat] = 0;
        } else {
            let others: u16 = sps.iter().sum();
            let room = SP_TOTAL_MAX.saturating_sub(others);
            sps[stat] = SP_MAX.min(room);
        }
        cx.notify();
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let on_cancel = self.on_cancel.clone();
        let cancel_back = on_cancel.clone();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(space::S4)
            .child(
                Button::new("builder-back", "← Teams")
                    .compact()
                    .when_some(cancel_back, |b, f| b.on_click(move |_, w, cx| f(w, cx))),
            )
            .child(
                div()
                    .w(px(268.))
                    .h(px(36.))
                    .px(space::S5)
                    .flex()
                    .items_center()
                    .rounded(radius::PILL)
                    .bg(color::DEEP)
                    .border_1()
                    .border_color(color::HAIR)
                    .text_size(text::SECONDARY)
                    .child(Input::new(&self.name).appearance(false)),
            )
            .child({
                let on_format = cx.listener(|this, i: &usize, _, cx| {
                    this.doubles = *i == 1;
                    this.extras_cache = None;
                    cx.notify();
                });
                Segmented::new(
                    "builder-format",
                    &["Singles", "Doubles"],
                    self.doubles as usize,
                )
                .on_select(move |i, w, cx| on_format(&i, w, cx))
            })
            .child({
                let on_mode = cx.listener(|this, i: &usize, window, cx| {
                    let next = if *i == 0 {
                        BuilderMode::Visual
                    } else {
                        BuilderMode::Paste
                    };
                    this.switch_mode(next, window, cx);
                });
                Segmented::new(
                    "builder-mode",
                    &["Visual", "Showdown paste"],
                    if self.mode == BuilderMode::Visual {
                        0
                    } else {
                        1
                    },
                )
                .on_select(move |i, w, cx| on_mode(&i, w, cx))
            })
            .child(div().flex_1())
            .child(
                Button::new("builder-typechart", "Type chart")
                    .compact()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.popover = None;
                        this.typechart_open = !this.typechart_open;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("builder-cancel", "Cancel")
                    .compact()
                    .when_some(on_cancel, |b, f| b.on_click(move |_, w, cx| f(w, cx))),
            )
            .child(
                Button::new("builder-save", "Save team")
                    .primary()
                    .compact()
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
    }

    fn roster_strip(&self, cx: &mut Context<Self>) -> Div {
        let mut strip = div().grid().grid_cols(6).gap(space::S4);
        for i in 0..6 {
            if let Some(m) = self.members.get(i) {
                let selected = i == self.slot;
                let has_mega = equipped_mega_form(&self.catalog, m).is_some();
                let item_label = m.item.clone().unwrap_or_else(|| "No item".into());
                let sprite = species_picture(&m.species, cx);
                strip = strip.child(
                    div()
                        .id(("roster-slot", i))
                        .flex()
                        .items_center()
                        .gap(space::S4)
                        .px(space::S5)
                        .py(space::S3)
                        .rounded(px(18.))
                        .bg(if selected { color::VEIL_2 } else { color::VEIL })
                        .when(selected, |el| {
                            el.border_1()
                                .border_color(color::YOU)
                                .shadow(vec![glow::lifted(color::YOU_GLOW)])
                        })
                        .pressable(if selected {
                            Backing::Raised
                        } else {
                            Backing::Veil
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_slot(i, window, cx);
                        }))
                        .child(match sprite {
                            Some(path) => picture(&path, px(36.)).into_any_element(),
                            None => MemberChip::new(Some(m.species.clone())).into_any_element(),
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    div()
                                        .truncate()
                                        .type_style(text::SECONDARY, text::STRONG, color::TEXT)
                                        .child(m.species.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(space::S2)
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .type_style(text::PILL, text::REGULAR, color::SOFT)
                                                .child(item_label),
                                        )
                                        .when(has_mega, |el| {
                                            el.child(
                                                div()
                                                    .px(space::S2)
                                                    .py(px(1.))
                                                    .rounded(radius::PILL)
                                                    .bg(color::YOU_TINT)
                                                    .type_style(px(9.5), text::STRONG, color::YOU)
                                                    .child("Mega"),
                                            )
                                        }),
                                ),
                        ),
                );
            } else if i == self.members.len() {
                strip = strip.child(
                    div()
                        .id("roster-add")
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(18.))
                        .border_1()
                        .border_color(color::HAIR)
                        .pressable(Backing::Clear)
                        .type_style(text::SECONDARY, text::STRONG, color::SOFT)
                        .child("+ Add member")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_member(window, cx);
                        })),
                );
            } else {
                strip = strip.child(
                    div()
                        .rounded(px(18.))
                        .border_1()
                        .border_color(color::HAIR)
                        .opacity(0.35),
                );
            }
        }
        strip
    }

    fn left_card(
        &self,
        member: &BuilderMember,
        base_sp: Option<&DexSpeciesInfo>,
        form_sp: Option<&DexSpeciesInfo>,
        extras: &SpeciesBuilderExtras,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_sp = form_sp.or(base_sp);
        let sprite_name = active_sp
            .map(|s| s.name.as_str())
            .unwrap_or(member.species.as_str());
        let sprite_path = species_picture(sprite_name, cx);
        let gender_idx = match member.gender {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        };
        let active_types: Vec<String> = active_sp.map(|s| s.types.clone()).unwrap_or_default();
        let base_types: Vec<String> = base_sp.map(|s| s.types.clone()).unwrap_or_default();
        let type_changed = form_sp.is_some() && active_types != base_types;
        let base_bst = base_sp.map(DexSpeciesInfo::bst).unwrap_or(0);
        let active_bst = active_sp.map(DexSpeciesInfo::bst).unwrap_or(base_bst);
        let is_preview_mega = form_sp
            .and_then(|f| f.required_item.as_deref())
            .is_some_and(|req| member.item.as_deref() != Some(req));

        let mut card = div()
            .id("builder-left-card")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(space::S5)
            .px(space::S9)
            .py(space::S7)
            .rounded(radius::PANEL)
            .bg(color::VEIL)
            .when(is_preview_mega, |el| {
                el.border_1().border_color(color::YOU_SOFT_EDGE)
            });

        // 1. Anchored Identity Row (Species / Nickname / Gender + Portrait + Types/BST)
        let form_badge = form_sp.map(|f| {
            if f.required_item.is_some() {
                format!("Mega {}", f.name.replace("-Mega", ""))
            } else {
                format!("{} Form", form_tab_label(&member.species, &f.name))
            }
        });
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap(space::S6)
                .child(
                    div()
                        .size(px(72.))
                        .flex_none()
                        .rounded(px(20.))
                        .bg(color::DEEP)
                        .when(form_sp.is_some(), |el| {
                            el.border_1().border_color(color::YOU_SOFT_EDGE)
                        })
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(match sprite_path {
                            Some(path) => {
                                picture_facing(&path, px(64.), false, cx).into_any_element()
                            }
                            None => {
                                MemberChip::new(Some(sprite_name.to_string())).into_any_element()
                            }
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(space::S2)
                        .child(
                            div()
                                .flex()
                                .items_end()
                                .gap(space::S3)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(space::S1)
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(space::S2)
                                                .pl(space::S1)
                                                .child(
                                                    div()
                                                        .type_style(
                                                            text::PILL,
                                                            text::REGULAR,
                                                            color::SOFT,
                                                        )
                                                        .child("Species"),
                                                )
                                                .when_some(form_badge, |el, badge| {
                                                    el.child(
                                                        div()
                                                            .px(space::S2)
                                                            .py(px(1.))
                                                            .rounded(radius::PILL)
                                                            .bg(color::YOU_TINT)
                                                            .type_style(
                                                                px(10.),
                                                                text::STRONG,
                                                                color::YOU,
                                                            )
                                                            .child(badge),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .id("builder-species-btn")
                                                .h(px(34.))
                                                .px(space::S5)
                                                .rounded(radius::CROP)
                                                .bg(color::DEEP)
                                                .border_1()
                                                .border_color(
                                                    if self.popover == Some(Popover::Species) {
                                                        color::YOU
                                                    } else {
                                                        color::HAIR
                                                    },
                                                )
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .pressable(Backing::Veil)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.open_popover(
                                                        Popover::Species,
                                                        "Search Champions species…",
                                                        window,
                                                        cx,
                                                    );
                                                }))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .type_style(
                                                            text::SECONDARY,
                                                            text::STRONG,
                                                            color::TEXT,
                                                        )
                                                        .child(member.species.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .type_style(
                                                            text::PILL,
                                                            text::REGULAR,
                                                            color::MUTE,
                                                        )
                                                        .child("▾"),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .w(px(124.))
                                        .flex()
                                        .flex_col()
                                        .gap(space::S1)
                                        .child(
                                            div()
                                                .pl(space::S1)
                                                .type_style(text::PILL, text::REGULAR, color::SOFT)
                                                .child("Nickname"),
                                        )
                                        .child(
                                            div()
                                                .h(px(34.))
                                                .px(space::S4)
                                                .rounded(radius::CROP)
                                                .bg(color::DEEP)
                                                .border_1()
                                                .border_color(color::HAIR)
                                                .flex()
                                                .items_center()
                                                .text_size(text::SECONDARY)
                                                .child(
                                                    Input::new(&self.nickname).appearance(false),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .flex()
                                        .flex_col()
                                        .gap(space::S1)
                                        .child(
                                            div()
                                                .pl(space::S1)
                                                .type_style(text::PILL, text::REGULAR, color::SOFT)
                                                .child("Gender"),
                                        )
                                        .child({
                                            let on_gender =
                                                cx.listener(|this, i: &usize, _, cx| {
                                                    if let Some(m) = this.members.get_mut(this.slot)
                                                    {
                                                        m.gender = match *i {
                                                            1 => Some(true),
                                                            2 => Some(false),
                                                            _ => None,
                                                        };
                                                    }
                                                    cx.notify();
                                                });
                                            Segmented::new(
                                                "builder-gender",
                                                &["—", "M", "F"],
                                                gender_idx,
                                            )
                                            .on_select(move |i, w, cx| on_gender(&i, w, cx))
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(space::S3)
                                .pl(space::S1)
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(space::S4)
                                        .children(
                                            active_types.iter().map(|t| TypeChip::new(t.clone())),
                                        )
                                        .when(type_changed, |el| {
                                            el.child(
                                                div()
                                                    .px(space::S3)
                                                    .py(px(2.))
                                                    .rounded(radius::PILL)
                                                    .bg(color::CHECK_WASH)
                                                    .border_1()
                                                    .border_color(color::CHECK_EDGE)
                                                    .type_style(
                                                        px(10.5),
                                                        text::REGULAR,
                                                        color::CHECK,
                                                    )
                                                    .child(format!(
                                                        "Type change (was {})",
                                                        base_types.join(" / ")
                                                    )),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .type_style(
                                            text::PILL,
                                            text::REGULAR,
                                            if active_bst != base_bst {
                                                color::YOU
                                            } else {
                                                color::MUTE
                                            },
                                        )
                                        .child(if active_bst != base_bst {
                                            format!("BST {base_bst} → {active_bst}")
                                        } else {
                                            format!("BST {base_bst}")
                                        }),
                                ),
                        ),
                ),
        );

        // 2. Form Bar (directly below Species/Nickname/Gender whenever species has battle forms)
        if let Some(base) = base_sp
            && !base.battle_forms.is_empty()
        {
            let mut tab_bar = div()
                .flex()
                .items_center()
                .gap(px(2.))
                .p(px(3.))
                .rounded(radius::PILL)
                .bg(color::DEEP)
                .border_1()
                .border_color(color::HAIR);

            let base_active = self.active_form.is_none();
            tab_bar = tab_bar.child(form_tab_pill(
                "form-tab-base",
                base_tab_label(&base.name),
                base_active,
                cx.listener(|this, _, _, cx| {
                    this.active_form = None;
                    cx.notify();
                }),
            ));
            for (idx, fname) in base.battle_forms.iter().enumerate() {
                let is_on = self.active_form.as_deref() == Some(fname.as_str());
                let target = fname.clone();
                tab_bar = tab_bar.child(form_tab_pill(
                    ("form-tab", idx),
                    &form_tab_label(&base.name, fname),
                    is_on,
                    cx.listener(move |this, _, _, cx| {
                        this.active_form = Some(target.clone());
                        cx.notify();
                    }),
                ));
            }

            let right_action = match form_sp {
                None => div()
                    .type_style(text::PILL, text::REGULAR, color::MUTE)
                    .child("Base form")
                    .into_any_element(),
                Some(f) => {
                    if let Some(req_item) = f.required_item.clone() {
                        if member.item.as_deref() == Some(req_item.as_str()) {
                            div()
                                .px(space::S4)
                                .py(space::S1)
                                .rounded(radius::PILL)
                                .bg(color::OK_WASH)
                                .border_1()
                                .border_color(color::OK_EDGE)
                                .type_style(text::PILL, text::STRONG, color::HP_OK)
                                .child("Equipped ✓")
                                .into_any_element()
                        } else {
                            let label = format!("Equip {req_item}");
                            div()
                                .flex()
                                .items_center()
                                .gap(space::S3)
                                .child(
                                    div()
                                        .type_style(text::PILL, text::REGULAR, color::SOFT)
                                        .child("Previewing ·"),
                                )
                                .child(
                                    div()
                                        .id("equip-mega-stone")
                                        .px(space::S4)
                                        .py(space::S1)
                                        .rounded(radius::PILL)
                                        .bg(color::YOU_TINT)
                                        .border_1()
                                        .border_color(color::YOU_EDGE)
                                        .pressable_tint()
                                        .type_style(text::PILL, text::STRONG, color::YOU)
                                        .child(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_item(Some(req_item.clone()), cx);
                                        })),
                                )
                                .into_any_element()
                        }
                    } else {
                        let ab_name = f
                            .abilities
                            .first()
                            .map(|(a, _)| a.clone())
                            .unwrap_or_else(|| "Battle form".into());
                        div()
                            .type_style(text::PILL, text::REGULAR, color::SOFT)
                            .child(format!("Ability · {ab_name}"))
                            .into_any_element()
                    }
                }
            };

            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(space::S4)
                    .py(space::S3)
                    .border_t_1()
                    .border_b_1()
                    .border_color(color::HAIR)
                    .child(tab_bar)
                    .child(right_action),
            );
        }

        // 3. Ability block
        let (active_ability, ability_pills) =
            if let Some(f) = form_sp.filter(|f| f.required_item.is_some()) {
                let ab = f
                    .abilities
                    .first()
                    .map(|(a, _)| a.clone())
                    .unwrap_or_default();
                let pill = div()
                    .flex()
                    .items_center()
                    .gap(space::S2)
                    .h(px(28.))
                    .px(space::S4)
                    .rounded(radius::PILL)
                    .bg(color::YOU_TINT)
                    .border_1()
                    .border_color(color::YOU_EDGE)
                    .child(
                        div()
                            .type_style(text::CAPTION, text::STRONG, color::TEXT)
                            .child(ab.clone()),
                    )
                    .child(
                        div()
                            .px(space::S2)
                            .py(px(1.))
                            .rounded(radius::PILL)
                            .bg(color::NIGHT)
                            .type_style(px(9.5), text::STRONG, color::YOU)
                            .child("Mega ability"),
                    )
                    .into_any_element();
                (ab, vec![pill])
            } else {
                let abilities = active_sp.map(|s| s.abilities.clone()).unwrap_or_default();
                let chosen = member
                    .ability
                    .clone()
                    .or_else(|| abilities.first().map(|(a, _)| a.clone()))
                    .unwrap_or_default();
                let pills = abilities
                    .into_iter()
                    .enumerate()
                    .map(|(idx, (ab_name, is_hidden))| {
                        let on = ab_name.eq_ignore_ascii_case(&chosen);
                        let target = ab_name.clone();
                        div()
                            .id(("ability-pill", idx))
                            .flex()
                            .items_center()
                            .gap(space::S2)
                            .h(px(28.))
                            .px(space::S4)
                            .rounded(radius::PILL)
                            .bg(if on { color::YOU_TINT } else { color::VEIL_2 })
                            .when(on, |el| el.border_1().border_color(color::YOU))
                            .pressable(if on { Backing::Raised } else { Backing::Veil })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(m) = this.members.get_mut(this.slot) {
                                    m.ability = Some(target.clone());
                                }
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .type_style(
                                        text::CAPTION,
                                        if on { text::STRONG } else { text::REGULAR },
                                        if on { color::YOU } else { color::SOFT },
                                    )
                                    .child(ab_name),
                            )
                            .when(is_hidden, |el| {
                                el.child(
                                    div()
                                        .px(space::S2)
                                        .py(px(1.))
                                        .rounded(radius::PILL)
                                        .bg(color::NIGHT)
                                        .border_1()
                                        .border_color(color::YOU_SOFT_EDGE)
                                        .type_style(px(9.5), text::STRONG, color::YOU)
                                        .child("Hidden"),
                                )
                            })
                            .into_any_element()
                    })
                    .collect();
                (chosen, pills)
            };
        let ab_desc = self.catalog.ability_desc(&active_ability);
        card = card.child(
            div()
                .flex()
                .flex_col()
                .gap(space::S2)
                .px(space::S5)
                .py(space::S3)
                .rounded(radius::CROP)
                .bg(color::DEEP)
                .border_1()
                .border_color(color::HAIR)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(space::S3)
                        .child(
                            div()
                                .type_style(text::PILL, text::REGULAR, color::SOFT)
                                .child("Ability"),
                        )
                        .children(ability_pills),
                )
                .when(!ab_desc.is_empty(), |el| {
                    el.child(
                        div()
                            .type_style(text::PILL, text::REGULAR, color::MUTE)
                            .child(ab_desc.to_string()),
                    )
                }),
        );

        // 4. Stats OR Compare Spreads
        if let Some(cmp) = &self.compare {
            card = card.child(self.compare_section(member, active_sp, cmp, extras, cx));
        } else {
            card = card.child(self.stats_section(member, base_sp, form_sp, cx));
            card = card.child(self.matchups_section(active_sp, form_sp, Some(&active_ability), cx));
        }

        // 5. Footer
        let can_remove = self.members.len() > 1;
        let remove_label = format!("Remove {}", member.species);
        card = card.child(
            div()
                .mt_auto()
                .pt(space::S3)
                .border_t_1()
                .border_color(color::HAIR)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .type_style(text::PILL, text::REGULAR, color::SOFT)
                        .child("Level 50 · max 32 SP per stat, 66 total"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space::S6)
                        .child(
                            div()
                                .id("builder-clear-sp")
                                .pressable(Backing::Clear)
                                .px(space::S2)
                                .rounded(radius::PILL)
                                .type_style(text::PILL, text::REGULAR, color::SOFT)
                                .child("Clear SP")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(m) = this.members.get_mut(this.slot) {
                                        m.sps = [0; 6];
                                    }
                                    cx.notify();
                                })),
                        )
                        .when(can_remove, |el| {
                            el.child(
                                div()
                                    .id("builder-remove-member")
                                    .pressable(Backing::Clear)
                                    .px(space::S2)
                                    .rounded(radius::PILL)
                                    .type_style(text::PILL, text::REGULAR, color::HP_LOW)
                                    .child(remove_label)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.remove_active_member(window, cx);
                                    })),
                            )
                        }),
                ),
        );

        card.into_any_element()
    }

    fn stats_section(
        &self,
        member: &BuilderMember,
        base_sp: Option<&DexSpeciesInfo>,
        form_sp: Option<&DexSpeciesInfo>,
        cx: &mut Context<Self>,
    ) -> Div {
        let nature_name = member.nature.as_deref().unwrap_or("Serious");
        let (up, dn) = nature_mods(nature_name);
        let sp_total: u16 = member.sps.iter().sum();
        let base_arr = base_sp.map(|s| s.base_stats).unwrap_or([80; 6]);
        let form_arr = form_sp.map(|s| s.base_stats);
        let base_final = champions_stats(base_arr, member.sps, Some(nature_name));
        let form_final = form_arr.map(|f| champions_stats(f, member.sps, Some(nature_name)));

        let form_short = form_sp.map(|f| form_tab_label(&member.species, &f.name));
        let base_col_label = match (&form_short, base_sp) {
            (Some(f), Some(b)) => format!("{} → {f}", base_tab_label(&b.name)),
            _ => "Base".into(),
        };

        let mut list = div().flex().flex_col().gap(space::S2);
        for i in 0..6 {
            let b_stat = base_arr[i];
            let f_stat = form_arr.map(|a| a[i]).unwrap_or(b_stat);
            let b_val = base_final[i];
            let f_val = form_final.map(|a| a[i]).unwrap_or(b_val);
            let sp = member.sps[i];

            let stat_label = div()
                .w(px(48.))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(3.))
                .type_style(text::CAPTION, text::STRONG, color::TEXT)
                .child(STAT_LABELS[i])
                .when(up == Some(i), |el| {
                    el.child(
                        div()
                            .type_style(text::PILL, text::STRONG, color::HP_OK)
                            .child("+"),
                    )
                })
                .when(dn == Some(i), |el| {
                    el.child(
                        div()
                            .type_style(text::PILL, text::STRONG, color::HP_LOW)
                            .child("−"),
                    )
                });

            let base_cell = div()
                .w(px(74.))
                .flex_none()
                .flex()
                .items_baseline()
                .justify_end()
                .gap(px(3.))
                .child(
                    div()
                        .type_style(text::PILL, text::REGULAR, color::MUTE)
                        .child(b_stat.to_string()),
                )
                .when(form_sp.is_some() && f_stat != b_stat, |el| {
                    let col = if f_stat > b_stat {
                        color::HP_OK
                    } else {
                        color::HP_LOW
                    };
                    el.child(
                        div()
                            .type_style(px(9.5), text::REGULAR, color::MUTE)
                            .child("→"),
                    )
                    .child(
                        div()
                            .type_style(text::PILL, text::STRONG, col)
                            .child(f_stat.to_string()),
                    )
                });

            let bar = dual_stat_bar(
                b_val,
                f_val,
                up == Some(i),
                dn == Some(i),
                form_sp.is_some(),
            );

            let max_label = if sp > 0 { "0" } else { "32" };
            let steppers = div()
                .w(px(110.))
                .flex_none()
                .flex()
                .items_center()
                .justify_end()
                .gap(space::S1)
                .child(step_btn(
                    ("sp-dec", i),
                    "−",
                    cx.listener(move |this, _, _, cx| this.adjust_sp(i, -1, false, cx)),
                ))
                .child(
                    div()
                        .w(px(28.))
                        .h(px(24.))
                        .rounded(px(7.))
                        .bg(color::DEEP)
                        .border_1()
                        .border_color(if sp > 0 { color::YOU_EDGE } else { color::HAIR })
                        .flex()
                        .items_center()
                        .justify_center()
                        .type_style(
                            text::PILL,
                            text::STRONG,
                            if sp > 0 { color::YOU } else { color::TEXT },
                        )
                        .child(sp.to_string()),
                )
                .child(step_btn(
                    ("sp-inc", i),
                    "+",
                    cx.listener(move |this, _, _, cx| this.adjust_sp(i, 1, false, cx)),
                ))
                .child(step_btn_wide(
                    ("sp-max", i),
                    max_label,
                    cx.listener(move |this, _, _, cx| this.toggle_max_sp(i, false, cx)),
                ));

            let final_cell = div()
                .w(px(74.))
                .flex_none()
                .flex()
                .items_baseline()
                .justify_end()
                .gap(px(3.))
                .when(form_sp.is_some() && f_val != b_val, |el| {
                    let col = if f_val > b_val {
                        color::HP_OK
                    } else {
                        color::HP_LOW
                    };
                    el.child(
                        div()
                            .type_style(text::PILL, text::REGULAR, color::MUTE)
                            .child(b_val.to_string()),
                    )
                    .child(
                        div()
                            .type_style(px(9.5), text::REGULAR, color::MUTE)
                            .child("→"),
                    )
                    .child(
                        div()
                            .type_style(text::LABEL, text::STRONG, col)
                            .child(f_val.to_string()),
                    )
                })
                .when(!(form_sp.is_some() && f_val != b_val), |el| {
                    let col = if up == Some(i) {
                        color::HP_OK
                    } else if dn == Some(i) {
                        color::SOFT
                    } else {
                        color::TEXT
                    };
                    el.child(
                        div()
                            .type_style(text::LABEL, text::STRONG, col)
                            .child(b_val.to_string()),
                    )
                });

            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::S3)
                    .child(stat_label)
                    .child(base_cell)
                    .child(bar)
                    .child(steppers)
                    .child(final_cell),
            );
        }

        div()
            .flex()
            .flex_col()
            .gap(space::S3)
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(space::S3)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(space::S1)
                            .child(
                                div()
                                    .pl(space::S1)
                                    .type_style(text::PILL, text::REGULAR, color::SOFT)
                                    .child("Nature (Stat Alignment)"),
                            )
                            .child(
                                div()
                                    .id("builder-nature-btn")
                                    .h(px(34.))
                                    .px(space::S5)
                                    .rounded(radius::CROP)
                                    .bg(color::DEEP)
                                    .border_1()
                                    .border_color(
                                        if self.popover
                                            == Some(Popover::Nature { for_compare: false })
                                        {
                                            color::YOU
                                        } else {
                                            color::HAIR
                                        },
                                    )
                                    .flex()
                                    .items_center()
                                    .gap(space::S3)
                                    .pressable(Backing::Veil)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_popover(
                                            Popover::Nature { for_compare: false },
                                            "Search nature or +stat…",
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(
                                        div()
                                            .type_style(text::SECONDARY, text::STRONG, color::TEXT)
                                            .child(nature_name.to_string()),
                                    )
                                    .when_some(up, |el, idx| {
                                        el.child(
                                            div()
                                                .type_style(text::PILL, text::STRONG, color::HP_OK)
                                                .child(format!("+{}", STAT_LONG_LABELS[idx])),
                                        )
                                    })
                                    .when_some(dn, |el, idx| {
                                        el.child(
                                            div()
                                                .type_style(text::PILL, text::STRONG, color::HP_LOW)
                                                .child(format!("−{}", STAT_LONG_LABELS[idx])),
                                        )
                                    })
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .type_style(text::PILL, text::REGULAR, color::MUTE)
                                            .child("▾"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("builder-compare-btn")
                            .h(px(34.))
                            .px(space::S5)
                            .rounded(radius::PILL)
                            .bg(color::VEIL_2)
                            .pressable(Backing::Raised)
                            .flex()
                            .items_center()
                            .type_style(text::CAPTION, text::STRONG, color::SOFT)
                            .child("⇄ Compare")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.popover = None;
                                if let Some(m) = this.members.get(this.slot) {
                                    this.compare = Some(CompareState {
                                        nature: m
                                            .nature
                                            .clone()
                                            .unwrap_or_else(|| "Adamant".into()),
                                        sps: m.sps,
                                    });
                                }
                                cx.notify();
                            })),
                    )
                    .child(sp_total_badge(sp_total)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::S3)
                    .pb(space::S1)
                    .border_b_1()
                    .border_color(color::HAIR)
                    .type_style(px(10.5), text::REGULAR, color::MUTE)
                    .child(div().w(px(48.)).child("Stat"))
                    .child(div().w(px(74.)).flex().justify_end().child(base_col_label))
                    .child(div().flex_1().child(if form_sp.is_some() {
                        "Base · Gain · Loss"
                    } else {
                        ""
                    }))
                    .child(div().w(px(110.)).flex().justify_end().child("SP"))
                    .child(div().w(px(74.)).flex().justify_end().child("Lv50")),
            )
            .child(list)
    }

    fn compare_section(
        &self,
        member: &BuilderMember,
        active_sp: Option<&DexSpeciesInfo>,
        cmp: &CompareState,
        extras: &SpeciesBuilderExtras,
        cx: &mut Context<Self>,
    ) -> Div {
        let base_arr = active_sp.map(|s| s.base_stats).unwrap_or([80; 6]);
        let cur_nat = member.nature.as_deref().unwrap_or("Serious");
        let cur_stats = champions_stats(base_arr, member.sps, Some(cur_nat));
        let cmp_stats = champions_stats(base_arr, cmp.sps, Some(&cmp.nature));
        let cur_total: u16 = member.sps.iter().sum();
        let cmp_total: u16 = cmp.sps.iter().sum();
        let (cur_up, cur_dn) = nature_mods(cur_nat);
        let (cmp_up, cmp_dn) = nature_mods(&cmp.nature);

        let sp_summary = |s: [u16; 6]| {
            format!(
                "{} / {} / {} / {} / {} / {}",
                s[0], s[1], s[2], s[3], s[4], s[5]
            )
        };

        // Symmetric 1fr 1fr Current vs Compare cards
        let cur_card = div()
            .flex_1()
            .min_w_0()
            .p(space::S5)
            .rounded(radius::EVENT)
            .bg(color::DEEP)
            .border_1()
            .border_color(color::HAIR)
            .flex()
            .flex_col()
            .gap(space::S3)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .type_style(text::CAPTION, text::STRONG, color::SOFT)
                            .child("Current"),
                    )
                    .child(sp_total_badge_sm(cur_total)),
            )
            .child(
                div()
                    .h(px(32.))
                    .px(space::S4)
                    .rounded(px(10.))
                    .bg(color::NIGHT)
                    .border_1()
                    .border_color(color::HAIR)
                    .flex()
                    .items_center()
                    .gap(space::S2)
                    .child(
                        div()
                            .type_style(text::CAPTION, text::STRONG, color::TEXT)
                            .child(cur_nat.to_string()),
                    )
                    .when_some(cur_up, |el, i| {
                        el.child(
                            div()
                                .type_style(text::PILL, text::STRONG, color::HP_OK)
                                .child(format!("+{}", STAT_LABELS[i])),
                        )
                    })
                    .when_some(cur_dn, |el, i| {
                        el.child(
                            div()
                                .type_style(text::PILL, text::STRONG, color::HP_LOW)
                                .child(format!("−{}", STAT_LABELS[i])),
                        )
                    }),
            )
            .child(
                div()
                    .type_style(text::PILL, text::REGULAR, color::SOFT)
                    .child(sp_summary(member.sps)),
            );

        let cmp_card = div()
            .flex_1()
            .min_w_0()
            .p(space::S5)
            .rounded(radius::EVENT)
            .bg(color::DEEP)
            .border_1()
            .border_color(color::YOU)
            .flex()
            .flex_col()
            .gap(space::S3)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .type_style(text::CAPTION, text::STRONG, color::YOU)
                            .child("Compare"),
                    )
                    .child(sp_total_badge_sm(cmp_total)),
            )
            .child(
                div()
                    .id("compare-nature-btn")
                    .h(px(32.))
                    .px(space::S4)
                    .rounded(px(10.))
                    .bg(color::NIGHT)
                    .border_1()
                    .border_color(
                        if self.popover == Some(Popover::Nature { for_compare: true }) {
                            color::YOU
                        } else {
                            color::YOU_SOFT_EDGE
                        },
                    )
                    .pressable(Backing::Veil)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_popover(
                            Popover::Nature { for_compare: true },
                            "Search nature for compare…",
                            window,
                            cx,
                        );
                    }))
                    .flex()
                    .items_center()
                    .gap(space::S2)
                    .child(
                        div()
                            .type_style(text::CAPTION, text::STRONG, color::TEXT)
                            .child(cmp.nature.clone()),
                    )
                    .when_some(cmp_up, |el, i| {
                        el.child(
                            div()
                                .type_style(text::PILL, text::STRONG, color::HP_OK)
                                .child(format!("+{}", STAT_LABELS[i])),
                        )
                    })
                    .when_some(cmp_dn, |el, i| {
                        el.child(
                            div()
                                .type_style(text::PILL, text::STRONG, color::HP_LOW)
                                .child(format!("−{}", STAT_LABELS[i])),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        div()
                            .type_style(text::PILL, text::REGULAR, color::MUTE)
                            .child("▾"),
                    ),
            )
            .child(
                div()
                    .type_style(text::PILL, text::REGULAR, color::SOFT)
                    .child(sp_summary(cmp.sps)),
            );

        // Quick preset row for Compare
        let mut presets = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(space::S2)
            .child(
                div()
                    .type_style(text::PILL, text::REGULAR, color::MUTE)
                    .child("Preset:"),
            );
        for (idx, p) in extras.popular_spreads.iter().take(2).enumerate() {
            let p_clone = p.clone();
            let active = cmp.nature.eq_ignore_ascii_case(&p.nature) && cmp.sps == p.sps;
            presets = presets.child(
                div()
                    .id(("cmp-preset", idx))
                    .px(space::S3)
                    .py(px(3.))
                    .rounded(radius::PILL)
                    .bg(if active { color::YOU_TINT } else { color::DEEP })
                    .border_1()
                    .border_color(if active { color::YOU } else { color::HAIR })
                    .pressable(Backing::Veil)
                    .type_style(
                        px(10.5),
                        if active { text::STRONG } else { text::REGULAR },
                        if active { color::YOU } else { color::SOFT },
                    )
                    .child(format_spread_chip(p))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(c) = this.compare.as_mut() {
                            c.nature = p_clone.nature.clone();
                            c.sps = p_clone.sps;
                        }
                        cx.notify();
                    })),
            );
        }
        presets = presets.child(
            div()
                .id("cmp-copy-current")
                .px(space::S3)
                .py(px(3.))
                .rounded(radius::PILL)
                .bg(color::DEEP)
                .border_1()
                .border_color(color::HAIR)
                .pressable(Backing::Veil)
                .type_style(px(10.5), text::REGULAR, color::SOFT)
                .child("Copy current")
                .on_click(cx.listener(|this, _, _, cx| {
                    if let (Some(m), Some(c)) = (this.members.get(this.slot), this.compare.as_mut())
                    {
                        c.nature = m.nature.clone().unwrap_or_else(|| "Serious".into());
                        c.sps = m.sps;
                    }
                    cx.notify();
                })),
        );

        let mut rows = div().flex().flex_col().gap(space::S2);
        let mut gains = Vec::new();
        let mut trades = Vec::new();
        for i in 0..6 {
            let cv = cur_stats[i];
            let nv = cmp_stats[i];
            let diff = nv as i32 - cv as i32;
            if diff > 0 {
                gains.push(format!("+{diff} {}", STAT_LABELS[i]));
            } else if diff < 0 {
                trades.push(format!("−{} {}", -diff, STAT_LABELS[i]));
            }
            let sp = cmp.sps[i];
            let (delta_text, delta_bg, delta_fg) = if diff > 0 {
                (format!("+{diff}"), color::OK_WASH, color::HP_OK)
            } else if diff < 0 {
                (format!("−{}", -diff), color::LOW_WASH, color::HP_LOW)
            } else {
                ("0".into(), color::VEIL, color::MUTE)
            };

            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap(space::S3)
                    .child(
                        div()
                            .w(px(44.))
                            .flex_none()
                            .type_style(text::CAPTION, text::STRONG, color::TEXT)
                            .child(STAT_LABELS[i]),
                    )
                    .child(
                        div()
                            .w(px(32.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                            .child(cv.to_string()),
                    )
                    .child(compare_dual_bars(cv, nv))
                    .child(
                        div()
                            .w(px(110.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(space::S1)
                            .child(step_btn(
                                ("cmp-dec", i),
                                "−",
                                cx.listener(move |this, _, _, cx| this.adjust_sp(i, -1, true, cx)),
                            ))
                            .child(
                                div()
                                    .w(px(28.))
                                    .h(px(24.))
                                    .rounded(px(7.))
                                    .bg(color::DEEP)
                                    .border_1()
                                    .border_color(if sp > 0 {
                                        color::YOU_EDGE
                                    } else {
                                        color::HAIR
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .type_style(
                                        text::PILL,
                                        text::STRONG,
                                        if sp > 0 { color::YOU } else { color::TEXT },
                                    )
                                    .child(sp.to_string()),
                            )
                            .child(step_btn(
                                ("cmp-inc", i),
                                "+",
                                cx.listener(move |this, _, _, cx| this.adjust_sp(i, 1, true, cx)),
                            ))
                            .child(step_btn_wide(
                                ("cmp-max", i),
                                if sp > 0 { "0" } else { "32" },
                                cx.listener(move |this, _, _, cx| this.toggle_max_sp(i, true, cx)),
                            )),
                    )
                    .child(
                        div()
                            .w(px(34.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .type_style(text::LABEL, text::STRONG, color::TEXT)
                            .child(nv.to_string()),
                    )
                    .child(
                        div()
                            .w(px(44.))
                            .h(px(22.))
                            .flex_none()
                            .rounded(radius::PILL)
                            .bg(delta_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .type_style(text::PILL, text::STRONG, delta_fg)
                            .child(delta_text),
                    ),
            );
        }

        let summary_left = if gains.is_empty() {
            "Same stats".into()
        } else {
            format!("Gains {}", gains.join(", "))
        };
        let summary_right = if trades.is_empty() {
            String::new()
        } else {
            format!("Trades {}", trades.join(", "))
        };

        div()
            .flex()
            .flex_col()
            .gap(space::S4)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .type_style(text::LABEL, text::STRONG, color::TEXT)
                            .child("Compare spreads"),
                    )
                    .child(
                        div()
                            .id("builder-compare-close")
                            .h(px(30.))
                            .px(space::S4)
                            .rounded(radius::PILL)
                            .bg(color::YOU_TINT)
                            .border_1()
                            .border_color(color::YOU)
                            .pressable_tint()
                            .flex()
                            .items_center()
                            .type_style(text::CAPTION, text::STRONG, color::YOU)
                            .child("⇄ Compare")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.compare = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(div().flex().gap(space::S4).child(cur_card).child(cmp_card))
            .child(presets)
            .child(rows)
            .child(
                div()
                    .px(space::S4)
                    .py(space::S2)
                    .rounded(radius::CROP)
                    .bg(color::DEEP)
                    .border_1()
                    .border_color(color::HAIR)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(space::S4)
                    .child(
                        div()
                            .type_style(text::PILL, text::STRONG, color::HP_OK)
                            .child(summary_left),
                    )
                    .when(!summary_right.is_empty(), |el| {
                        el.child(
                            div()
                                .type_style(text::PILL, text::STRONG, color::HP_LOW)
                                .child(summary_right),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(space::S3)
                    .child(
                        Button::new("cmp-done", "Done")
                            .compact()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.compare = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("cmp-use")
                            .h(px(34.))
                            .px(space::S5)
                            .rounded(radius::PILL)
                            .bg(color::YOU_TINT)
                            .border_1()
                            .border_color(color::YOU)
                            .pressable_tint()
                            .flex()
                            .items_center()
                            .type_style(text::CAPTION, text::STRONG, color::YOU)
                            .child("Use compared spread")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let (Some(c), Some(m)) =
                                    (this.compare.take(), this.members.get_mut(this.slot))
                                {
                                    m.nature = Some(c.nature);
                                    m.sps = c.sps;
                                }
                                cx.notify();
                            })),
                    ),
            )
    }

    fn matchups_section(
        &self,
        active_sp: Option<&DexSpeciesInfo>,
        form_sp: Option<&DexSpeciesInfo>,
        ability: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Div {
        let types = active_sp.map(|s| s.types.clone()).unwrap_or_default();
        let form_note = form_sp.map(|f| format!("· {}", f.name));
        let mut body = div().flex().flex_col().gap(space::S2);

        if !self.matchups_attack {
            let def = self.catalog.typechart.defense(&types, ability);
            let mut weak: Vec<(String, f32, Option<String>)> =
                def.iter().filter(|(_, m, _)| *m > 1.0).cloned().collect();
            weak.sort_by(|a, b| b.1.total_cmp(&a.1));
            let resists: Vec<(String, f32, Option<String>)> = def
                .iter()
                .filter(|(_, m, _)| *m > 0.0 && *m < 1.0)
                .cloned()
                .collect();
            let immune: Vec<(String, f32, Option<String>)> =
                def.iter().filter(|(_, m, _)| *m == 0.0).cloned().collect();

            if !weak.is_empty() {
                body = body.child(matchup_row(
                    "Weak to",
                    weak.into_iter().map(|(t, m, note)| {
                        let x4 = m >= 4.0;
                        let mult = if x4 { "4×" } else { "2×" };
                        matchup_pill(
                            &t,
                            Some(mult),
                            note.as_deref(),
                            if x4 {
                                color::LOW_STRONG_WASH
                            } else {
                                color::LOW_WASH
                            },
                            Some(if x4 {
                                color::LOW_STRONG_EDGE
                            } else {
                                color::LOW_EDGE
                            }),
                            color::HP_LOW,
                        )
                    }),
                ));
            }
            if !resists.is_empty() {
                body = body.child(matchup_row(
                    "Resists",
                    resists.into_iter().map(|(t, m, note)| {
                        let mult = (m <= 0.25).then_some("¼");
                        matchup_pill(&t, mult, note.as_deref(), color::VEIL, None, color::SOFT)
                    }),
                ));
            }
            if !immune.is_empty() {
                body = body.child(matchup_row(
                    "Immune",
                    immune.into_iter().map(|(t, _, note)| {
                        matchup_pill(
                            &t,
                            Some("0×"),
                            note.as_deref(),
                            color::VEIL_2,
                            None,
                            color::YOU,
                        )
                    }),
                ));
            }
        } else {
            let (hits_2x, walled) = self.catalog.typechart.coverage(&types);
            if !hits_2x.is_empty() {
                body = body.child(matchup_row(
                    "STAB 2×",
                    hits_2x.into_iter().map(|t| {
                        matchup_pill(
                            &t,
                            None,
                            None,
                            color::OK_WASH,
                            Some(color::OK_EDGE),
                            color::HP_OK,
                        )
                    }),
                ));
            }
            if !walled.is_empty() {
                body = body.child(matchup_row(
                    "Resisted",
                    walled.into_iter().map(|t| {
                        matchup_pill(
                            &t,
                            None,
                            None,
                            color::LOW_WASH,
                            Some(color::LOW_EDGE),
                            color::HP_LOW,
                        )
                    }),
                ));
            }
        }

        div()
            .flex()
            .flex_col()
            .gap(space::S3)
            .px(space::S5)
            .py(space::S4)
            .rounded(radius::EVENT)
            .bg(color::DEEP)
            .border_1()
            .border_color(color::HAIR)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(space::S2)
                            .child(
                                div()
                                    .type_style(text::CAPTION, text::STRONG, color::TEXT)
                                    .child("Matchups"),
                            )
                            .when_some(form_note, |el, n| {
                                el.child(
                                    div()
                                        .type_style(text::PILL, text::REGULAR, color::YOU)
                                        .child(n),
                                )
                            }),
                    )
                    .child({
                        let on_matchups = cx.listener(|this, i: &usize, _, cx| {
                            this.matchups_attack = *i == 1;
                            cx.notify();
                        });
                        Segmented::new(
                            "builder-matchups-mode",
                            &["Defence", "Attack"],
                            self.matchups_attack as usize,
                        )
                        .on_select(move |i, w, cx| on_matchups(&i, w, cx))
                    }),
            )
            .child(body)
    }

    fn right_card(
        &self,
        member: &BuilderMember,
        extras: &SpeciesBuilderExtras,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item_name = member.item.as_deref().unwrap_or("None");
        let item_desc = member
            .item
            .as_deref()
            .and_then(|it| self.catalog.item(it))
            .map(|it| it.short_desc.as_str())
            .unwrap_or("");

        // 4 vertical Move rows
        let mut moves_stack = div().flex().flex_col().gap(space::S3);
        let mut damaging_types = Vec::new();
        let mut chosen_count = 0usize;
        for slot_i in 0..4 {
            let mv_name = member.moves.get(slot_i).map(String::as_str).unwrap_or("");
            let is_open = self.popover == Some(Popover::Move(slot_i));
            if mv_name.is_empty() {
                moves_stack = moves_stack.child(
                    div()
                        .id(("builder-move", slot_i))
                        .px(space::S5)
                        .py(space::S4)
                        .rounded(radius::CROP)
                        .bg(color::DEEP)
                        .border_1()
                        .border_color(if is_open { color::YOU } else { color::HAIR })
                        .pressable(Backing::Veil)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_popover(
                                Popover::Move(slot_i),
                                "Search species learnset…",
                                window,
                                cx,
                            );
                        }))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .type_style(text::SECONDARY, text::REGULAR, color::MUTE)
                                .child(format!("+ Move {}", slot_i + 1)),
                        )
                        .child(
                            div()
                                .type_style(text::PILL, text::REGULAR, color::MUTE)
                                .child("▾"),
                        ),
                );
            } else {
                chosen_count += 1;
                let info = self.catalog.move_info(mv_name);
                if let Some(m) = info
                    && !m.category.eq_ignore_ascii_case("status")
                    && !damaging_types.contains(&m.move_type)
                {
                    damaging_types.push(m.move_type.clone());
                }
                let cat_short = info
                    .map(|m| match m.category.as_str() {
                        "Physical" => "Phys".to_string(),
                        "Special" => "Spec".to_string(),
                        other => other.to_string(),
                    })
                    .unwrap_or_else(|| "—".to_string());
                let bp = info
                    .map(|m| {
                        if m.base_power > 0 {
                            m.base_power.to_string()
                        } else {
                            "—".into()
                        }
                    })
                    .unwrap_or_else(|| "—".into());
                let acc = info
                    .and_then(|m| m.accuracy)
                    .map(|a| format!("{a}%"))
                    .unwrap_or_else(|| "—".into());
                let pp = info
                    .and_then(|m| m.pp)
                    .map(|p| format!("{p} PP"))
                    .unwrap_or_default();
                let desc = info.map(|m| m.short_desc.as_str()).unwrap_or("");

                moves_stack = moves_stack.child(
                    div()
                        .id(("builder-move", slot_i))
                        .px(space::S5)
                        .py(space::S3)
                        .rounded(radius::CROP)
                        .bg(color::DEEP)
                        .border_1()
                        .border_color(if is_open { color::YOU } else { color::HAIR })
                        .pressable(Backing::Veil)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_popover(
                                Popover::Move(slot_i),
                                "Search species learnset…",
                                window,
                                cx,
                            );
                        }))
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(space::S3)
                                .child(
                                    div()
                                        .type_style(text::SECONDARY, text::STRONG, color::TEXT)
                                        .child(mv_name.to_string()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(space::S2)
                                        .type_style(text::PILL, text::REGULAR, color::SOFT)
                                        .when_some(info, |el, m| {
                                            el.child(TypeChip::new(m.move_type.clone()))
                                        })
                                        .child("·")
                                        .child(cat_short)
                                        .child("·")
                                        .child(bp)
                                        .child("·")
                                        .child(acc)
                                        .when(!pp.is_empty(), |el| el.child("·").child(pp))
                                        .child(
                                            div()
                                                .type_style(text::PILL, text::REGULAR, color::MUTE)
                                                .child("▾"),
                                        ),
                                ),
                        )
                        .when(!desc.is_empty(), |el| {
                            el.child(
                                div()
                                    .type_style(text::PILL, text::REGULAR, color::MUTE)
                                    .child(desc.to_string()),
                            )
                        }),
                );
            }
        }

        // Popular spreads strip
        let format_label = if self.doubles {
            "Champions Doubles"
        } else {
            "Champions Singles"
        };
        let mut spreads_row = div().flex().flex_wrap().gap(space::S2);
        for (idx, p) in extras.popular_spreads.iter().take(3).enumerate() {
            let p_clone = p.clone();
            let active = member
                .nature
                .as_deref()
                .is_some_and(|n| n.eq_ignore_ascii_case(&p.nature))
                && member.sps == p.sps;
            spreads_row = spreads_row.child(
                div()
                    .id(("spread-preset", idx))
                    .px(space::S3)
                    .py(space::S1)
                    .rounded(radius::PILL)
                    .bg(if active { color::YOU_TINT } else { color::DEEP })
                    .border_1()
                    .border_color(if active { color::YOU } else { color::HAIR })
                    .pressable(Backing::Veil)
                    .type_style(
                        px(10.5),
                        if active { text::STRONG } else { text::REGULAR },
                        if active { color::YOU } else { color::SOFT },
                    )
                    .child(format_spread_chip(p))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(m) = this.members.get_mut(this.slot) {
                            m.nature = Some(p_clone.nature.clone());
                            m.sps = p_clone.sps;
                        }
                        cx.notify();
                    })),
            );
        }

        // Move coverage box
        let (hits_2x, walled) = self.catalog.typechart.coverage(&damaging_types);
        let coverage_box = div()
            .flex()
            .flex_col()
            .gap(space::S3)
            .px(space::S5)
            .py(space::S4)
            .rounded(radius::EVENT)
            .bg(color::DEEP)
            .border_1()
            .border_color(color::HAIR)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .type_style(text::CAPTION, text::STRONG, color::TEXT)
                            .child("Move coverage"),
                    )
                    .child(
                        div()
                            .type_style(text::PILL, text::REGULAR, color::SOFT)
                            .child(if damaging_types.is_empty() {
                                "No attacking moves".into()
                            } else {
                                damaging_types.join(" · ")
                            }),
                    ),
            )
            .when(!damaging_types.is_empty(), |el| {
                el.child(matchup_row(
                    &format!("Hits 2× ({})", hits_2x.len()),
                    hits_2x
                        .into_iter()
                        .map(|t| matchup_pill(&t, None, None, color::VEIL, None, color::SOFT)),
                ))
                .child(if walled.is_empty() {
                    div()
                        .flex()
                        .items_center()
                        .gap(space::S3)
                        .child(
                            div()
                                .w(px(76.))
                                .flex_none()
                                .type_style(text::PILL, text::REGULAR, color::MUTE)
                                .child("Walled by"),
                        )
                        .child(
                            div()
                                .px(space::S3)
                                .py(px(2.))
                                .rounded(radius::PILL)
                                .bg(color::OK_WASH)
                                .border_1()
                                .border_color(color::OK_EDGE)
                                .type_style(text::PILL, text::STRONG, color::HP_OK)
                                .child("None"),
                        )
                        .child(
                            div()
                                .type_style(text::PILL, text::REGULAR, color::HP_OK)
                                .child("Hits every single type at least neutrally"),
                        )
                        .into_any_element()
                } else {
                    matchup_row(
                        &format!("Resisted ({})", walled.len()),
                        walled.into_iter().map(|t| {
                            matchup_pill(
                                &t,
                                None,
                                None,
                                color::LOW_WASH,
                                Some(color::LOW_EDGE),
                                color::HP_LOW,
                            )
                        }),
                    )
                    .into_any_element()
                })
            });

        div()
            .id("builder-right-card")
            .w(px(520.))
            .flex_none()
            .min_h_0()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(space::S4)
            .px(space::S9)
            .py(space::S7)
            .rounded(radius::PANEL)
            .bg(color::VEIL)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pb(space::S4)
                    .border_b_1()
                    .border_color(color::HAIR)
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(space::S3)
                            .child(
                                div()
                                    .type_style(text::LABEL, text::STRONG, color::TEXT)
                                    .child("Loadout"),
                            )
                            .child(
                                div()
                                    .type_style(text::PILL, text::REGULAR, color::MUTE)
                                    .child("Shared across forms"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(space::S2)
                            .child(
                                div()
                                    .id("builder-paste-set-btn")
                                    .h(px(30.))
                                    .px(space::S4)
                                    .rounded(radius::PILL)
                                    .bg(if self.popover == Some(Popover::PasteSet) {
                                        color::YOU_TINT
                                    } else {
                                        color::VEIL_2
                                    })
                                    .border_1()
                                    .border_color(if self.popover == Some(Popover::PasteSet) {
                                        color::YOU
                                    } else {
                                        color::HAIR
                                    })
                                    .pressable(Backing::Raised)
                                    .flex()
                                    .items_center()
                                    .gap(space::S2)
                                    .type_style(
                                        text::PILL,
                                        text::STRONG,
                                        if self.popover == Some(Popover::PasteSet) {
                                            color::YOU
                                        } else {
                                            color::SOFT
                                        },
                                    )
                                    .child("Paste set")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_popover(Popover::PasteSet, "", window, cx);
                                    })),
                            )
                            .child(
                                div()
                                    .id("builder-smogon-sets-btn")
                                    .h(px(30.))
                                    .px(space::S4)
                                    .rounded(radius::PILL)
                                    .bg(if self.popover == Some(Popover::SmogonSets) {
                                        color::YOU_TINT
                                    } else {
                                        color::VEIL_2
                                    })
                                    .border_1()
                                    .border_color(if self.popover == Some(Popover::SmogonSets) {
                                        color::YOU
                                    } else {
                                        color::HAIR
                                    })
                                    .pressable(Backing::Raised)
                                    .flex()
                                    .items_center()
                                    .gap(space::S2)
                                    .type_style(
                                        text::PILL,
                                        text::STRONG,
                                        if self.popover == Some(Popover::SmogonSets) {
                                            color::YOU
                                        } else {
                                            color::SOFT
                                        },
                                    )
                                    .child("Load Smogon set ▾")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_popover(Popover::SmogonSets, "", window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(space::S1)
                    .child(
                        div()
                            .pl(space::S1)
                            .type_style(text::PILL, text::REGULAR, color::SOFT)
                            .child("Held item"),
                    )
                    .child(
                        div()
                            .id("builder-item-btn")
                            .h(px(36.))
                            .px(space::S5)
                            .rounded(radius::CROP)
                            .bg(color::DEEP)
                            .border_1()
                            .border_color(if self.popover == Some(Popover::Item) {
                                color::YOU
                            } else {
                                color::HAIR
                            })
                            .pressable(Backing::Veil)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_popover(
                                    Popover::Item,
                                    "Search Champions held items…",
                                    window,
                                    cx,
                                );
                            }))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .type_style(
                                        text::SECONDARY,
                                        text::STRONG,
                                        if member.item.is_some() {
                                            color::TEXT
                                        } else {
                                            color::MUTE
                                        },
                                    )
                                    .child(item_name.to_string()),
                            )
                            .child(
                                div()
                                    .type_style(text::PILL, text::REGULAR, color::MUTE)
                                    .child("▾"),
                            ),
                    )
                    .when(!item_desc.is_empty(), |el| {
                        el.child(
                            div()
                                .pl(space::S1)
                                .type_style(text::PILL, text::REGULAR, color::MUTE)
                                .child(item_desc.to_string()),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .child(
                        div()
                            .type_style(text::LABEL, text::STRONG, color::TEXT)
                            .child("Moves"),
                    )
                    .child(
                        div()
                            .type_style(text::PILL, text::REGULAR, color::SOFT)
                            .child(format!("from {}'s Champions learnset", member.species)),
                    ),
            )
            .child(moves_stack)
            .when(!extras.popular_spreads.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(space::S2)
                        .pt(space::S3)
                        .border_t_1()
                        .border_color(color::HAIR)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .type_style(text::PILL, text::REGULAR, color::SOFT)
                                .child("Popular spreads")
                                .child(format_label),
                        )
                        .child(spreads_row),
                )
            })
            .child(coverage_box)
            .child(
                div()
                    .mt_auto()
                    .pt(space::S3)
                    .border_t_1()
                    .border_color(color::HAIR)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .type_style(text::PILL, text::REGULAR, color::SOFT)
                            .child(format!("{chosen_count} / 4 moves · Champions legal")),
                    )
                    .child(
                        div()
                            .id("builder-clear-moves")
                            .pressable(Backing::Clear)
                            .px(space::S2)
                            .rounded(radius::PILL)
                            .type_style(text::PILL, text::REGULAR, color::SOFT)
                            .child("Clear moves")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(m) = this.members.get_mut(this.slot) {
                                    m.moves.clear();
                                }
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    fn paste_stage(&self, cx: &mut Context<Self>) -> Div {
        let preview = match &self.paste_check {
            None => div()
                .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                .child("Paste a Showdown team export on the left to preview it here."),
            Some(Ok(members)) => div()
                .flex()
                .flex_col()
                .gap(space::S3)
                .child(
                    div()
                        .type_style(text::CAPTION, text::STRONG, color::HP_OK)
                        .child(format!(
                            "{} members parsed — ready to save or edit visually",
                            members.len()
                        )),
                )
                .children(members.iter().map(|m| {
                    let sp = if m.species.is_empty() {
                        m.title.split(" @ ").next().unwrap_or("").to_string()
                    } else {
                        m.species.clone()
                    };
                    div()
                        .flex()
                        .items_start()
                        .gap(space::S4)
                        .px(space::S4)
                        .py(space::S3)
                        .rounded(radius::EVENT)
                        .bg(color::DEEP)
                        .child(MemberChip::new(Some(sp)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .type_style(text::SECONDARY, text::STRONG, color::TEXT)
                                        .child(m.title.clone()),
                                )
                                .child(
                                    div()
                                        .type_style(text::PILL, text::REGULAR, color::SOFT)
                                        .child(m.line.clone()),
                                ),
                        )
                })),
            Some(Err(err)) => div()
                .px(space::S4)
                .py(space::S3)
                .rounded(radius::CROP)
                .bg(color::LOW_WASH)
                .border_1()
                .border_color(color::LOW_EDGE)
                .type_style(text::CAPTION, text::REGULAR, color::HP_LOW)
                .child(err.clone()),
        };

        let _ = cx;
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .gap(space::S7)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .p(space::S7)
                    .rounded(radius::PANEL)
                    .bg(color::VEIL)
                    .flex()
                    .flex_col()
                    .gap(space::S4)
                    .child(
                        div()
                            .type_style(text::LABEL, text::STRONG, color::TEXT)
                            .child("Showdown export"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .p(space::S5)
                            .rounded(radius::EVENT)
                            .bg(color::DEEP)
                            .border_1()
                            .border_color(color::HAIR)
                            .text_size(text::SECONDARY)
                            .child(
                                Textarea::new(&self.paste)
                                    .appearance(false)
                                    .flex_1()
                                    .h_full(),
                            ),
                    ),
            )
            .child(
                div()
                    .id("paste-preview")
                    .w(px(420.))
                    .flex_none()
                    .p(space::S7)
                    .rounded(radius::PANEL)
                    .bg(color::VEIL)
                    .overflow_y_scrollbar()
                    .child(preview),
            )
    }

    fn popover_overlay(
        &self,
        which: Popover,
        member: &BuilderMember,
        extras: &SpeciesBuilderExtras,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = self.popover_search.read(cx).value().trim().to_lowercase();
        let search_box = div()
            .h(px(34.))
            .px(space::S4)
            .rounded(px(10.))
            .bg(color::NIGHT)
            .border_1()
            .border_color(color::YOU_EDGE)
            .flex()
            .items_center()
            .text_size(text::CAPTION)
            .child(Input::new(&self.popover_search).appearance(false));

        let card_content: Div = match which {
            Popover::Species => {
                let q_clean = query.replace("mega ", "").trim().to_string();
                let list: Vec<&DexSpeciesInfo> = self
                    .catalog
                    .species
                    .iter()
                    .filter(|s| !s.battle_only)
                    .filter(|s| {
                        query.is_empty()
                            || s.name.to_lowercase().contains(&query)
                            || (!q_clean.is_empty()
                                && s.mega_count > 0
                                && s.name.to_lowercase().contains(&q_clean))
                    })
                    .take(40)
                    .collect();
                div()
                    .w(px(440.))
                    .flex()
                    .flex_col()
                    .gap(space::S3)
                    .child(search_box)
                    .child(
                        div()
                            .id("pop-species-list")
                            .max_h(px(360.))
                            .overflow_y_scrollbar()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .children(list.into_iter().enumerate().map(|(i, sp)| {
                                let selected = sp.name.eq_ignore_ascii_case(&member.species);
                                let name = sp.name.clone();
                                let sprite = species_picture(&sp.name, cx);
                                let mega_tag = match sp.mega_count {
                                    0 => None,
                                    1 => Some("Mega".to_string()),
                                    n => Some(format!("{n} Megas")),
                                };
                                div()
                                    .id(("pop-sp", i))
                                    .px(space::S4)
                                    .py(space::S2)
                                    .rounded(px(10.))
                                    .bg(if selected {
                                        color::YOU_TINT
                                    } else {
                                        color::DEEP
                                    })
                                    .when(selected, |el| {
                                        el.border_1().border_color(color::YOU_EDGE)
                                    })
                                    .pressable(Backing::Veil)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.set_species(name.clone(), window, cx);
                                    }))
                                    .flex()
                                    .items_center()
                                    .gap(space::S3)
                                    .child(match sprite {
                                        Some(p) => picture(&p, px(28.)).into_any_element(),
                                        None => MemberChip::new(Some(sp.name.clone()))
                                            .into_any_element(),
                                    })
                                    .child(
                                        div()
                                            .type_style(text::SECONDARY, text::STRONG, color::TEXT)
                                            .child(sp.name.clone()),
                                    )
                                    .when_some(mega_tag, |el, tag| {
                                        el.child(
                                            div()
                                                .px(space::S2)
                                                .py(px(1.))
                                                .rounded(radius::PILL)
                                                .bg(color::CHECK_WASH)
                                                .type_style(px(10.), text::STRONG, color::CHECK)
                                                .child(tag),
                                        )
                                    })
                                    .child(div().flex_1())
                                    .children(sp.types.iter().map(|t| TypeChip::new(t.clone())))
                                    .child(
                                        div()
                                            .w(px(54.))
                                            .flex()
                                            .justify_end()
                                            .type_style(text::PILL, text::REGULAR, color::SOFT)
                                            .child(format!("BST {}", sp.bst())),
                                    )
                            })),
                    )
            }
            Popover::Nature { for_compare } => {
                let current = if for_compare {
                    self.compare
                        .as_ref()
                        .map(|c| c.nature.as_str())
                        .unwrap_or("Serious")
                } else {
                    member.nature.as_deref().unwrap_or("Serious")
                };
                let matches: Vec<_> = NATURES
                    .iter()
                    .filter(|(n, up, dn)| {
                        if query.is_empty() {
                            return true;
                        }
                        if n.to_lowercase().contains(&query) {
                            return true;
                        }
                        if let Some(u) = up
                            && (STAT_LABELS[*u].to_lowercase().contains(&query)
                                || STAT_LONG_LABELS[*u].to_lowercase().contains(&query))
                        {
                            return true;
                        }
                        if let Some(d) = dn
                            && (STAT_LABELS[*d].to_lowercase().contains(&query)
                                || STAT_LONG_LABELS[*d].to_lowercase().contains(&query))
                        {
                            return true;
                        }
                        false
                    })
                    .collect();
                div()
                    .w(px(340.))
                    .flex()
                    .flex_col()
                    .gap(space::S3)
                    .child(search_box)
                    .child(
                        div()
                            .id("pop-nature-list")
                            .max_h(px(340.))
                            .overflow_y_scrollbar()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children(matches.into_iter().enumerate().map(|(i, &(n, up, dn))| {
                                let on = n.eq_ignore_ascii_case(current);
                                div()
                                    .id(("pop-nat", i))
                                    .px(space::S4)
                                    .py(space::S2)
                                    .rounded(px(10.))
                                    .bg(if on { color::YOU_TINT } else { color::DEEP })
                                    .when(on, |el| el.border_1().border_color(color::YOU_EDGE))
                                    .pressable(Backing::Veil)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if for_compare {
                                            if let Some(c) = this.compare.as_mut() {
                                                c.nature = n.to_string();
                                            }
                                        } else if let Some(m) = this.members.get_mut(this.slot) {
                                            m.nature = Some(n.to_string());
                                        }
                                        this.popover = None;
                                        cx.notify();
                                    }))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .type_style(text::SECONDARY, text::STRONG, color::TEXT)
                                            .child(n),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(space::S3)
                                            .when_some(up, |el, u| {
                                                el.child(
                                                    div()
                                                        .type_style(
                                                            text::PILL,
                                                            text::STRONG,
                                                            color::HP_OK,
                                                        )
                                                        .child(format!("+{}", STAT_LABELS[u])),
                                                )
                                            })
                                            .when_some(dn, |el, d| {
                                                el.child(
                                                    div()
                                                        .type_style(
                                                            text::PILL,
                                                            text::STRONG,
                                                            color::HP_LOW,
                                                        )
                                                        .child(format!("−{}", STAT_LABELS[d])),
                                                )
                                            })
                                            .when(up.is_none(), |el| {
                                                el.child(
                                                    div()
                                                        .type_style(
                                                            text::PILL,
                                                            text::REGULAR,
                                                            color::MUTE,
                                                        )
                                                        .child("Neutral"),
                                                )
                                            })
                                            .when(on, |el| {
                                                el.child(
                                                    div()
                                                        .type_style(
                                                            text::CAPTION,
                                                            text::STRONG,
                                                            color::YOU,
                                                        )
                                                        .child("✓"),
                                                )
                                            }),
                                    )
                            })),
                    )
            }
            Popover::Item => {
                let mega_stones = self.catalog.mega_stones_for(&member.species);
                let pop_ids: Vec<String> = extras
                    .popular_items
                    .iter()
                    .map(|(id, _)| id.clone())
                    .collect();
                let mut rows = div()
                    .id("pop-item-list")
                    .max_h(px(380.))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(px(3.));

                if query.is_empty() && member.item.is_some() {
                    rows = rows.child(
                        div()
                            .id("pop-item-none")
                            .px(space::S4)
                            .py(space::S2)
                            .rounded(px(10.))
                            .pressable(Backing::Veil)
                            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                            .child("No held item (clear)")
                            .on_click(cx.listener(|this, _, _, cx| this.set_item(None, cx))),
                    );
                }

                // Pinned Mega Stones for this species
                let matching_megas: Vec<_> = mega_stones
                    .iter()
                    .filter(|it| query.is_empty() || it.name.to_lowercase().contains(&query))
                    .collect();
                if !matching_megas.is_empty() {
                    rows = rows.child(
                        div()
                            .px(space::S3)
                            .pt(space::S1)
                            .type_style(px(10.), text::STRONG, color::MUTE)
                            .child(format!("Mega Stones for {}", member.species)),
                    );
                    for (i, it) in matching_megas.into_iter().enumerate() {
                        let on = member.item.as_deref() == Some(it.name.as_str());
                        let name = it.name.clone();
                        let target_form = it
                            .mega_for
                            .iter()
                            .find(|(b, _)| dex_id(b) == dex_id(&member.species))
                            .map(|(_, f)| format!("→ {}", f.replace('-', " ")));
                        rows = rows.child(item_picker_row(
                            ("pop-mega-item", i),
                            &it.name,
                            &it.short_desc,
                            target_form.as_deref(),
                            on,
                            cx.listener(move |this, _, _, cx| {
                                this.set_item(Some(name.clone()), cx);
                            }),
                        ));
                    }
                }

                // Popular + all remaining Champions items
                let mut rest: Vec<_> = self
                    .catalog
                    .items
                    .iter()
                    .filter(|it| {
                        !mega_stones.iter().any(|m| m.id == it.id)
                            && (query.is_empty() || it.name.to_lowercase().contains(&query))
                    })
                    .collect();
                rest.sort_by_key(|it| {
                    let pop_pos = pop_ids
                        .iter()
                        .position(|p| p == &it.id)
                        .unwrap_or(usize::MAX);
                    (pop_pos, it.mega_for.is_empty().not_flag(), it.name.as_str())
                });
                if !rest.is_empty() {
                    rows = rows.child(
                        div()
                            .px(space::S3)
                            .pt(space::S2)
                            .type_style(px(10.), text::STRONG, color::MUTE)
                            .child(if query.is_empty() {
                                "Popular & Champions held items"
                            } else {
                                "Matching items"
                            }),
                    );
                    for (i, it) in rest.into_iter().take(45).enumerate() {
                        let on = member.item.as_deref() == Some(it.name.as_str());
                        let name = it.name.clone();
                        rows = rows.child(item_picker_row(
                            ("pop-item", i),
                            &it.name,
                            &it.short_desc,
                            None,
                            on,
                            cx.listener(move |this, _, _, cx| {
                                this.set_item(Some(name.clone()), cx);
                            }),
                        ));
                    }
                }

                div()
                    .w(px(480.))
                    .flex()
                    .flex_col()
                    .gap(space::S3)
                    .child(search_box)
                    .child(rows)
            }
            Popover::Move(slot_i) => {
                let current_mv = member.moves.get(slot_i).map(String::as_str).unwrap_or("");
                let pop_map: std::collections::HashMap<&str, f64> = extras
                    .popular_moves
                    .iter()
                    .map(|(id, share)| (id.as_str(), *share))
                    .collect();
                let mut candidate_moves: Vec<_> = if extras.learnset.is_empty() {
                    self.catalog.moves.iter().collect()
                } else {
                    extras
                        .learnset
                        .iter()
                        .filter_map(|id| self.catalog.move_info(id))
                        .collect()
                };
                candidate_moves.retain(|m| {
                    query.is_empty()
                        || m.name.to_lowercase().contains(&query)
                        || m.move_type.to_lowercase().contains(&query)
                });
                candidate_moves.sort_by(|a, b| {
                    let pa = pop_map.get(a.id.as_str()).copied().unwrap_or(-1.0);
                    let pb = pop_map.get(b.id.as_str()).copied().unwrap_or(-1.0);
                    pb.total_cmp(&pa).then_with(|| a.name.cmp(&b.name))
                });

                let mut rows = div()
                    .id("pop-move-list")
                    .max_h(px(360.))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(px(3.));

                if query.is_empty() && !current_mv.is_empty() {
                    rows = rows.child(
                        div()
                            .id("pop-move-clear")
                            .px(space::S4)
                            .py(space::S2)
                            .rounded(px(10.))
                            .pressable(Backing::Veil)
                            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                            .child("Clear this move slot")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_move(slot_i, None, cx);
                            })),
                    );
                }

                for (i, mv) in candidate_moves.into_iter().take(50).enumerate() {
                    let is_cur = mv.name.eq_ignore_ascii_case(current_mv);
                    let other_slot = member
                        .moves
                        .iter()
                        .enumerate()
                        .find(|(idx, n)| *idx != slot_i && n.eq_ignore_ascii_case(&mv.name))
                        .map(|(idx, _)| idx + 1);
                    let usage_pct = pop_map
                        .get(mv.id.as_str())
                        .filter(|&&s| s >= 0.01)
                        .map(|&s| format!("{}%", (s * 100.0).round() as u32));
                    let name = mv.name.clone();
                    let cat = match mv.category.as_str() {
                        "Physical" => "Phys".to_string(),
                        "Special" => "Spec".to_string(),
                        other => other.to_string(),
                    };
                    let bp = if mv.base_power > 0 {
                        mv.base_power.to_string()
                    } else {
                        "—".into()
                    };
                    let acc = mv
                        .accuracy
                        .map(|a| format!("{a}%"))
                        .unwrap_or_else(|| "—".into());

                    rows = rows.child(
                        div()
                            .id(("pop-mv", i))
                            .px(space::S4)
                            .py(space::S2)
                            .rounded(px(10.))
                            .bg(if is_cur { color::YOU_TINT } else { color::DEEP })
                            .when(is_cur, |el| el.border_1().border_color(color::YOU_EDGE))
                            .pressable(Backing::Veil)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_move(slot_i, Some(name.clone()), cx);
                            }))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(space::S2)
                                    .child(
                                        div()
                                            .type_style(text::CAPTION, text::STRONG, color::TEXT)
                                            .child(mv.name.clone()),
                                    )
                                    .when_some(other_slot, |el, s| {
                                        el.child(
                                            div()
                                                .px(space::S2)
                                                .py(px(1.))
                                                .rounded(radius::PILL)
                                                .bg(color::VEIL_2)
                                                .type_style(px(9.5), text::REGULAR, color::SOFT)
                                                .child(format!("Slot {s}")),
                                        )
                                    })
                                    .when_some(usage_pct, |el, pct| {
                                        el.child(
                                            div()
                                                .type_style(px(10.), text::REGULAR, color::MUTE)
                                                .child(pct),
                                        )
                                    })
                                    .child(div().flex_1())
                                    .child(TypeChip::new(mv.move_type.clone()))
                                    .child(
                                        div()
                                            .w(px(38.))
                                            .type_style(text::PILL, text::REGULAR, color::SOFT)
                                            .child(cat),
                                    )
                                    .child(
                                        div()
                                            .w(px(30.))
                                            .flex()
                                            .justify_end()
                                            .type_style(text::PILL, text::REGULAR, color::SOFT)
                                            .child(bp),
                                    )
                                    .child(
                                        div()
                                            .w(px(34.))
                                            .flex()
                                            .justify_end()
                                            .type_style(text::PILL, text::REGULAR, color::SOFT)
                                            .child(acc),
                                    )
                                    .when(is_cur, |el| {
                                        el.child(
                                            div()
                                                .type_style(text::CAPTION, text::STRONG, color::YOU)
                                                .child("✓"),
                                        )
                                    }),
                            )
                            .when(!mv.short_desc.is_empty(), |el| {
                                el.child(
                                    div()
                                        .type_style(px(10.5), text::REGULAR, color::MUTE)
                                        .child(mv.short_desc.clone()),
                                )
                            }),
                    );
                }

                div()
                    .w(px(540.))
                    .flex()
                    .flex_col()
                    .gap(space::S3)
                    .child(search_box)
                    .child(rows)
            }
            Popover::SmogonSets => {
                let mut rows = div()
                    .id("pop-sets-list")
                    .max_h(px(400.))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(space::S2);
                if extras.sample_sets.is_empty() {
                    rows = rows.child(
                        div()
                            .p(space::S4)
                            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                            .child(format!(
                                "No Smogon sample sets cached for {}.",
                                member.species
                            )),
                    );
                } else {
                    for (i, set) in extras.sample_sets.iter().enumerate() {
                        let set_clone = set.clone();
                        let meta_parts: Vec<String> =
                            [set.item.clone(), set.ability.clone(), set.nature.clone()]
                                .into_iter()
                                .flatten()
                                .collect();
                        let sp_str = format!(
                            "{}/{}/{}/{}/{}/{}",
                            set.sps[0], set.sps[1], set.sps[2], set.sps[3], set.sps[4], set.sps[5]
                        );
                        rows = rows.child(
                            div()
                                .id(("pop-set", i))
                                .px(space::S4)
                                .py(space::S3)
                                .rounded(radius::CROP)
                                .bg(color::DEEP)
                                .border_1()
                                .border_color(color::HAIR)
                                .pressable(Backing::Veil)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.apply_sample_set(&set_clone, cx);
                                }))
                                .flex()
                                .flex_col()
                                .gap(space::S2)
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(space::S2)
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(space::S2)
                                                .child(
                                                    div()
                                                        .type_style(
                                                            text::CAPTION,
                                                            text::STRONG,
                                                            color::TEXT,
                                                        )
                                                        .child(set.label.clone()),
                                                )
                                                .when_some(set.mega_badge.clone(), |el, badge| {
                                                    el.child(
                                                        div()
                                                            .px(space::S2)
                                                            .py(px(1.))
                                                            .rounded(radius::PILL)
                                                            .bg(color::CHECK_WASH)
                                                            .type_style(
                                                                px(9.5),
                                                                text::STRONG,
                                                                color::CHECK,
                                                            )
                                                            .child(badge),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .type_style(px(10.5), text::REGULAR, color::SOFT)
                                                .child(sp_str),
                                        ),
                                )
                                .child(
                                    div()
                                        .type_style(text::PILL, text::REGULAR, color::SOFT)
                                        .child(meta_parts.join(" · ")),
                                )
                                .child(div().flex().flex_wrap().gap(space::S2).children(
                                    set.moves.iter().map(|mv| {
                                        let t = self
                                            .catalog
                                            .move_info(mv)
                                            .map(|m| m.move_type.as_str())
                                            .unwrap_or("Normal");
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.))
                                            .px(space::S3)
                                            .py(px(2.))
                                            .rounded(radius::PILL)
                                            .bg(color::VEIL_2)
                                            .child(
                                                div()
                                                    .size(px(6.))
                                                    .rounded(radius::PILL)
                                                    .bg(color::type_dot(t)),
                                            )
                                            .child(
                                                div()
                                                    .type_style(
                                                        px(10.5),
                                                        text::REGULAR,
                                                        color::TEXT,
                                                    )
                                                    .child(mv.clone()),
                                            )
                                    }),
                                )),
                        );
                    }
                }
                div()
                    .w(px(520.))
                    .flex()
                    .flex_col()
                    .gap(space::S3)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .type_style(text::LABEL, text::STRONG, color::TEXT)
                                            .child(format!("Smogon sets for {}", member.species)),
                                    )
                                    .child(
                                        div()
                                            .type_style(text::PILL, text::REGULAR, color::MUTE)
                                            .child("Replaces item, ability, moves & spread"),
                                    ),
                            )
                            .child(
                                div()
                                    .px(space::S3)
                                    .py(px(2.))
                                    .rounded(radius::PILL)
                                    .bg(color::VEIL_2)
                                    .type_style(px(10.5), text::REGULAR, color::SOFT)
                                    .child(if self.doubles {
                                        "Doubles first"
                                    } else {
                                        "Singles first"
                                    }),
                            ),
                    )
                    .child(rows)
            }
            Popover::PasteSet => {
                let valid_member = match &self.mon_paste_check {
                    Some(Ok(m)) => Some(m.clone()),
                    _ => None,
                };
                let status_box = match &self.mon_paste_check {
                    None => div()
                        .px(space::S4)
                        .py(space::S3)
                        .rounded(radius::CROP)
                        .bg(color::VEIL)
                        .type_style(text::CAPTION, text::REGULAR, color::MUTE)
                        .child("Paste one Pokemon in Showdown format — species, item, ability, nature, SPs and moves are validated before import."),
                    Some(Err(err)) => div()
                        .px(space::S4)
                        .py(space::S3)
                        .rounded(radius::CROP)
                        .bg(color::LOW_WASH)
                        .border_1()
                        .border_color(color::LOW_EDGE)
                        .type_style(text::CAPTION, text::REGULAR, color::HP_LOW)
                        .child(err.clone()),
                    Some(Ok(m)) => {
                        let title = match &m.item {
                            Some(it) => format!("{} @ {it}", m.species),
                            None => m.species.clone(),
                        };
                        let mut meta = Vec::new();
                        if let Some(ab) = &m.ability {
                            meta.push(ab.clone());
                        }
                        if let Some(nat) = &m.nature {
                            meta.push(nat.clone());
                        }
                        if m.sps.iter().any(|&v| v > 0) {
                            meta.push(
                                m.sps
                                    .iter()
                                    .map(ToString::to_string)
                                    .collect::<Vec<_>>()
                                    .join("/"),
                            );
                        }
                        div()
                            .px(space::S4)
                            .py(space::S3)
                            .rounded(radius::CROP)
                            .bg(color::OK_WASH)
                            .border_1()
                            .border_color(color::OK_EDGE)
                            .flex()
                            .items_start()
                            .gap(space::S4)
                            .child(MemberChip::new(Some(m.species.clone())))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(space::S2)
                                            .child(
                                                div()
                                                    .type_style(
                                                        text::SECONDARY,
                                                        text::STRONG,
                                                        color::TEXT,
                                                    )
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .type_style(
                                                        px(10.5),
                                                        text::STRONG,
                                                        color::HP_OK,
                                                    )
                                                    .child("Valid Champions set ✓"),
                                            ),
                                    )
                                    .when(!meta.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .type_style(text::PILL, text::REGULAR, color::SOFT)
                                                .child(meta.join(" · ")),
                                        )
                                    })
                                    .when(!m.moves.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .gap(space::S1)
                                                .pt(px(2.))
                                                .children(m.moves.iter().map(|mv| {
                                                    let t = self
                                                        .catalog
                                                        .move_info(mv)
                                                        .map(|info| info.move_type.as_str())
                                                        .unwrap_or("Normal");
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(5.))
                                                        .px(space::S3)
                                                        .py(px(2.))
                                                        .rounded(radius::PILL)
                                                        .bg(color::DEEP)
                                                        .child(
                                                            div()
                                                                .size(px(6.))
                                                                .rounded(radius::PILL)
                                                                .bg(color::type_dot(t)),
                                                        )
                                                        .child(
                                                            div()
                                                                .type_style(
                                                                    px(10.5),
                                                                    text::REGULAR,
                                                                    color::TEXT,
                                                                )
                                                                .child(mv.clone()),
                                                        )
                                                })),
                                        )
                                    }),
                            )
                    }
                };

                div()
                    .w(px(520.))
                    .flex()
                    .flex_col()
                    .gap(space::S4)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .type_style(text::LABEL, text::STRONG, color::TEXT)
                                            .child("Paste a Pokemon set"),
                                    )
                                    .child(
                                        div()
                                            .type_style(text::PILL, text::REGULAR, color::MUTE)
                                            .child(format!(
                                                "Replaces slot {} ({})",
                                                self.slot + 1,
                                                member.species
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .id("pop-pasteset-close")
                                    .size(px(28.))
                                    .rounded(radius::PILL)
                                    .bg(color::VEIL_2)
                                    .pressable(Backing::Raised)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .type_style(text::CAPTION, text::STRONG, color::SOFT)
                                    .child("×")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.popover = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .h(px(200.))
                            .flex()
                            .flex_col()
                            .p(space::S4)
                            .rounded(radius::EVENT)
                            .bg(color::NIGHT)
                            .border_1()
                            .border_color(color::YOU_SOFT_EDGE)
                            .text_size(text::SECONDARY)
                            .child(
                                Textarea::new(&self.mon_paste)
                                    .appearance(false)
                                    .flex_1()
                                    .h_full(),
                            ),
                    )
                    .child(status_box)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(space::S3)
                            .child(
                                Button::new("pop-pasteset-clip", "Paste clipboard")
                                    .compact()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(clip) = cx.read_from_clipboard()
                                            && let Some(text) = clip.text()
                                        {
                                            this.mon_paste_check = this.validate_mon_paste(&text);
                                            this.mon_paste.update(cx, |s, cx| {
                                                s.set_value(text, window, cx);
                                            });
                                            cx.notify();
                                        }
                                    })),
                            )
                            .child(div().flex_1())
                            .child(
                                Button::new("pop-pasteset-cancel", "Cancel")
                                    .compact()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.popover = None;
                                        cx.notify();
                                    })),
                            )
                            .child(if let Some(valid) = valid_member {
                                Button::new("pop-pasteset-import", "Import set")
                                    .primary()
                                    .compact()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.apply_mon_paste(valid.clone(), window, cx);
                                    }))
                                    .into_any_element()
                            } else {
                                div()
                                    .h(px(34.))
                                    .px(space::S5)
                                    .rounded(radius::PILL)
                                    .bg(color::VEIL_2)
                                    .flex()
                                    .items_center()
                                    .type_style(text::SECONDARY, text::STRONG, color::MUTE)
                                    .child("Import set")
                                    .into_any_element()
                            }),
                    )
            }
        };

        // Centred anchored modal-like popover over a transparent click-to-dismiss scrim
        div()
            .id("builder-popover-scrim")
            .absolute()
            .inset_0()
            .bg(color::SCRIM)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.popover = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("builder-popover-card")
                    .p(space::S5)
                    .rounded(px(20.))
                    .bg(color::DEEP)
                    .border_1()
                    .border_color(color::HAIR)
                    .shadow(vec![glow::lifted(color::NIGHT)])
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(card_content),
            )
            .into_any_element()
    }

    fn typechart_modal(
        &self,
        active_sp: Option<&DexSpeciesInfo>,
        ability: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chart = &self.catalog.typechart;
        let active_name = active_sp.map(|s| s.name.as_str()).unwrap_or("Pokemon");
        let active_types: Vec<String> = active_sp.map(|s| s.types.clone()).unwrap_or_default();
        let highlight_cols: Vec<usize> = if self.typechart_highlight {
            active_types.iter().filter_map(|t| chart.index(t)).collect()
        } else {
            Vec::new()
        };

        let abbr = |t: &str| t.chars().take(3).collect::<String>();

        // Header row
        let mut header = div().flex().items_center().gap(px(3.)).child(
            div()
                .w(px(58.))
                .flex_none()
                .type_style(px(10.), text::REGULAR, color::MUTE)
                .child("Atk \\ Def"),
        );
        for (col_i, t) in chart.types.iter().enumerate() {
            let hi = highlight_cols.contains(&col_i);
            header = header.child(
                div()
                    .w(px(44.))
                    .py(px(4.))
                    .rounded(px(8.))
                    .when(hi, |el| {
                        el.bg(color::YOU_TINT)
                            .border_1()
                            .border_color(color::YOU_EDGE)
                    })
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        div()
                            .size(px(6.))
                            .rounded(radius::PILL)
                            .bg(color::type_dot(t)),
                    )
                    .child(
                        div()
                            .type_style(
                                px(10.5),
                                text::STRONG,
                                if hi { color::YOU } else { color::SOFT },
                            )
                            .child(abbr(t)),
                    ),
            );
        }

        let mut grid = div().flex().flex_col().gap(px(3.)).child(header);
        for (atk_i, atk_t) in chart.types.iter().enumerate() {
            let mut row = div().flex().items_center().gap(px(3.)).child(
                div()
                    .w(px(58.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(
                        div()
                            .size(px(6.))
                            .rounded(radius::PILL)
                            .bg(color::type_dot(atk_t)),
                    )
                    .child(
                        div()
                            .type_style(px(10.5), text::STRONG, color::TEXT)
                            .child(abbr(atk_t)),
                    ),
            );
            for (def_i, _) in chart.types.iter().enumerate() {
                let eff = chart
                    .matrix
                    .get(atk_i)
                    .and_then(|r| r.get(def_i))
                    .copied()
                    .unwrap_or(1.0);
                let hi = highlight_cols.contains(&def_i);
                let (label, bg, fg) = if eff >= 2.0 {
                    ("2×", color::OK_WASH, color::HP_OK)
                } else if eff == 0.0 {
                    ("0", color::VEIL_2, color::SOFT)
                } else if eff < 1.0 {
                    ("½", color::LOW_WASH, color::HP_LOW)
                } else {
                    (
                        "·",
                        if hi { color::YOU_TINT } else { color::NIGHT },
                        color::MUTE,
                    )
                };
                row = row.child(
                    div()
                        .w(px(44.))
                        .h(px(22.))
                        .rounded(px(6.))
                        .bg(bg)
                        .when(hi, |el| el.border_1().border_color(color::YOU_SOFT_EDGE))
                        .flex()
                        .items_center()
                        .justify_center()
                        .type_style(px(10.5), text::STRONG, fg)
                        .child(label),
                );
            }
            grid = grid.child(row);
        }

        // Combined summary strip for the active form
        let def = chart.defense(&active_types, ability);
        let mut summary = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(space::S2)
            .child(
                div()
                    .type_style(text::PILL, text::REGULAR, color::SOFT)
                    .child(format!("{active_name} combined:")),
            );
        for (t, m, note) in def.iter().filter(|(_, m, _)| *m > 1.0) {
            let x4 = *m >= 4.0;
            summary = summary.child(matchup_pill(
                t,
                Some(if x4 { "4×" } else { "2×" }),
                note.as_deref(),
                if x4 {
                    color::LOW_STRONG_WASH
                } else {
                    color::LOW_WASH
                },
                Some(if x4 {
                    color::LOW_STRONG_EDGE
                } else {
                    color::LOW_EDGE
                }),
                color::HP_LOW,
            ));
        }
        for (t, _, note) in def.iter().filter(|(_, m, _)| *m == 0.0) {
            summary = summary.child(matchup_pill(
                t,
                Some("0×"),
                note.as_deref(),
                color::YOU_TINT,
                Some(color::YOU_SOFT_EDGE),
                color::YOU,
            ));
        }
        let resists: Vec<String> = def
            .iter()
            .filter(|(_, m, _)| *m > 0.0 && *m < 1.0)
            .map(|(t, _, _)| t.clone())
            .collect();
        if !resists.is_empty() {
            summary = summary.child(
                div()
                    .type_style(text::PILL, text::REGULAR, color::SOFT)
                    .child(format!("½ {}", resists.join(" · "))),
            );
        }

        div()
            .id("typechart-scrim")
            .absolute()
            .inset_0()
            .bg(color::SCRIM)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.typechart_open = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("typechart-modal")
                    .p(space::S8)
                    .rounded(radius::PANEL)
                    .bg(color::DEEP)
                    .border_1()
                    .border_color(color::HAIR)
                    .shadow(vec![glow::lifted(color::NIGHT)])
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .flex()
                    .flex_col()
                    .gap(space::S4)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(space::S6)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(space::S5)
                                    .child(
                                        div()
                                            .type_style(text::TITLE, text::STRONG, color::TEXT)
                                            .child("Type chart"),
                                    )
                                    .child(legend_pill(
                                        "2×",
                                        "Super effective",
                                        color::OK_WASH,
                                        color::HP_OK,
                                    ))
                                    .child(legend_pill(
                                        "½",
                                        "Not very effective",
                                        color::LOW_WASH,
                                        color::HP_LOW,
                                    ))
                                    .child(legend_pill("0", "Immune", color::VEIL_2, color::SOFT)),
                            )
                            .child(
                                div()
                                    .id("typechart-close")
                                    .size(px(30.))
                                    .rounded(radius::PILL)
                                    .bg(color::VEIL_2)
                                    .pressable(Backing::Raised)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .type_style(text::LABEL, text::STRONG, color::SOFT)
                                    .child("×")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.typechart_open = false;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .px(space::S4)
                                    .py(space::S1)
                                    .rounded(radius::PILL)
                                    .bg(color::VEIL)
                                    .type_style(text::PILL, text::STRONG, color::SOFT)
                                    .child("Attacking ↓ / Defending →"),
                            )
                            .child(
                                div()
                                    .id("typechart-highlight-toggle")
                                    .px(space::S4)
                                    .py(space::S1)
                                    .rounded(radius::PILL)
                                    .bg(if self.typechart_highlight {
                                        color::YOU_TINT
                                    } else {
                                        color::VEIL_2
                                    })
                                    .border_1()
                                    .border_color(if self.typechart_highlight {
                                        color::YOU
                                    } else {
                                        color::HAIR
                                    })
                                    .pressable_tint()
                                    .type_style(
                                        text::PILL,
                                        text::STRONG,
                                        if self.typechart_highlight {
                                            color::YOU
                                        } else {
                                            color::SOFT
                                        },
                                    )
                                    .child(format!(
                                        "Highlight {} ({})",
                                        active_name,
                                        active_types.join(" / ")
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.typechart_highlight = !this.typechart_highlight;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(grid)
                    .child(
                        div()
                            .pt(space::S3)
                            .border_t_1()
                            .border_color(color::HAIR)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(summary)
                            .child(
                                div()
                                    .type_style(text::PILL, text::REGULAR, color::MUTE)
                                    .child("Click outside to close"),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for TeamBuilderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bp = Breakpoint::for_width(window.viewport_size().width);
        let edge = if bp == Breakpoint::Narrow {
            layout::EDGE_NARROW
        } else {
            layout::EDGE
        };
        let extras = self.extras();
        let member = self
            .members
            .get(self.slot)
            .cloned()
            .unwrap_or_else(|| default_member(&self.catalog));
        let base_sp = self.catalog.species(&member.species);
        let form_sp = self
            .active_form
            .as_deref()
            .and_then(|f| self.catalog.species(f));
        let active_sp = form_sp.or(base_sp);
        let active_ability = if let Some(f) = form_sp.filter(|f| f.required_item.is_some()) {
            f.abilities.first().map(|(a, _)| a.clone())
        } else {
            member
                .ability
                .clone()
                .or_else(|| active_sp.and_then(|s| s.abilities.first().map(|(a, _)| a.clone())))
        };

        let stage = match self.mode {
            BuilderMode::Visual => div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_stretch()
                .gap(space::S7)
                .child(self.left_card(&member, base_sp, form_sp, &extras, cx))
                .child(self.right_card(&member, &extras, cx)),
            BuilderMode::Paste => self.paste_stage(cx),
        };

        div()
            .relative()
            .size_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(space::S4)
            .px(edge)
            .pt(space::S4)
            .pb(space::S7)
            .child(self.header(cx))
            .when_some(self.error.clone(), |el, err| {
                el.child(
                    div()
                        .px(space::S4)
                        .py(space::S2)
                        .rounded(radius::CROP)
                        .bg(color::LOW_WASH)
                        .border_1()
                        .border_color(color::LOW_EDGE)
                        .type_style(text::CAPTION, text::REGULAR, color::HP_LOW)
                        .child(err),
                )
            })
            .when(self.mode == BuilderMode::Visual, |el| {
                el.child(self.roster_strip(cx))
            })
            .child(stage)
            .when_some(self.popover, |el, which| {
                el.child(self.popover_overlay(which, &member, &extras, cx))
            })
            .when(self.typechart_open, |el| {
                el.child(self.typechart_modal(active_sp, active_ability.as_deref(), cx))
            })
    }
}

trait BoolOrderExt {
    fn not_flag(self) -> u8;
}
impl BoolOrderExt for bool {
    fn not_flag(self) -> u8 {
        if self { 0 } else { 1 }
    }
}

fn default_member(catalog: &BuilderCatalog) -> BuilderMember {
    let sp = catalog
        .species("Garchomp")
        .or_else(|| catalog.species.iter().find(|s| !s.battle_only));
    match sp {
        Some(s) => BuilderMember {
            species: s.name.clone(),
            ability: s.abilities.first().map(|(a, _)| a.clone()),
            nature: Some("Jolly".into()),
            ..BuilderMember::default()
        },
        None => BuilderMember {
            species: "Garchomp".into(),
            nature: Some("Jolly".into()),
            ..BuilderMember::default()
        },
    }
}

fn next_unused_member(catalog: &BuilderCatalog, existing: &[BuilderMember]) -> BuilderMember {
    let picked = catalog.species.iter().find(|s| {
        !s.battle_only
            && !existing
                .iter()
                .any(|m| m.species.eq_ignore_ascii_case(&s.name))
    });
    match picked {
        Some(s) => BuilderMember {
            species: s.name.clone(),
            ability: s.abilities.first().map(|(a, _)| a.clone()),
            nature: Some("Jolly".into()),
            ..BuilderMember::default()
        },
        None => default_member(catalog),
    }
}

fn equipped_mega_form(catalog: &BuilderCatalog, member: &BuilderMember) -> Option<String> {
    let item = member.item.as_deref()?;
    catalog
        .mega_form_for_item(&member.species, item)
        .map(|f| f.name.clone())
}

fn base_tab_label(base_name: &str) -> &'static str {
    match base_name {
        "Palafin" => "Zero",
        "Aegislash" => "Shield",
        "Morpeko" => "Full Belly",
        "Mimikyu" => "Disguised",
        _ => "Base",
    }
}

fn form_tab_label(base_name: &str, form_name: &str) -> String {
    let rest = form_name
        .strip_prefix(base_name)
        .unwrap_or(form_name)
        .trim_start_matches('-');
    rest.replace('-', " ")
}

fn format_spread_chip(p: &PopularSpreadInfo) -> String {
    let pct = (p.share * 100.0).round() as u32;
    let nums = format!(
        "{}/{}/{}/{}/{}/{}",
        p.sps[0], p.sps[1], p.sps[2], p.sps[3], p.sps[4], p.sps[5]
    );
    if pct > 0 {
        format!("{} · {nums} ({pct}%)", p.nature)
    } else {
        format!("{} · {nums}", p.nature)
    }
}

fn form_tab_pill(
    id: impl Into<ElementId>,
    label: &str,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .px(space::S5)
        .py(space::S1)
        .rounded(radius::PILL)
        .bg(if on { color::YOU_TINT } else { color::DEEP })
        .when(on, |el| el.border_1().border_color(color::YOU_EDGE))
        .pressable(if on { Backing::Raised } else { Backing::Clear })
        .type_style(
            text::CAPTION,
            if on { text::STRONG } else { text::REGULAR },
            if on { color::YOU } else { color::SOFT },
        )
        .child(label.to_string())
        .on_click(on_click)
}

fn sp_total_badge(total: u16) -> Div {
    let over = total > SP_TOTAL_MAX;
    div()
        .h(px(34.))
        .px(space::S5)
        .rounded(radius::PILL)
        .bg(if over {
            color::LOW_WASH
        } else {
            color::OK_WASH
        })
        .flex()
        .items_center()
        .type_style(
            text::CAPTION,
            text::STRONG,
            if over { color::HP_LOW } else { color::HP_OK },
        )
        .child(format!("{total} / {SP_TOTAL_MAX} SP"))
}

fn sp_total_badge_sm(total: u16) -> Div {
    let over = total > SP_TOTAL_MAX;
    div()
        .px(space::S3)
        .py(px(2.))
        .rounded(radius::PILL)
        .bg(if over {
            color::LOW_WASH
        } else {
            color::OK_WASH
        })
        .type_style(
            px(10.5),
            text::STRONG,
            if over { color::HP_LOW } else { color::HP_OK },
        )
        .child(format!("{total} / {SP_TOTAL_MAX} SP"))
}

fn step_btn(
    id: impl Into<ElementId>,
    label: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(23.))
        .rounded(px(7.))
        .bg(color::VEIL_2)
        .pressable(Backing::Raised)
        .flex()
        .items_center()
        .justify_center()
        .type_style(text::CAPTION, text::STRONG, color::TEXT)
        .child(label)
        .on_click(on_click)
}

fn step_btn_wide(
    id: impl Into<ElementId>,
    label: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(26.))
        .h(px(23.))
        .rounded(px(7.))
        .bg(color::VEIL_2)
        .pressable(Backing::Raised)
        .flex()
        .items_center()
        .justify_center()
        .type_style(px(10.), text::STRONG, color::SOFT)
        .child(label)
        .on_click(on_click)
}

fn dual_stat_bar(base_val: u16, form_val: u16, up: bool, dn: bool, has_form: bool) -> Div {
    let b_pct = ((base_val as f32 / STAT_BAR_MAX).clamp(0.04, 1.0) * 100.0).min(100.0);
    let f_pct = ((form_val as f32 / STAT_BAR_MAX).clamp(0.04, 1.0) * 100.0).min(100.0);
    let base_col = if !has_form && up {
        color::HP_OK
    } else if dn {
        color::HP_LOW
    } else {
        color::YOU
    };

    if !has_form || form_val == base_val {
        div()
            .flex_1()
            .h(px(7.))
            .rounded(px(4.))
            .bg(color::TRACK)
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(relative(b_pct / 100.0))
                    .rounded(px(4.))
                    .bg(base_col),
            )
    } else if form_val > base_val {
        div()
            .flex_1()
            .h(px(7.))
            .rounded(px(4.))
            .bg(color::TRACK)
            .overflow_hidden()
            .flex()
            .child(div().h_full().w(relative(b_pct / 100.0)).bg(base_col))
            .child(
                div()
                    .h_full()
                    .w(relative(((f_pct - b_pct).max(1.0)) / 100.0))
                    .bg(color::HP_OK),
            )
    } else {
        div()
            .flex_1()
            .h(px(7.))
            .rounded(px(4.))
            .bg(color::TRACK)
            .overflow_hidden()
            .flex()
            .child(div().h_full().w(relative(f_pct / 100.0)).bg(base_col))
            .child(
                div()
                    .h_full()
                    .w(relative(((b_pct - f_pct).max(1.0)) / 100.0))
                    .bg(color::HP_LOW),
            )
    }
}

fn compare_dual_bars(cur_val: u16, cmp_val: u16) -> Div {
    let c_frac = (cur_val as f32 / STAT_BAR_MAX).clamp(0.04, 1.0);
    let n_frac = (cmp_val as f32 / STAT_BAR_MAX).clamp(0.04, 1.0);
    let cmp_col = if cmp_val > cur_val {
        color::HP_OK
    } else if cmp_val < cur_val {
        color::HP_LOW
    } else {
        color::YOU
    };
    div()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(
            div()
                .h(px(5.))
                .rounded(px(3.))
                .bg(color::TRACK)
                .overflow_hidden()
                .child(div().h_full().w(relative(c_frac)).bg(color::MUTE)),
        )
        .child(
            div()
                .h(px(5.))
                .rounded(px(3.))
                .bg(color::TRACK)
                .overflow_hidden()
                .child(div().h_full().w(relative(n_frac)).bg(cmp_col)),
        )
}

fn matchup_row(label: &str, pills: impl IntoIterator<Item = Div>) -> Div {
    div()
        .flex()
        .items_start()
        .gap(space::S3)
        .child(
            div()
                .w(px(76.))
                .pt(px(3.))
                .flex_none()
                .type_style(text::PILL, text::REGULAR, color::MUTE)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_1()
                .flex()
                .flex_wrap()
                .gap(space::S2)
                .children(pills),
        )
}

fn matchup_pill(
    type_name: &str,
    mult: Option<&str>,
    note: Option<&str>,
    bg: Rgba,
    border: Option<Rgba>,
    mult_color: Rgba,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .px(space::S3)
        .py(px(2.))
        .rounded(radius::PILL)
        .bg(bg)
        .when_some(border, |el, b| el.border_1().border_color(b))
        .when_some(mult, |el, m| {
            el.child(
                div()
                    .type_style(text::PILL, text::STRONG, mult_color)
                    .child(m.to_string()),
            )
        })
        .child(
            div()
                .size(px(7.))
                .rounded(radius::PILL)
                .bg(color::type_dot(type_name)),
        )
        .child(
            div()
                .type_style(text::PILL, text::REGULAR, color::TEXT)
                .child(type_name.to_string()),
        )
        .when_some(note, |el, n| {
            el.child(
                div()
                    .type_style(px(10.), text::REGULAR, color::SOFT)
                    .child(format!("({n})")),
            )
        })
}

fn item_picker_row(
    id: impl Into<ElementId>,
    name: &str,
    desc: &str,
    badge: Option<&str>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .px(space::S4)
        .py(space::S2)
        .rounded(px(10.))
        .bg(if selected {
            color::YOU_TINT
        } else {
            color::DEEP
        })
        .when(selected, |el| el.border_1().border_color(color::YOU_EDGE))
        .pressable(Backing::Veil)
        .on_click(on_click)
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(space::S2)
                .child(
                    div()
                        .type_style(text::CAPTION, text::STRONG, color::TEXT)
                        .child(name.to_string()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(space::S2)
                        .when_some(badge, |el, b| {
                            el.child(
                                div()
                                    .px(space::S2)
                                    .py(px(1.))
                                    .rounded(radius::PILL)
                                    .bg(color::CHECK_WASH)
                                    .type_style(px(10.), text::STRONG, color::CHECK)
                                    .child(b.to_string()),
                            )
                        })
                        .when(selected, |el| {
                            el.child(
                                div()
                                    .type_style(text::CAPTION, text::STRONG, color::YOU)
                                    .child("✓"),
                            )
                        }),
                ),
        )
        .when(!desc.is_empty(), |el| {
            el.child(
                div()
                    .type_style(px(10.5), text::REGULAR, color::MUTE)
                    .child(desc.to_string()),
            )
        })
}

fn legend_pill(code: &'static str, label: &'static str, bg: Rgba, fg: Rgba) -> Div {
    div()
        .flex()
        .items_center()
        .gap(space::S2)
        .child(
            div()
                .px(space::S2)
                .py(px(2.))
                .rounded(px(6.))
                .bg(bg)
                .type_style(px(10.), text::STRONG, fg)
                .child(code),
        )
        .child(
            div()
                .type_style(text::PILL, text::REGULAR, color::SOFT)
                .child(label),
        )
}

/// Validates a parsed single-Pokemon Showdown export against the Champions dex
/// catalog and species learnset before importing it into a team builder slot.
fn validate_single_member(
    parsed: Result<Vec<BuilderMember>, String>,
    catalog: &BuilderCatalog,
    learnset: &[String],
) -> Result<BuilderMember, String> {
    let mut members = parsed?;
    if members.is_empty() {
        return Err("No Pokemon found in paste.".into());
    }
    if members.len() > 1 {
        return Err(
            "Paste a single Pokemon set here (use Showdown paste mode for a full team).".into(),
        );
    }
    let mut m = members.remove(0);

    if !catalog.species.is_empty() {
        let sp = catalog
            .species(&m.species)
            .ok_or_else(|| format!("Unrecognised or non-Champions species: {}", m.species))?;
        let base_sp = if sp.battle_only {
            let base = catalog
                .species
                .iter()
                .find(|b| {
                    !b.battle_only
                        && b.battle_forms
                            .iter()
                            .any(|f| f.eq_ignore_ascii_case(&sp.name))
                })
                .ok_or_else(|| format!("Unrecognised base species for {}", sp.name))?;
            if m.item.is_none()
                && let Some(stone) = &sp.required_item
            {
                m.item = Some(stone.clone());
            }
            base
        } else {
            sp
        };
        m.species = base_sp.name.clone();

        if let Some(ref it) = m.item {
            let info = catalog
                .item(it)
                .ok_or_else(|| format!("Unrecognised Champions item: {it}"))?;
            m.item = Some(info.name.clone());
        }

        if let Some(ref nat) = m.nature {
            let canonical = NATURES
                .iter()
                .find(|(n, _, _)| n.eq_ignore_ascii_case(nat))
                .map(|(n, _, _)| *n)
                .ok_or_else(|| format!("Unrecognised nature: {nat}"))?;
            m.nature = Some(canonical.to_string());
        }

        if let Some(ref ab) = m.ability {
            let base_match = base_sp
                .abilities
                .iter()
                .find(|(a, _)| a.eq_ignore_ascii_case(ab))
                .map(|(a, _)| a.clone());
            if let Some(canonical) = base_match {
                m.ability = Some(canonical);
            } else {
                let form_match = base_sp
                    .battle_forms
                    .iter()
                    .filter_map(|f| catalog.species(f))
                    .flat_map(|f| f.abilities.iter())
                    .any(|(a, _)| a.eq_ignore_ascii_case(ab));
                if form_match {
                    // Imported a battle/Mega form paste whose ability belongs to the form;
                    // keep the base species' first legal ability on the team sheet.
                    m.ability = base_sp.abilities.first().map(|(a, _)| a.clone());
                } else {
                    return Err(format!("Unrecognised ability for {}: {ab}", base_sp.name));
                }
            }
        } else {
            m.ability = base_sp.abilities.first().map(|(a, _)| a.clone());
        }

        let mut canonical_moves = Vec::with_capacity(m.moves.len());
        for mv in &m.moves {
            let info = catalog
                .move_info(mv)
                .ok_or_else(|| format!("Unrecognised Champions move: {mv}"))?;
            if !learnset.is_empty() && !learnset.iter().any(|id| id == &info.id) {
                return Err(format!(
                    "{} cannot learn {} in Champions.",
                    base_sp.name, info.name
                ));
            }
            if canonical_moves
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&info.name))
            {
                return Err(format!("Duplicate move: {}", info.name));
            }
            canonical_moves.push(info.name.clone());
        }
        m.moves = canonical_moves;
    }

    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::validate_single_member;
    use crate::model::{BuilderCatalog, BuilderMember, DexItemInfo, DexMoveInfo, DexSpeciesInfo};

    fn sample_catalog() -> BuilderCatalog {
        let mut cat = BuilderCatalog {
            species: vec![
                DexSpeciesInfo {
                    id: "garchomp".into(),
                    name: "Garchomp".into(),
                    num: 445,
                    types: vec!["Dragon".into(), "Ground".into()],
                    base_stats: [108, 130, 95, 80, 85, 102],
                    abilities: vec![("Sand Veil".into(), false), ("Rough Skin".into(), true)],
                    battle_forms: vec!["Garchomp-Mega-Z".into()],
                    required_item: None,
                    battle_only: false,
                    mega_count: 1,
                },
                DexSpeciesInfo {
                    id: "garchompmegaz".into(),
                    name: "Garchomp-Mega-Z".into(),
                    num: 445,
                    types: vec!["Dragon".into()],
                    base_stats: [108, 130, 85, 141, 85, 151],
                    abilities: vec![("Levitate".into(), false)],
                    battle_forms: Vec::new(),
                    required_item: Some("Garchompite Z".into()),
                    battle_only: true,
                    mega_count: 0,
                },
            ],
            moves: vec![
                DexMoveInfo {
                    id: "earthquake".into(),
                    name: "Earthquake".into(),
                    move_type: "Ground".into(),
                    category: "Physical".into(),
                    base_power: 100,
                    accuracy: Some(100),
                    pp: Some(10),
                    short_desc: String::new(),
                },
                DexMoveInfo {
                    id: "protect".into(),
                    name: "Protect".into(),
                    move_type: "Normal".into(),
                    category: "Status".into(),
                    base_power: 0,
                    accuracy: None,
                    pp: Some(10),
                    short_desc: String::new(),
                },
                DexMoveInfo {
                    id: "spore".into(),
                    name: "Spore".into(),
                    move_type: "Grass".into(),
                    category: "Status".into(),
                    base_power: 0,
                    accuracy: Some(100),
                    pp: Some(15),
                    short_desc: String::new(),
                },
            ],
            items: vec![DexItemInfo {
                id: "garchompitez".into(),
                name: "Garchompite Z".into(),
                short_desc: String::new(),
                mega_for: vec![("Garchomp".into(), "Garchomp-Mega-Z".into())],
            }],
            ..BuilderCatalog::default()
        };
        for (i, s) in cat.species.iter().enumerate() {
            cat.species_by_id.insert(s.id.clone(), i);
        }
        for (i, m) in cat.moves.iter().enumerate() {
            cat.moves_by_id.insert(m.id.clone(), i);
        }
        for (i, it) in cat.items.iter().enumerate() {
            cat.items_by_id.insert(it.id.clone(), i);
        }
        cat
    }

    #[core::prelude::v1::test]
    fn single_mon_paste_validates_and_normalizes() {
        let cat = sample_catalog();
        let learnset = vec!["earthquake".into(), "protect".into()];

        let ok = validate_single_member(
            Ok(vec![BuilderMember {
                species: "garchomp".into(),
                item: Some("garchompite z".into()),
                ability: Some("rough skin".into()),
                nature: Some("jolly".into()),
                sps: [2, 32, 0, 0, 0, 32],
                moves: vec!["earthquake".into(), "protect".into()],
                ..Default::default()
            }]),
            &cat,
            &learnset,
        )
        .unwrap();
        assert_eq!(ok.species, "Garchomp");
        assert_eq!(ok.item.as_deref(), Some("Garchompite Z"));
        assert_eq!(ok.ability.as_deref(), Some("Rough Skin"));
        assert_eq!(ok.nature.as_deref(), Some("Jolly"));
        assert_eq!(ok.moves, vec!["Earthquake", "Protect"]);

        // Battle-only form normalizes to base species and equips required stone.
        let mega = validate_single_member(
            Ok(vec![BuilderMember {
                species: "Garchomp-Mega-Z".into(),
                ability: Some("Levitate".into()),
                moves: vec!["Earthquake".into()],
                ..Default::default()
            }]),
            &cat,
            &learnset,
        )
        .unwrap();
        assert_eq!(mega.species, "Garchomp");
        assert_eq!(mega.item.as_deref(), Some("Garchompite Z"));
        assert_eq!(mega.ability.as_deref(), Some("Sand Veil"));
    }

    #[core::prelude::v1::test]
    fn single_mon_paste_rejects_unrecognised_and_illegal_entries() {
        let cat = sample_catalog();
        let learnset = vec!["earthquake".into(), "protect".into()];

        // Rejects multiple Pokemon
        assert!(
            validate_single_member(
                Ok(vec![
                    BuilderMember {
                        species: "Garchomp".into(),
                        ..Default::default()
                    },
                    BuilderMember {
                        species: "Garchomp".into(),
                        ..Default::default()
                    },
                ]),
                &cat,
                &learnset,
            )
            .is_err()
        );

        // Rejects unknown species
        assert!(
            validate_single_member(
                Ok(vec![BuilderMember {
                    species: "NotAPokemon".into(),
                    ..Default::default()
                }]),
                &cat,
                &learnset,
            )
            .is_err()
        );

        // Rejects unknown item
        assert!(
            validate_single_member(
                Ok(vec![BuilderMember {
                    species: "Garchomp".into(),
                    item: Some("Magic Spoon".into()),
                    ..Default::default()
                }]),
                &cat,
                &learnset,
            )
            .is_err()
        );

        // Rejects unknown ability
        assert!(
            validate_single_member(
                Ok(vec![BuilderMember {
                    species: "Garchomp".into(),
                    ability: Some("Wonder Guard".into()),
                    ..Default::default()
                }]),
                &cat,
                &learnset,
            )
            .is_err()
        );

        // Rejects illegal learnset move
        assert!(
            validate_single_member(
                Ok(vec![BuilderMember {
                    species: "Garchomp".into(),
                    moves: vec!["Spore".into()],
                    ..Default::default()
                }]),
                &cat,
                &learnset,
            )
            .is_err()
        );

        // Rejects unknown nature
        assert!(
            validate_single_member(
                Ok(vec![BuilderMember {
                    species: "Garchomp".into(),
                    nature: Some("Sleepy".into()),
                    ..Default::default()
                }]),
                &cat,
                &learnset,
            )
            .is_err()
        );
    }
}
