//! Panels: windows an Add-On's rules show a player (`show_panel`), built
//! from the game's own v20 widgets: text, a list to pick from, text fields
//! and a row of buttons. A roleplay shop, a bank, a job board or a
//! Wiremod-style gate editor needs no client code: the rules describe the
//! window, and what the player does in it comes back to them
//! (`on_panel`).
//!
//! The engine owns the window and its widgets; the rules own what it
//! says and what its buttons mean. A player has one panel open at a time:
//! a new one replaces it.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Most items a panel has.
pub const MAX_PANEL_ITEMS: usize = 24;
/// Most buttons in one row.
pub const MAX_PANEL_BUTTONS: usize = 6;
/// Most rows a list has.
pub const MAX_PANEL_ROWS: usize = 256;
/// Longest title, label, button or list row, in characters.
pub const MAX_PANEL_LINE: usize = 96;
/// Longest text item, in characters.
pub const MAX_PANEL_TEXT: usize = 1024;
/// Longest text a field may hold.
pub const MAX_PANEL_FIELD: u16 = 256;
/// Longest panel, item or button id.
pub const MAX_PANEL_ID: usize = 32;
/// The panel's size bounds, in the game's 640x480 screen units.
pub const PANEL_WIDTH: std::ops::RangeInclusive<u16> = 160..=640;
pub const PANEL_HEIGHT: std::ops::RangeInclusive<u16> = 100..=480;
/// Longest texture id.
pub const MAX_PANEL_TEXTURE: usize = 160;
/// A text item's font size, in points of the game's bitmap fonts.
pub const PANEL_TEXT_SIZE: std::ops::RangeInclusive<u8> = 6..=72;
/// Longest font face name.
pub const MAX_PANEL_FACE: usize = 32;
/// Most columns a list has.
pub const MAX_PANEL_COLUMNS: usize = 8;

/// A window the rules show a player.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panel {
    /// The rules' name for it, which every event carries and
    /// `close_panel` names.
    pub id: String,
    /// The window's title.
    #[serde(default)]
    pub title: String,
    #[serde(default = "default_width")]
    pub width: u16,
    #[serde(default = "default_height")]
    pub height: u16,
    /// Top to bottom.
    #[serde(default)]
    pub items: Vec<PanelItem>,
    /// The window's frame and title bar. Off, the panel is only its
    /// `background` and items, and the title is not shown.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub border: bool,
    /// A picture behind the items, filling the panel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<PanelBackground>,
    /// Whether the panel takes all the player's input until it is closed
    /// (the default). Off, the game goes on behind it and only the panel's
    /// own area takes the pointer.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub modal: bool,
}
fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}
fn default_width() -> u16 {
    320
}
fn default_height() -> u16 {
    260
}

/// A colour a rule wrote: a script's numbers are f64, so read them as such and narrow them (an f32 field alone
/// refuses a script's float).
fn rgba<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<[f32; 4]>, D::Error> {
    Ok(Option::<[f64; 4]>::deserialize(d)?.map(|c| c.map(|x| x as f32)))
}

/// A panel's background picture: an Add-On texture (`package:texture/name`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelBackground {
    pub texture: String,
    /// Texels of the picture kept at its left, top, right and bottom edges
    /// at their own size while the middle stretches (nine-slice). Without
    /// it the whole picture stretches to fill the panel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slice: Option<[u16; 4]>,
    /// RGBA 0..1 the picture is multiplied by (default white).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "rgba"
    )]
    pub tint: Option<[f32; 4]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelKind {
    /// Lines of text (`text`).
    Text,
    /// Rows to pick one of (`rows`, `selected`), `height` tall; picking
    /// one is an event. With `drag`, a row can be dragged onto another
    /// list with `drag` (or elsewhere in its own), which is an event too.
    List,
    /// A line of text the player types (`label` beside it, `text` to
    /// start with, at most `max` characters).
    Field,
    /// A row of buttons (`buttons`); pressing one is an event.
    Buttons,
    /// An Add-On picture (`texture`) at `x`, `y`, `w`, `h` inside the panel,
    /// out of the top-to-bottom flow and drawn in item order (`tint`).
    Image,
}

/// Where a text item's lines sit in its width.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// A thing a button does in the client itself, with no event to the rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelAction {
    /// Open the Options window.
    Settings,
    /// Leave the game, or stop hosting it.
    Disconnect,
    /// Quit the application.
    Quit,
}

