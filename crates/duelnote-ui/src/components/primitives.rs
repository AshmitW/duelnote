use std::{
    cell::RefCell,
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use gpui_kit::{prelude::FluentBuilder, *};

use crate::{
    assets::Icon,
    model::Backend,
    theme::{color, glow, radius, space, text},
};

/// A click callback held by a component until it renders.
type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Which side of the battle something belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    You,
    Them,
}

impl Side {
    pub fn color(self) -> Rgba {
        match self {
            Side::You => color::YOU,
            Side::Them => color::THEM,
        }
    }

    pub fn glow(self) -> Rgba {
        match self {
            Side::You => color::YOU_GLOW,
            Side::Them => color::THEM_GLOW,
        }
    }
}

/// Text styling shortcut used by every component.
pub trait TextStyleExt: Styled + Sized {
    fn type_style(self, size: Pixels, weight: FontWeight, color: Rgba) -> Self {
        self.text_size(size).font_weight(weight).text_color(color)
    }
}

impl<T: Styled> TextStyleExt for T {}

/// A line of text where some spans are emphasised (damage figures, names).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich {
    pub text: String,
    pub strong: Vec<Range<usize>>,
}

impl Rich {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            strong: Vec::new(),
        }
    }

    /// Builds a line from parts; `*` marks a part as emphasised.
    pub fn parts(parts: &[(&str, bool)]) -> Self {
        let mut out = Self::default();
        for (part, strong) in parts {
            let start = out.text.len();
            out.text.push_str(part);
            if *strong {
                out.strong.push(start..out.text.len());
            }
        }
        out
    }

    pub fn render(&self, strong_color: Rgba) -> StyledText {
        let style = HighlightStyle {
            font_weight: Some(text::STRONG),
            color: Some(strong_color.into()),
            ..Default::default()
        };
        StyledText::new(self.text.clone())
            .with_highlights(self.strong.iter().map(|r| (r.clone(), style)))
    }
}

/// An icon from Duelnote's interface set.
pub fn icon(icon: Icon, size: Pixels, color: Rgba) -> Svg {
    svg()
        .path(icon.path())
        .size(size)
        .text_color(color)
        .flex_none()
}

/// Species picture lookup and flipped-sprite cache for the window, backed by
/// the local icon cache. Set once as a GPUI global.
pub struct Pictures {
    backend: Rc<dyn Backend>,
    paths: RefCell<HashMap<String, PathBuf>>,
    flipped: RefCell<HashMap<PathBuf, Option<Arc<RenderImage>>>>,
}

impl Global for Pictures {}

impl Pictures {
    pub fn new(backend: Rc<dyn Backend>) -> Self {
        Self {
            backend,
            paths: RefCell::new(HashMap::new()),
            flipped: RefCell::new(HashMap::new()),
        }
    }

    pub fn species(&self, species: &str) -> Option<PathBuf> {
        if let Some(hit) = self.paths.borrow().get(species) {
            return Some(hit.clone());
        }
        let path = self.backend.species_picture(species)?;
        // Only cache hits, so pictures downloaded mid-session appear right away.
        self.paths
            .borrow_mut()
            .insert(species.to_string(), path.clone());
        Some(path)
    }

    fn flipped(&self, path: &Path) -> Option<Arc<RenderImage>> {
        if let Some(cached) = self.flipped.borrow().get(path) {
            return cached.clone();
        }
        let decoded = decode_flipped(path);
        self.flipped
            .borrow_mut()
            .insert(path.to_path_buf(), decoded.clone());
        decoded
    }
}

/// Decodes a PNG from the local cache, flips it horizontally so your side faces
/// right toward the opponent, and converts RGBA to GPUI's BGRA layout.
fn decode_flipped(path: &Path) -> Option<Arc<RenderImage>> {
    let mut rgba = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?
        .into_rgba8();
    image::imageops::flip_horizontal_in_place(&mut rgba);
    for px in rgba.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new([image::Frame::new(rgba)])))
}

/// Looks up a species' picture from the local icon cache, if present.
pub fn species_picture(species: &str, cx: &App) -> Option<PathBuf> {
    cx.try_global::<Pictures>()?.species(species)
}

/// A picture from the user's local icon cache.
pub fn picture(path: &Path, size: Pixels) -> Img {
    img(path.to_path_buf())
        .size(size)
        .object_fit(ObjectFit::Contain)
        .flex_none()
}

/// A species picture, flipped horizontally when `flip` is true so your side
/// faces right toward the opponent.
pub fn picture_facing(path: &Path, size: Pixels, flip: bool, cx: &App) -> Img {
    if flip && let Some(rendered) = cx.try_global::<Pictures>().and_then(|p| p.flipped(path)) {
        return img(ImageSource::Render(rendered))
            .size(size)
            .object_fit(ObjectFit::Contain)
            .flex_none();
    }
    picture(path, size)
}

/// How a tag reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TagKind {
    /// Something seen in battle.
    #[default]
    Fact,
    /// A guess, outlined.
    Maybe,
    /// A drop or a problem, in the low colour.
    Down,
}