/// One item of a panel. Which fields mean anything depends on its `kind`;
/// the rest stay at their defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelItem {
    pub kind: PanelKind,
    /// A list's or field's name in events.
    #[serde(default)]
    pub id: String,
    /// A text item's lines, or a field's starting text.
    #[serde(default)]
    pub text: String,
    /// A field's label.
    #[serde(default)]
    pub label: String,
    /// A list's rows.
    #[serde(default)]
    pub rows: Vec<String>,
    /// A list's picked row.
    #[serde(default)]
    pub selected: Option<u16>,
    /// A list's height (default 120). A text item with one is a box that
    /// scrolls when its lines are taller.
    #[serde(default)]
    pub height: Option<u16>,
    /// A text item's font size (`PANEL_TEXT_SIZE`; default the panel's own).
    #[serde(default)]
    pub size: Option<u8>,
    /// A text item's font face, as the game's fonts are named (`arial`,
    /// `impact`); one it does not have falls back to the default.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub font: String,
    /// A text item's RGBA 0..1 colour (default the panel's own).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "rgba"
    )]
    pub color: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<PanelAlign>,
    /// A list's field colour, RGBA 0..1 (default the stock white field);
    /// its rows' text colour is `color`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "rgba"
    )]
    pub back: Option<[f32; 4]>,
    /// A list's column starts in pixels from its left; a row's cells are
    /// then separated by tabs. At most `MAX_PANEL_COLUMNS`, rising.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<u16>,
    /// A list's row pictures, one Add-On texture id per row (empty: none),
    /// drawn at the left of the row before its cells.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub icons: Vec<String>,
    /// A field's most characters (default 64).
    #[serde(default)]
    pub max: Option<u16>,
    /// A list's rows can be dragged to another list that allows it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drag: bool,
    /// The id of a field whose text keeps the list's matching rows in the
    /// client as it stands; picking one still names its row of the whole set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    #[serde(default)]
    pub buttons: Vec<PanelButton>,
    /// An image's Add-On texture (`package:texture/name`).
    #[serde(default)]
    pub texture: String,
    /// An image's place and size in the panel, in the panel's units from
    /// its top-left corner.
    #[serde(default)]
    pub x: Option<i16>,
    #[serde(default)]
    pub y: Option<i16>,
    #[serde(default)]
    pub w: Option<u16>,
    #[serde(default)]
    pub h: Option<u16>,
    /// An image's RGBA 0..1 multiplier (default white).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "rgba"
    )]
    pub tint: Option<[f32; 4]>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelButton {
    pub id: String,
    pub label: String,
    /// A picture for the button in place of the stock one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub texture: String,
    /// The picture while the pointer is over it (default: `texture`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hover_texture: String,
    /// RGBA 0..1 of the caption (default: the stock colour).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "rgba"
    )]
    pub color: Option<[f32; 4]>,
    /// What pressing it does in the client instead of an event to the rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<PanelAction>,
    /// Where the button sits in the panel and how big it is, as an image
    /// does; without them it takes the next place in its row.
    #[serde(default)]
    pub x: Option<i16>,
    #[serde(default)]
    pub y: Option<i16>,
    #[serde(default)]
    pub w: Option<u16>,
    #[serde(default)]
    pub h: Option<u16>,
}

/// What the player did in a panel, sent back to its rules: the control
/// (a button, a list picked from, `close` for the window's close box)
/// and every field's text and list's pick as they stand.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PanelEvent {
    pub panel: String,
    pub control: String,
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
    #[serde(default)]
    pub lists: BTreeMap<String, Option<u16>>,
    /// A row dragged onto the list `control` names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop: Option<PanelDrop>,
}

/// A row dragged from one list and let go over another (or its own).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelDrop {
    /// The list the row came from.
    pub from: String,
    /// The row, counted from 0, in that list.
    pub row: u16,
    /// The row of the list it was let go over, if any (none: below its
    /// last row).
    #[serde(default)]
    pub at: Option<u16>,
}

/// An id rules may give: 1 to 32 of a-z, 0-9 and `_`.
pub fn is_panel_id(id: &str) -> bool {
    (1..=MAX_PANEL_ID).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn line(text: &str, max: usize) -> bool {
    text.chars().count() <= max && !text.chars().any(char::is_control)
}

/// An Add-On texture id: `package:texture/name`.
pub fn is_texture_id(id: &str) -> bool {
    (1..=MAX_PANEL_TEXTURE).contains(&id.len())
        && id.contains(":texture/")
        && !id.chars().any(char::is_control)
}

fn colour(c: &[f32; 4]) -> bool {
    c.iter().all(|v| (0.0..=1.0).contains(v))
}

/// A place inside the panel: both corner numbers or neither, both sizes
/// or neither, and the rectangle within the largest panel.
fn place_problem(x: Option<i16>, y: Option<i16>, w: Option<u16>, h: Option<u16>) -> Option<String> {
    if x.is_some() != y.is_some() || w.is_some() != h.is_some() {
        return Some("x goes with y and w with h".into());
    }
    let (right, bottom) = (
        i32::from(x.unwrap_or(0)) + i32::from(w.unwrap_or(0)),
        i32::from(y.unwrap_or(0)) + i32::from(h.unwrap_or(0)),
    );
    (x.is_some_and(|x| x < 0)
        || y.is_some_and(|y| y < 0)
        || w.is_some_and(|w| w == 0)
        || h.is_some_and(|h| h == 0)
        || right > i32::from(*PANEL_WIDTH.end())
        || bottom > i32::from(*PANEL_HEIGHT.end()))
    .then(|| {
        format!(
            "a place is inside the largest panel ({}x{}), with a size of at least 1",
            PANEL_WIDTH.end(),
            PANEL_HEIGHT.end()
        )
    })
}

impl PanelItem {
    /// A field's most characters.
    pub fn max_chars(&self) -> u16 {
        self.max.unwrap_or(64)
    }
    /// What is wrong with this item, if anything.
    fn problem(&self) -> Option<String> {
        let image = self.kind == PanelKind::Image;
        let placeable = matches!(self.kind, PanelKind::Text | PanelKind::List);
        let extras = !self.texture.is_empty()
            || self.h.is_some()
            || self.tint.is_some()
            || (!placeable && (self.x.is_some() || self.y.is_some() || self.w.is_some()));
        if !image && extras {
            return Some(format!(
                "a {:?} item has no texture, size or tint{}",
                self.kind,
                if placeable { "" } else { ", and no place" }
            ));
        }
        // A text or list item is placed by x and y (both) and may be given
        // a width; left unplaced it flows down the panel.
        if placeable
            && (self.x.is_some() != self.y.is_some()
                || (self.w.is_some() && self.x.is_none())
                || self.w.is_some_and(|w| w == 0)
                || self.x.is_some_and(|x| x < 0)
                || self.y.is_some_and(|y| y < 0)
                || i32::from(self.x.unwrap_or(0)) + i32::from(self.w.unwrap_or(0))
                    > i32::from(*PANEL_WIDTH.end())
                || self
                    .y
                    .is_some_and(|y| i32::from(y) > i32::from(*PANEL_HEIGHT.end())))
        {
            return Some(
                "a text or list place is x with y inside the largest panel, and a width of at least 1 only with a place"
                    .into(),
            );
        }
        let styled = self.size.is_some() || !self.font.is_empty() || self.align.is_some();
        if self.kind != PanelKind::Text && styled {
            return Some(format!("a {:?} item has no size, font or align", self.kind));
        }
        if !matches!(self.kind, PanelKind::Text | PanelKind::List) && self.color.is_some() {
            return Some(format!("a {:?} item has no color", self.kind));
        }
        if self.kind != PanelKind::List && self.back.is_some() {
            return Some(format!("a {:?} item has no back", self.kind));
        }
        if self.back.is_some_and(|c| !colour(&c)) {
            return Some("a list's back is RGBA 0..1".into());
        }
        if self.kind != PanelKind::List && (!self.columns.is_empty() || !self.icons.is_empty()) {
            return Some(format!("a {:?} item has no columns or icons", self.kind));
        }
        if self.kind != PanelKind::List && self.filter.is_some() {
            return Some(format!("a {:?} item has no filter", self.kind));
        }
        let unused =
            |what: &str, set: bool| set.then(|| format!("a {:?} item has no {what}", self.kind));
        let no_id = || (!self.id.is_empty()).then(|| format!("a {:?} item has no id", self.kind));
        match self.kind {
            PanelKind::Text => no_id()
                .or_else(|| unused("drag", self.drag))
                .or_else(|| unused("label", !self.label.is_empty()))
                .or_else(|| unused("rows", !self.rows.is_empty()))
                .or_else(|| unused("buttons", !self.buttons.is_empty()))
                .or_else(|| {
                    self.size
                        .is_some_and(|s| !PANEL_TEXT_SIZE.contains(&s))
                        .then(|| {
                            format!(
                                "a text size is {} to {}",
                                PANEL_TEXT_SIZE.start(),
                                PANEL_TEXT_SIZE.end()
                            )
                        })
                })
                .or_else(|| {
                    (self.font.len() > MAX_PANEL_FACE
                        || !self
                            .font
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'_' | b'-')))
                    .then(|| format!("a font is up to {MAX_PANEL_FACE} letters, digits, spaces, _ and -"))
                })
                .or_else(|| {
                    self.color
                        .is_some_and(|c| !colour(&c))
                        .then(|| "a text colour is RGBA 0..1".into())
                })
                .or_else(|| {
                    self.height
                        .is_some_and(|h| !(40..=400).contains(&h))
                        .then(|| "a scrolling text box is 40 to 400 tall".into())
                })
                .or_else(|| {
                    (self.text.chars().count() > MAX_PANEL_TEXT
                        || self.text.chars().any(|c| c.is_control() && c != '\n'))
                    .then(|| format!("text is at most {MAX_PANEL_TEXT} characters, no control characters but new lines"))
                }),
            PanelKind::List => (!is_panel_id(&self.id))
                .then(|| format!("a list's id is 1 to {MAX_PANEL_ID} of a-z, 0-9 and _"))
                .or_else(|| unused("text", !self.text.is_empty()))
                .or_else(|| unused("buttons", !self.buttons.is_empty()))
                .or_else(|| {
                    (self.rows.len() > MAX_PANEL_ROWS
                        || !self.rows.iter().all(|r| {
                            // A tab ends a cell, as many as the list has columns.
                            let cells = r.split('\t').count();
                            cells <= self.columns.len().max(1)
                                && r.split('\t').all(|cell| line(cell, MAX_PANEL_LINE))
                        }))
                    .then(|| format!("a list has at most {MAX_PANEL_ROWS} rows of {MAX_PANEL_LINE} characters, tab-separated into at most its columns"))
                })
                .or_else(|| {
                    (self.columns.len() > MAX_PANEL_COLUMNS
                        || self.columns.windows(2).any(|w| w[0] >= w[1])
                        || self.columns.iter().any(|c| *c > *PANEL_WIDTH.end()))
                    .then(|| format!("a list has up to {MAX_PANEL_COLUMNS} rising column starts within the panel"))
                })
                .or_else(|| {
                    (self.icons.len() > self.rows.len()
                        || self.icons.iter().any(|i| !i.is_empty() && !is_texture_id(i)))
                    .then(|| "a list has at most one icon per row, each an Add-On texture id".into())
                })
                .or_else(|| {
                    self.selected
                        .is_some_and(|s| usize::from(s) >= self.rows.len())
                        .then(|| "a list's selected row is one of its rows".into())
                })
                .or_else(|| {
                    self.height
                        .is_some_and(|h| !(40..=400).contains(&h))
                        .then(|| "a list is 40 to 400 tall".into())
                }),
            PanelKind::Field => (!is_panel_id(&self.id))
                .then(|| format!("a field's id is 1 to {MAX_PANEL_ID} of a-z, 0-9 and _"))
                .or_else(|| unused("drag", self.drag))
                .or_else(|| unused("rows", !self.rows.is_empty()))
                .or_else(|| unused("buttons", !self.buttons.is_empty()))
                .or_else(|| {
                    (!(1..=MAX_PANEL_FIELD).contains(&self.max_chars()))
                        .then(|| format!("a field holds 1 to {MAX_PANEL_FIELD} characters"))
                })
                .or_else(|| {
                    (!line(&self.label, MAX_PANEL_LINE)
                        || !line(&self.text, usize::from(self.max_chars())))
                    .then(|| "a field's label and text are single lines within its size".into())
                }),
            PanelKind::Image => no_id()
                .or_else(|| unused("drag", self.drag))
                .or_else(|| unused("text", !self.text.is_empty()))
                .or_else(|| unused("label", !self.label.is_empty()))
                .or_else(|| unused("rows", !self.rows.is_empty()))
                .or_else(|| unused("buttons", !self.buttons.is_empty()))
                .or_else(|| {
                    (!is_texture_id(&self.texture))
                        .then(|| "an image's texture is an Add-On texture id (package:texture/name)".into())
                })
                .or_else(|| {
                    (self.x.is_none() || self.w.is_none())
                        .then(|| "an image has x, y, w and h".into())
                })
                .or_else(|| place_problem(self.x, self.y, self.w, self.h))
                .or_else(|| {
                    self.tint
                        .is_some_and(|t| !colour(&t))
                        .then(|| "a tint is RGBA 0..1".into())
                }),
            PanelKind::Buttons => no_id()
                .or_else(|| unused("drag", self.drag))
                .or_else(|| unused("rows", !self.rows.is_empty()))
                .or_else(|| unused("text", !self.text.is_empty()))
                .or_else(|| {
                    (self.buttons.is_empty() || self.buttons.len() > MAX_PANEL_BUTTONS)
                        .then(|| format!("a row has 1 to {MAX_PANEL_BUTTONS} buttons"))
                })
                .or_else(|| {
                    self.buttons
                        .iter()
                        .find(|b| !is_panel_id(&b.id) || b.id == "close" || !line(&b.label, MAX_PANEL_LINE))
                        .map(|b| format!("button {:?}: an id of a-z, 0-9 and _ (not `close`), a one-line label", b.id))
                })
                .or_else(|| {
                    self.buttons.iter().find_map(|b| {
                        let textures = [&b.texture, &b.hover_texture];
                        let problem = if textures.iter().any(|t| !t.is_empty() && !is_texture_id(t)) {
                            Some("textures are Add-On texture ids (package:texture/name)")
                        } else if b.texture.is_empty() && !b.hover_texture.is_empty() {
                            Some("a hover texture needs a texture")
                        } else if b.color.is_some_and(|c| !colour(&c)) {
                            Some("a caption colour is RGBA 0..1")
                        } else {
                            None
                        };
                        problem
                            .map(str::to_owned)
                            .or_else(|| place_problem(b.x, b.y, b.w, b.h))
                            .map(|p| format!("button {:?}: {p}", b.id))
                    })
                }),
        }
    }
}