/// A small pill: item, ability, stat stage, field effect.
#[derive(IntoElement)]
pub struct Tag {
    label: SharedString,
    kind: TagKind,
    picture: Option<PathBuf>,
}

impl Tag {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            kind: TagKind::Fact,
            picture: None,
        }
    }

    pub fn kind(mut self, kind: TagKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn picture(mut self, picture: Option<PathBuf>) -> Self {
        self.picture = picture;
        self
    }
}

impl RenderOnce for Tag {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let base = div()
            .flex()
            .items_center()
            .gap(space::S2)
            .h(px(26.))
            .px(space::S4)
            .rounded(radius::PILL)
            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
            .whitespace_nowrap();
        let base = match self.kind {
            TagKind::Fact => base.bg(color::VEIL_2),
            TagKind::Maybe => base.shadow(vec![glow::ring(color::HAIR, 1.)]),
            TagKind::Down => base.bg(color::VEIL_2).text_color(color::HP_LOW),
        };
        base.when_some(self.picture, |el, p| {
            el.pl(space::S1).child(picture(&p, px(18.)))
        })
        .child(self.label)
    }
}

/// Duelnote's own type marker: a glowing dot and the type name.
#[derive(IntoElement)]
pub struct TypeChip {
    name: SharedString,
}

impl TypeChip {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self { name: name.into() }
    }
}

impl RenderOnce for TypeChip {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let dot = color::type_dot(&self.name);
        div()
            .flex()
            .items_center()
            .gap(space::S2)
            .type_style(text::CAPTION, text::REGULAR, color::SOFT)
            .child(
                div()
                    .size(px(8.))
                    .rounded(radius::PILL)
                    .bg(dot)
                    .shadow(vec![glow::soft(dot, 8.)]),
            )
            .child(self.name)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonKind {
    #[default]
    Secondary,
    Primary,
    /// Stops something running: `low-wash` with an `hp-low` label and outline.
    Stop,
}

/// A pill-shaped button.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    kind: ButtonKind,
    compact: bool,
    leading: Option<Icon>,
    trailing: Option<Icon>,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind: ButtonKind::Secondary,
            compact: false,
            leading: None,
            trailing: None,
            on_click: None,
        }
    }

    pub fn primary(mut self) -> Self {
        self.kind = ButtonKind::Primary;
        self
    }

    pub fn stop(mut self) -> Self {
        self.kind = ButtonKind::Stop;
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn leading(mut self, icon: Icon) -> Self {
        self.leading = Some(icon);
        self
    }

    pub fn trailing(mut self, icon: Icon) -> Self {
        self.trailing = Some(icon);
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (bg, fg) = match self.kind {
            ButtonKind::Primary => (color::TEXT, color::NIGHT),
            ButtonKind::Secondary => (color::VEIL_2, color::TEXT),
            ButtonKind::Stop => (color::LOW_WASH, color::HP_LOW),
        };
        let (h, pad, size) = if self.compact {
            (px(34.), space::S6, text::SECONDARY)
        } else {
            (px(44.), space::S10, text::BODY)
        };
        div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(space::S2)
            .h(h)
            .px(pad)
            .rounded(radius::PILL)
            .bg(bg)
            .when(self.kind == ButtonKind::Stop, |el| {
                el.border_1().border_color(color::LOW_EDGE)
            })
            .type_style(size, text::STRONG, fg)
            .pressable(match self.kind {
                ButtonKind::Primary => Backing::Primary,
                ButtonKind::Secondary | ButtonKind::Stop => Backing::Raised,
            })
            .when_some(self.leading, |el, i| el.child(icon(i, px(15.), fg)))
            .child(self.label)
            .when_some(self.trailing, |el, i| el.child(icon(i, px(15.), fg)))
            .when_some(self.on_click, |el, f| el.on_click(f))
    }
}

/// A section heading with an optional icon and a note on the other end.
#[derive(IntoElement)]
pub struct SectionLabel {
    title: SharedString,
    note: Option<SharedString>,
    icon: Option<Icon>,
    side: Side,
}

impl SectionLabel {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            note: None,
            icon: None,
            side: Side::You,
        }
    }

    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// On their side the title sits on the right.
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }
}

impl RenderOnce for SectionLabel {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let title = div()
            .flex()
            .items_center()
            .gap(space::S2)
            .type_style(text::LABEL, text::STRONG, color::TEXT)
            .when_some(self.icon, |el, i| el.child(icon(i, px(15.), color::SOFT)))
            .child(self.title);
        let note = self.note.map(|n| {
            div()
                .type_style(text::CAPTION, text::REGULAR, color::SOFT)
                .child(n)
        });
        div()
            .flex()
            .items_center()
            .justify_between()
            .px(space::S2)
            .when(self.side == Side::Them, |el| el.flex_row_reverse())
            .child(title)
            .children(note)
    }
}