impl Panel {
    /// What is wrong with this panel, if anything: the first problem.
    pub fn problem(&self) -> Option<String> {
        if !is_panel_id(&self.id) {
            return Some(format!(
                "a panel's id is 1 to {MAX_PANEL_ID} of a-z, 0-9 and _"
            ));
        }
        if !line(&self.title, MAX_PANEL_LINE) {
            return Some(format!(
                "a title is one line of at most {MAX_PANEL_LINE} characters"
            ));
        }
        if !PANEL_WIDTH.contains(&self.width) || !PANEL_HEIGHT.contains(&self.height) {
            return Some(format!(
                "a panel is {} to {} wide and {} to {} tall",
                PANEL_WIDTH.start(),
                PANEL_WIDTH.end(),
                PANEL_HEIGHT.start(),
                PANEL_HEIGHT.end()
            ));
        }
        if let Some(bg) = &self.background {
            if !is_texture_id(&bg.texture) {
                return Some(
                    "a background texture is an Add-On texture id (package:texture/name)".into(),
                );
            }
            if bg.tint.is_some_and(|t| !colour(&t)) {
                return Some("a background tint is RGBA 0..1".into());
            }
            if bg.slice.is_some_and(|s| s.iter().any(|v| *v > 4096)) {
                return Some("a background slice is at most 4096 texels a side".into());
            }
        }
        if self.items.len() > MAX_PANEL_ITEMS {
            return Some(format!("a panel has at most {MAX_PANEL_ITEMS} items"));
        }
        let mut names = std::collections::BTreeSet::new();
        for item in &self.items {
            if let Some(problem) = item.problem() {
                return Some(problem);
            }
            let ids = std::iter::once(item.id.as_str())
                .filter(|id| !id.is_empty())
                .chain(item.buttons.iter().map(|b| b.id.as_str()));
            for id in ids {
                if !names.insert(id) {
                    return Some(format!("two controls are named {id:?}"));
                }
            }
        }
        // A list's filter names one of the panel's own fields.
        for item in &self.items {
            if let (PanelKind::List, Some(field)) = (item.kind, item.filter.as_deref())
                && !self
                    .items
                    .iter()
                    .any(|i| i.kind == PanelKind::Field && i.id == field)
            {
                return Some("a list's filter names a field of the panel".into());
            }
        }
        None
    }
    pub fn is_bounded(&self) -> bool {
        self.problem().is_none()
    }

    /// The item a control names, with the button when it is one.
    fn control(&self, id: &str) -> Option<(&PanelItem, Option<&PanelButton>)> {
        self.items.iter().find_map(|item| {
            if item.id == id {
                return Some((item, None));
            }
            item.buttons
                .iter()
                .find(|b| b.id == id)
                .map(|b| (item, Some(b)))
        })
    }

    /// Whether `event` is one this panel could send: a control it has
    /// (a button, a list, or `close`), and only its own fields and lists,
    /// within their sizes.
    pub fn accepts(&self, event: &PanelEvent) -> bool {
        let control = event.control == "close"
            || matches!(
                self.control(&event.control),
                Some((
                    PanelItem {
                        kind: PanelKind::List,
                        ..
                    },
                    None
                )) | Some((_, Some(_)))
            );
        let fields = event.fields.iter().all(|(id, text)| {
            matches!(self.control(id), Some((item, None)) if item.kind == PanelKind::Field
                && line(text, usize::from(item.max_chars())))
        });
        let lists = event.lists.iter().all(|(id, row)| {
            matches!(self.control(id), Some((item, None)) if item.kind == PanelKind::List
                && row.is_none_or(|r| usize::from(r) < item.rows.len()))
        });
        let list = |id: &str| match self.control(id) {
            Some((item, None)) if item.kind == PanelKind::List && item.drag => Some(item),
            _ => None,
        };
        let drop = event.drop.as_ref().is_none_or(|d| {
            let (Some(from), Some(to)) = (list(&d.from), list(&event.control)) else {
                return false;
            };
            usize::from(d.row) < from.rows.len()
                && d.at.is_none_or(|at| usize::from(at) < to.rows.len())
        });
        event.panel == self.id && control && fields && lists && drop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shop() -> Panel {
        serde_json::from_value(serde_json::json!({
            "id": "shop", "title": "Gun Shop",
            "items": [
                { "kind": "text", "text": "Pick a gun.\nPrices include tax." },
                { "kind": "list", "id": "stock", "rows": ["Pistol $5", "Rifle $20"], "selected": 0 },
                { "kind": "field", "id": "qty", "label": "How many", "text": "1", "max": 3 },
                { "kind": "buttons", "buttons": [{ "id": "buy", "label": "Buy" }] }
            ]
        }))
        .unwrap()
    }

    #[test]
    fn a_shop_panel_is_bounded_and_accepts_only_its_own_controls() {
        let panel = shop();
        assert_eq!(panel.problem(), None);
        let buy = PanelEvent {
            panel: "shop".into(),
            control: "buy".into(),
            fields: [("qty".into(), "2".into())].into(),
            lists: [("stock".into(), Some(1))].into(),
            drop: None,
        };
        assert!(panel.accepts(&buy));
        assert!(panel.accepts(&PanelEvent {
            control: "stock".into(),
            ..buy.clone()
        }));
        assert!(panel.accepts(&PanelEvent {
            control: "close".into(),
            ..buy.clone()
        }));
        for bad in [
            PanelEvent {
                control: "qty".into(),
                ..buy.clone()
            },
            PanelEvent {
                control: "sell".into(),
                ..buy.clone()
            },
            PanelEvent {
                panel: "bank".into(),
                ..buy.clone()
            },
            PanelEvent {
                fields: [("qty".into(), "1234".into())].into(),
                ..buy.clone()
            },
            PanelEvent {
                lists: [("stock".into(), Some(2))].into(),
                ..buy.clone()
            },
            PanelEvent {
                fields: [("stock".into(), "x".into())].into(),
                ..buy.clone()
            },
        ] {
            assert!(!panel.accepts(&bad), "{bad:?}");
        }
    }

    #[test]
    fn misshapen_panels_say_what_is_wrong() {
        let mut p = shop();
        p.items[1].selected = Some(2);
        assert!(p.problem().unwrap().contains("selected"));
        let mut p = shop();
        p.items[3].buttons[0].id = "stock".into();
        assert!(p.problem().unwrap().contains("two controls"));
        let mut p = shop();
        p.items[0].rows = vec!["x".into()];
        assert!(p.problem().unwrap().contains("no rows"));
        let mut p = shop();
        p.width = 2000;
        assert!(p.problem().is_some());
        let mut p = shop();
        p.items[3].buttons[0].id = "close".into();
        assert!(p.problem().is_some());
        let mut p = shop();
        p.items[0].drag = true;
        assert!(p.problem().unwrap().contains("no drag"));
    }

    #[test]
    fn text_looks_columns_icons_and_button_actions_are_bounded() {
        let panel = |item: serde_json::Value| -> Panel {
            serde_json::from_value(serde_json::json!({ "id": "menu", "items": [item] })).unwrap()
        };
        let ok = panel(
            serde_json::json!({ "kind": "text", "text": "Orders", "size": 18,
            "font": "impact", "color": [1, 0, 0, 1], "align": "center", "height": 60 }),
        );
        assert_eq!(ok.problem(), None);
        let list = panel(
            serde_json::json!({ "kind": "list", "id": "team", "columns": [0, 100],
            "rows": ["Ann\tRifleman", "Bo"], "icons": ["a:texture/x", ""] }),
        );
        assert_eq!(list.problem(), None);
        let button = panel(serde_json::json!({ "kind": "buttons", "buttons": [
            { "id": "quit", "label": "Quit", "action": "quit" }] }));
        assert_eq!(button.problem(), None);
        for bad in [
            serde_json::json!({ "kind": "text", "size": 2 }),
            serde_json::json!({ "kind": "text", "size": 100 }),
            serde_json::json!({ "kind": "text", "font": "no/slash" }),
            serde_json::json!({ "kind": "text", "color": [2, 0, 0, 1] }),
            serde_json::json!({ "kind": "text", "height": 10 }),
            serde_json::json!({ "kind": "field", "id": "f", "size": 12 }),
            serde_json::json!({ "kind": "field", "id": "f", "columns": [0] }),
            serde_json::json!({ "kind": "list", "id": "l", "rows": ["a\tb"] }),
            serde_json::json!({ "kind": "list", "id": "l", "columns": [10, 10] }),
            serde_json::json!({ "kind": "list", "id": "l", "columns": [0, 1, 2, 3, 4, 5, 6, 7, 8] }),
            serde_json::json!({ "kind": "list", "id": "l", "rows": ["a"], "icons": ["", ""] }),
            serde_json::json!({ "kind": "list", "id": "l", "rows": ["a"], "icons": ["not a texture"] }),
        ] {
            assert!(panel(bad.clone()).problem().is_some(), "{bad}");
        }
        // Only the three client actions exist.
        assert!(
            serde_json::from_value::<Panel>(serde_json::json!({ "id": "menu", "items": [
                { "kind": "buttons", "buttons": [{ "id": "x", "label": "X", "action": "format_disk" }] }] }))
            .is_err()
        );
    }

    #[test]
    fn a_menu_panel_has_pictures_a_background_and_textured_buttons() {
        let mut panel: Panel = serde_json::from_value(serde_json::json!({
            "id": "teams", "width": 640, "height": 480, "border": false, "modal": false,
            "background": { "texture": "aa:texture/menu", "slice": [8, 8, 8, 8], "tint": [1, 1, 1, 0.9] },
            "items": [
                { "kind": "image", "texture": "aa:texture/logo", "x": 20, "y": 10, "w": 200, "h": 60 },
                { "kind": "buttons", "buttons": [{
                    "id": "join", "label": "Join", "texture": "aa:texture/btn",
                    "hover_texture": "aa:texture/btn_hot", "color": [1, 1, 0, 1],
                    "x": 30, "y": 100, "w": 120, "h": 30 }] }
            ]
        }))
        .unwrap();
        assert_eq!(panel.problem(), None);
        assert!(!panel.border && !panel.modal);
        // The stock panel is bordered and modal, and says so by default.
        assert!(shop().border && shop().modal);
        panel.items[0].w = Some(641);
        assert!(panel.problem().unwrap().contains("largest panel"));
        panel.items[0].w = Some(200);
        panel.items[0].texture = "logo".into();
        assert!(panel.problem().unwrap().contains("texture id"));
        panel.items[0].texture = "aa:texture/logo".into();
        panel.items[1].buttons[0].texture.clear();
        assert!(panel.problem().unwrap().contains("hover texture needs"));
        panel.items[1].buttons[0].texture = "aa:texture/btn".into();
        panel.items[1].buttons[0].w = None;
        assert!(panel.problem().unwrap().contains("w with h"));
        panel.items[1].buttons[0].w = Some(120);
        panel.background.as_mut().unwrap().tint = Some([2.0, 0.0, 0.0, 1.0]);
        assert!(panel.problem().unwrap().contains("background tint"));
        let mut p = shop();
        p.items[0].texture = "aa:texture/x".into();
        assert!(p.problem().unwrap().contains("no texture"));
    }

    fn backpack_and_chest() -> Panel {
        serde_json::from_value(serde_json::json!({
            "id": "chest", "title": "Chest",
            "items": [
                { "kind": "list", "id": "pack", "rows": ["Bread", "Rope"], "drag": true },
                { "kind": "list", "id": "chest", "rows": ["Gold"], "drag": true },
                { "kind": "list", "id": "log", "rows": ["opened"] }
            ]
        }))
        .unwrap()
    }

    #[test]
    fn a_row_drops_only_between_lists_that_drag_and_onto_rows_they_have() {
        let panel = backpack_and_chest();
        assert_eq!(panel.problem(), None);
        let drop = |control: &str, from: &str, row: u16, at: Option<u16>| PanelEvent {
            panel: "chest".into(),
            control: control.into(),
            drop: Some(PanelDrop {
                from: from.into(),
                row,
                at,
            }),
            ..PanelEvent::default()
        };
        assert!(panel.accepts(&drop("chest", "pack", 1, None)));
        assert!(panel.accepts(&drop("chest", "pack", 0, Some(0))));
        assert!(panel.accepts(&drop("pack", "chest", 0, Some(1))));
        assert!(panel.accepts(&drop("pack", "pack", 1, Some(0))));
        for bad in [
            drop("chest", "pack", 2, None),
            drop("chest", "pack", 0, Some(1)),
            drop("log", "pack", 0, None),
            drop("chest", "log", 0, None),
            drop("chest", "nowhere", 0, None),
        ] {
            assert!(!panel.accepts(&bad), "{bad:?}");
        }
    }
}

#[cfg(test)]
mod place_tests {
    use super::*;