/// A faint panel: the base of every card that isn't a side card.
pub fn veil_panel(r: Pixels) -> Div {
    div().rounded(r).bg(color::VEIL)
}

/// A section header that opens and closes the section under it (Narrow).
#[derive(IntoElement)]
pub struct Disclosure {
    id: ElementId,
    title: SharedString,
    icon: Option<Icon>,
    open: bool,
    on_toggle: Option<ClickHandler>,
}

impl Disclosure {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>, open: bool) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: None,
            open,
            on_toggle: None,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn on_toggle(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Disclosure {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(space::S2)
            .px(space::S2)
            .py(space::S2)
            .rounded(radius::EVENT)
            .pressable(Backing::Clear)
            .type_style(text::LABEL, text::STRONG, color::TEXT)
            .when_some(self.icon, |el, i| el.child(icon(i, px(15.), color::SOFT)))
            .child(div().flex_1().child(self.title))
            .child(icon(
                if self.open {
                    Icon::Collapse
                } else {
                    Icon::Expand
                },
                px(15.),
                color::SOFT,
            ))
            .when_some(self.on_toggle, |el, f| el.on_click(f))
    }
}

/// An on/off switch: a pill with a knob, filled with your colour when on.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    on_toggle: Option<Toggle>,
}

type Toggle = std::rc::Rc<dyn Fn(bool, &mut Window, &mut App)>;

impl Switch {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Self {
            id: id.into(),
            on,
            on_toggle: None,
        }
    }

    /// Called with the new value.
    pub fn on_toggle(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(std::rc::Rc::new(f));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let on = self.on;
        let toggle = self.on_toggle;
        div()
            .id(self.id)
            .w(px(44.))
            .h(px(26.))
            .flex_none()
            .flex()
            .items_center()
            .px(px(3.))
            .rounded(radius::PILL)
            .bg(if on { color::YOU } else { color::VEIL_2 })
            .when(on, |el| el.justify_end())
            .pressable_tint()
            .when_some(toggle, |el, f| el.on_click(move |_, w, cx| f(!on, w, cx)))
            .child(div().size(px(20.)).rounded(radius::PILL).bg(if on {
                color::NIGHT
            } else {
                color::SOFT
            }))
    }
}

/// A thin progress bar. `None` shows a busy bar with no known end.
pub fn progress_bar(fraction: Option<f32>, tint: Rgba) -> Div {
    let fill = fraction.unwrap_or(0.35).clamp(0., 1.);
    div()
        .w_full()
        .h(px(6.))
        .rounded(radius::PILL)
        .bg(color::TRACK)
        .child(
            div()
                .h_full()
                .w(relative(fill))
                .rounded(radius::PILL)
                .bg(tint)
                .when(fraction.is_none(), |el| el.opacity(0.6)),
        )
}

/// What a clickable surface sits on, which sets its hover and press colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backing {
    /// No fill of its own (tabs, links, rows in a panel).
    Clear,
    /// A `veil` panel or card.
    Veil,
    /// A `veil-2` fill (secondary buttons, chips).
    Raised,
    /// The light primary fill.
    Primary,
}

/// Click feedback for anything clickable, "stronger" (design README,
/// 1.11.0, 1.14.0): the hand cursor; on hover one step brighter with a soft
/// glow and ring in your colour, cards also lifting 2 px; a little darker
/// while pressed. Tabs take a tint of your colour instead.
pub trait Pressable: StatefulInteractiveElement + Styled + Sized {
    fn pressable(self, surface: Backing) -> Self {
        let el = self.cursor_pointer();
        match surface {
            Backing::Clear => el
                .hover(|s| s.bg(color::HOVER_ON_TAB))
                .active(|s| s.bg(color::PRESSED)),
            Backing::Veil => el
                .relative()
                .hover(|s| {
                    s.bg(color::HOVER_ON_VEIL).top(px(-2.)).shadow(vec![
                        glow::ring(color::HOVER_RING, 1.5),
                        glow::lifted(color::HOVER_GLOW),
                    ])
                })
                .active(|s| s.bg(color::PRESSED).top(px(0.))),
            Backing::Raised => el
                .hover(|s| {
                    s.bg(color::HOVER_ON_RAISED).shadow(vec![
                        glow::ring(color::HOVER_RING, 1.),
                        glow::soft(color::HOVER_GLOW, 18.),
                    ])
                })
                .active(|s| s.bg(color::VEIL)),
            Backing::Primary => el
                .hover(|s| {
                    s.bg(color::PRIMARY_HOVER)
                        .shadow(vec![glow::soft(color::HOVER_GLOW, 22.)])
                })
                .active(|s| s.bg(color::PRIMARY_PRESSED)),
        }
    }

    /// For things whose colour carries meaning (selected cards, coloured
    /// chips, switches): the same cursor, dimming a little instead.
    fn pressable_tint(self) -> Self {
        self.cursor_pointer()
            .hover(|s| s.opacity(0.88))
            .active(|s| s.opacity(0.75))
    }
}

impl<E: StatefulInteractiveElement + Styled> Pressable for E {}