    fn item(json: &str) -> Result<PanelItem, serde_json::Error> {
        serde_json::from_str(json)
    }

    #[test]
    fn text_and_list_items_may_be_placed_but_not_pictured() {
        let text = item(r#"{"kind":"text","text":"Hi","x":20,"y":30,"w":300}"#).unwrap();
        assert_eq!(text.problem(), None);
        let list =
            item(r#"{"kind":"list","id":"a","rows":[],"x":0,"y":40,"w":200,"height":80}"#).unwrap();
        assert_eq!(list.problem(), None);
        let half = item(r#"{"kind":"text","text":"Hi","x":20}"#).unwrap();
        assert!(half.problem().is_some());
        let wide = item(r#"{"kind":"text","text":"Hi","w":50}"#).unwrap();
        assert!(wide.problem().is_some());
        let picture =
            item(r#"{"kind":"text","text":"Hi","x":1,"y":1,"texture":"a:texture/b"}"#).unwrap();
        assert!(picture.problem().is_some());
        let field = item(r#"{"kind":"field","id":"f","x":1,"y":1}"#).unwrap();
        assert!(field.problem().is_some());
    }

    #[test]
    fn a_list_may_have_a_dark_field_and_text_colour_but_no_other_item_a_back() {
        let list =
            item(r#"{"kind":"list","id":"a","rows":[],"back":[0,0,0,0.8],"color":[1,1,1,1]}"#)
                .unwrap();
        assert_eq!(list.problem(), None);
        let out_of_range = item(r#"{"kind":"list","id":"a","back":[0,0,0,2]}"#);
        assert!(out_of_range.is_err() || out_of_range.unwrap().problem().is_some());
        let text = item(r#"{"kind":"text","text":"Hi","back":[0,0,0,1]}"#).unwrap();
        assert!(text.problem().is_some());
        let image = item(
            r#"{"kind":"image","texture":"a:texture/b","x":0,"y":0,"w":4,"h":4,"color":[1,1,1,1]}"#,
        )
        .unwrap();
        assert!(image.problem().is_some());
    }
}
