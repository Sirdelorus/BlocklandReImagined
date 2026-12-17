//! Retained control tree built from an authored layout (`schema::Control`),
//! laid out with Torque's resize rules, drawn with the original skins, and
//! driven by input. Screens own a `View` and react to its `ViewEvent`s.

use crate::draw::{DrawList, Filter};
use crate::geom::{self, Rect, Rgba, WHITE};
use crate::input::{Chord, Key, Modifiers, MouseButton};
use crate::ml;
use crate::pack::{Pack, TexKey};
use crate::schema::{Control, HSizing, Justify, Style, VSizing};
use crate::text::{self, Font};
use bri_console::Clamp;
use std::collections::HashMap;

pub type NodeId = usize;

/// Window skin piece indices (Torque GuiWindowCtrl bitmap array).
mod win {
    pub const CLOSE: usize = 0;
    pub const MAXIMIZE: usize = 3;
    pub const NORMAL: usize = 6;
    pub const MINIMIZE: usize = 9;
    pub const TOP_LEFT: usize = 12;
    pub const TOP_RIGHT: usize = 13;
    pub const TOP: usize = 14;
    pub const LEFT: usize = 18;
    pub const RIGHT: usize = 19;
    pub const BOTTOM_LEFT: usize = 20;
    pub const BOTTOM: usize = 21;
    pub const BOTTOM_RIGHT: usize = 22;
}
/// Scroll skin parts × 3 states (Torque GuiScrollCtrl bitmap array).
mod scroll {
    pub const UP: usize = 0;
    pub const DOWN: usize = 1;
    pub const THUMB_TOP: usize = 2;
    pub const THUMB: usize = 3;
    pub const THUMB_BOTTOM: usize = 4;
    pub const PAGE: usize = 5;
    pub const STATES: usize = 3;
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    None,
    Bool(bool),
    Num(f32),
    Text(String),
    /// Selected item id (popups, lists); `None` = nothing selected.
    Selected(Option<i64>),
}

#[derive(Debug, Clone)]
pub struct NodeState {
    pub visible: bool,
    pub active: bool,
    pub text: Option<String>,
    pub bitmap: Option<String>,
    /// Host texture, sampled over its complete normalized UV rectangle.
    pub external_texture: Option<u64>,
    /// The host texture's size in texels, which [`NodeState::slice`] and a
    /// button's hover picture need.
    pub external_size: Option<[u32; 2]>,
    /// Texels kept at the left, top, right and bottom edges of the external
    /// texture at their own size while the middle stretches (nine-slice).
    pub slice: Option<[i32; 4]>,
    /// A bitmap button's host texture while the pointer is over it.
    pub hover_texture: Option<u64>,
    /// mColor for bitmap buttons, colour for swatches, setColor tint for bitmaps.
    pub tint: Option<Rgba>,
    pub value: Value,
    /// Popup/list items: (text, id). List text uses `\t` to separate columns.
    pub items: Vec<(String, i64)>,
    /// List section headers. Ordinary rows in a grouped list are indented.
    pub section_rows: Vec<i64>,
    /// List items (ids) drawn in the warning colour: a row that needs the
    /// player's attention.
    pub flagged: Vec<i64>,
    /// List items (ids) that cannot be picked or fired: drawn greyed out, a
    /// click neither selects them nor fires events (Start Game's map list
    /// when a mode plays on its own row).
    pub disabled_items: Vec<i64>,
    /// A host texture drawn at the left of each list row, by row; the
    /// list's `columns` start after it.
    pub row_icons: Vec<Option<u64>>,
    /// A list's rows' text colour, over its style's.
    pub text_color: Option<Rgba>,
    /// A scroll area's field colour, over its style's.
    pub back: Option<Rgba>,
    /// Optional local disclosure groups; item IDs and selected values stay intact.
    pub popup_groups: HashMap<i64, String>,
    /// Gameplay search words, without changing the displayed or authored identity.
    pub popup_aliases: HashMap<i64, String>,
    /// Vertical scroll offset (scroll controls).
    pub scroll_y: i32,
    pub cursor: usize,
    /// Selection anchor in char indices. When it differs from `cursor`,
    /// the edit shows a selection spanning both (Shift+arrows, Ctrl/Cmd+A,
    /// mouse drag); when equal or None the caret is collapsed.
    pub select_anchor: Option<usize>,
    /// Animation frame (animated bitmaps).
    pub frame: usize,
    /// Text-list row height from the profile font (`View::measure`).
    pub row_height: i32,
    /// How far the player dragged this window from its laid-out place.
    pub moved: (i32, i32),
    /// How much the player widened and heightened this window.
    pub resized: (i32, i32),
    /// Maximized to fill its parent (`canMaximize`).
    pub maximized: bool,
    /// Minimized to its title bar of this height (`canMinimize`).
    pub minimized: Option<i32>,
    /// A player name or clan tag box: takes every character
    /// `bri_console::names::name_char` allows, not only Windows-1252.
    pub name_text: bool,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub ctrl: Control,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    /// Absolute rectangle in logical pixels after layout.
    pub rect: Rect,
    pub state: NodeState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Click,
    RightClick,
    DoubleClick,
    /// Value changed by the user (checkbox, radio, slider, popup, list, edit).
    Changed,
    /// Enter pressed in a text edit (`altCommand`) or list double-click.
    Submit,
    /// Mouse entered the control (menu hover sounds).
    Hover,
    /// Window close button.
    Close,
    /// A text list row's check box (its `checkColumn`) was clicked: one
    /// click, no double-click, so a list can be ticked down row by row.
    /// [`View::selected`] is the row, selected by the same click.
    Toggle,
    /// A row dragged out of a list that lets rows be dragged (its
    /// `dragRows`) was let go over this list, which lets them too.
    /// [`View::take_drop`] says which row went where.
    Drop,
}

/// A row being dragged out of a list with `dragRows`.
#[derive(Debug, Clone)]
struct RowDrag {
    list: NodeId,
    item: i64,
    text: String,
    from: (i32, i32),
    /// Moved far enough from the press to be a drag, not a click.
    moving: bool,
}

/// How far a pressed row moves before it is dragged.
const ROW_DRAG_START: i32 = 4;

/// A row let go over a list: [`EventKind::Drop`]'s detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowDrop {
    /// The list the row came from, and the row's item id there.
    pub from: NodeId,
    pub item: i64,
    /// The list it was dropped on, and the row it was dropped on there
    /// (none when let go below the last row).
    pub to: NodeId,
    pub at: Option<i64>,
}

/// A text list cell drawn as a check box in the list's `checkColumn`:
/// ticked or not, and whether it can be changed. Any other text in that
/// column draws as text.
pub fn check_cell(on: bool, active: bool) -> &'static str {
    match (on, active) {
        (false, true) => "[ ]",
        (true, true) => "[x]",
        (false, false) => "[-]",
        (true, false) => "[#]",
    }
}

pub const MIXED_CHECK_CELL: &str = "[~]";

/// The check box a [`check_cell`] stands for: (ticked, can change).
fn parse_check_cell(text: &str) -> Option<(bool, bool)> {
    Some(match text {
        "[ ]" | MIXED_CHECK_CELL => (false, true),
        "[x]" => (true, true),
        "[-]" => (false, false),
        "[#]" => (true, false),
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewEvent {
    pub node: NodeId,
    pub kind: EventKind,
}

/// An open GuiPopUpMenuCtrl list (GuiPopupTextListCtrl in Torque).
#[derive(Debug, Clone, Copy)]
struct Popup {
    node: NodeId,
    /// List rectangle including its 1px frame.
    rect: Rect,
    row_h: i32,
    /// Rows visible at once; fewer than the item count adds a scroll bar.
    rows: usize,
    capacity: usize,
    /// First visible item.
    scroll: usize,
    /// Highlighted item (mouse hover or keyboard cursor).
    hover: Option<usize>,
    /// Opened by the current press: releasing over a row selects it.
    dragging: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PopupRow {
    Item(usize),
    Group(String),
    Back,
}

impl Popup {
    fn scroll_bar(&self, items: usize) -> Option<Rect> {
        (items > self.rows).then(|| {
            Rect::new(
                self.rect.right() - 1 - POPUP_BAR,
                self.rect.y + 1,
                POPUP_BAR,
                self.rect.h - 2,
            )
        })
    }
    fn row_at(&self, x: i32, y: i32, items: usize) -> Option<usize> {
        let in_bar = self.scroll_bar(items).is_some_and(|b| b.contains(x, y));
        (self.rect.contains(x, y) && !in_bar)
            .then(|| self.scroll + ((y - self.rect.y - 1).max(0) / self.row_h.max(1)) as usize)
            .filter(|&i| i < items && i < self.scroll + self.rows)
    }
    fn scroll_to(&mut self, i: usize, items: usize) {
        if i < self.scroll {
            self.scroll = i;
        } else if i >= self.scroll + self.rows {
            self.scroll = i + 1 - self.rows;
        }
        self.scroll = self.scroll.min(items.saturating_sub(self.rows));
    }
}

/// Thumb (y, height) on a scroll track showing `visible` of `content`
/// pixels scrolled by `offset`, or `None` when everything fits.
fn thumb(
    track_y: i32,
    track_h: i32,
    content: i32,
    visible: i32,
    offset: i32,
) -> Option<(i32, i32)> {
    let content = content.max(1);
    if content <= visible || track_h <= 12 {
        return None;
    }
    let th = ((track_h as i64 * visible as i64) / content as i64).max(16) as i32;
    let max_scroll = content - visible;
    let ty = track_y + ((track_h - th) as i64 * offset as i64 / max_scroll.max(1) as i64) as i32;
    Some((ty, th))
}

/// Lowercased, trimmed item text the type-to-filter search matches against.
fn search_key(text: &str) -> String {
    text.trim().to_lowercase()
}

/// "NONE" (the Wrench's datablock lists) and "-" (the event editor) stay at
/// the top of a filtered list so clearing a choice is always one row away.
fn pinned_key(key: &str) -> bool {
    key == "none" || key == "-"
}

/// Type-to-filter order for `keys` (from `search_key`) under a lowercase
/// `query`: every row when the query is empty, otherwise the pinned rows,
/// then rows starting with the query, then rows merely containing it, each
/// group in list order.
fn filter_keys(keys: &[String], query: &str, out: &mut Vec<usize>) {
    out.clear();
    if query.is_empty() {
        out.extend(0..keys.len());
        return;
    }
    out.extend((0..keys.len()).filter(|&i| pinned_key(&keys[i])));
    rank_matches(keys, query, |k| !pinned_key(k), out);
}

/// Appends the indices of `keys` (lowercase) matching a lowercase, non-empty
/// `query` and passing `keep`: those starting with it, then those merely
/// containing it, each group in list order.
fn rank_matches(keys: &[String], query: &str, keep: impl Fn(&str) -> bool, out: &mut Vec<usize>) {
    out.extend((0..keys.len()).filter(|&i| keep(&keys[i]) && keys[i].starts_with(query)));
    out.extend(
        (0..keys.len())
            .filter(|&i| keep(&keys[i]) && !keys[i].starts_with(query) && keys[i].contains(query)),
    );
    // Gameplay queries often name the subject and verb in a different order
    // from the authored label. Keep exact phrases first, then match all words.
    if query.split_whitespace().count() > 1 {
        out.extend((0..keys.len()).filter(|&i| {
            keep(&keys[i])
                && !keys[i].contains(query)
                && query.split_whitespace().all(|word| keys[i].contains(word))
        }));
    }
}

/// The type-to-filter search for lists a screen builds itself: indices of
/// `texts` matching `query` in any case, those starting with it before
/// those merely containing it, each group in list order. Every row when
/// the query is blank.
pub fn search_rows<S: AsRef<str>>(texts: &[S], query: &str) -> Vec<usize> {
    let query = search_key(query);
    if query.is_empty() {
        return (0..texts.len()).collect();
    }
    let keys: Vec<String> = texts.iter().map(|t| search_key(t.as_ref())).collect();
    let mut out = Vec::new();
    rank_matches(&keys, &query, |_| true, &mut out);
    out
}

/// The rows (item indices, in display order) a dropdown shows for `query`.
pub fn filter_popup_items(items: &[(String, i64)], query: &str) -> Vec<usize> {
    let keys: Vec<String> = items.iter().map(|(t, _)| search_key(t)).collect();
    let mut out = Vec::new();
    filter_keys(&keys, &query.to_lowercase(), &mut out);
    out
}

/// Popup list scroll bar width (the blockscroll arrow pieces are 14px wide).
const POPUP_BAR: i32 = 14;
const SCROLL_SKIN: &str = "base/client/ui/blockscroll";

#[derive(Debug, Clone)]
pub struct View {
    pub nodes: Vec<Node>,
    pub root: NodeId,
    pub names: HashMap<String, NodeId>,
    pub hover: Option<NodeId>,
    pub pressed: Option<(NodeId, MouseButton)>,
    pub focus: Option<NodeId>,
    popup: Option<Popup>,
    /// What the player typed into the open dropdown (type-to-filter).
    popup_query: String,
    /// `search_key` of each item of the open dropdown.
    popup_keys: Vec<String>,
    /// Item indices the open dropdown shows, in order; `Popup::hover` and
    /// `Popup::scroll` index this.
    popup_shown: Vec<PopupRow>,
    popup_group: Option<String>,
    /// Scroll control whose thumb is being dragged: (control, grab offset,
    /// up arrow height, down arrow height).
    scroll_drag: Option<(NodeId, i32, i32, i32)>,
    /// Window being dragged by its title bar: (window, last mouse x, y).
    window_drag: Option<(NodeId, i32, i32)>,
    /// Window being resized by its right and/or bottom edge: (window, last
    /// mouse x, y, width, height).
    window_resize: Option<(NodeId, i32, i32, bool, bool)>,
    /// Single-line edit being drag-selected: (control, char index under the
    /// press point, absolute x of every character boundary).
    edit_drag: Option<(NodeId, usize, Vec<i32>)>,
    last_click: Option<(NodeId, u64)>,
    pub time_ms: u64,
    canvas: (i32, i32),
    /// Last mouse position (logical pixels).
    pub mouse: (i32, i32),
    close_hot: bool,
    /// The link of an ML text control the last press landed on (its
    /// `onURL`), with that press's `Click`.
    pub link: Option<String>,
    /// A detached control that is still pressed, by name: the control a
    /// rebuild adds under that name takes the press, so a rebuild between
    /// press and release (a refresh from the host) does not lose the click.
    pressed_rebuilt: Option<(NodeId, String)>,
    /// The same for a detached control whose dropdown is still open.
    popup_rebuilt: Option<(NodeId, String)>,
    row_drag: Option<RowDrag>,
    dropped: Option<RowDrop>,
}

/// How close to a resizable window's right or bottom edge a press resizes it.
const RESIZE_EDGE: i32 = 6;

/// `r` moved as little as possible to lie inside `within` (its top-left
/// corner stays visible when it is the larger).
fn keep_inside(r: Rect, within: Rect) -> Rect {
    let x = r.x.min(within.right() - r.w).max(within.x);
    let y = r.y.min(within.bottom() - r.h).max(within.y);
    Rect::new(x, y, r.w, r.h)
}

/// A list row that needs attention (see `NodeState::flagged`).
const WARNING: Rgba = [179, 38, 30, 255];

fn authored_rect(c: &Control) -> Rect {
    Rect::new(c.position[0], c.position[1], c.extent[0], c.extent[1])
}

fn initial_value(c: &Control) -> Value {
    match c.class.as_str() {
        "GuiCheckBoxCtrl" | "GuiRadioCtrl" => {
            Value::Bool(c.field("value").is_some_and(|v| v == "1"))
        }
        "GuiSliderCtrl" => Value::Num(c.field("value").and_then(|v| v.parse().ok()).unwrap_or(0.0)),
        "GuiTextEditCtrl" | "GuiMLTextEditCtrl" => Value::Text(c.text.clone().unwrap_or_default()),
        "GuiPopUpMenuCtrl" | "GuiTextListCtrl" => Value::Selected(None),
        "GuiProgressCtrl" | "GuiHealthBarHud" => Value::Num(0.0),
        _ => Value::None,
    }
}

impl View {
    pub fn new(layout: &Control) -> View {
        let mut v = View {
            nodes: Vec::new(),
            root: 0,
            names: HashMap::new(),
            hover: None,
            pressed: None,
            focus: None,
            popup: None,
            pressed_rebuilt: None,
            popup_rebuilt: None,
            row_drag: None,
            dropped: None,
            popup_query: String::new(),
            popup_keys: Vec::new(),
            popup_shown: Vec::new(),
            popup_group: None,
            scroll_drag: None,
            edit_drag: None,
            window_drag: None,
            window_resize: None,
            last_click: None,
            time_ms: 0,
            canvas: (640, 480),
            mouse: (-1, -1),
            close_hot: false,
            link: None,
        };
        v.root = v.insert(layout, None);
        v
    }

    fn insert(&mut self, c: &Control, parent: Option<NodeId>) -> NodeId {
        let id = self.nodes.len();
        let mut ctrl = c.clone();
        ctrl.children = Vec::new();
        self.nodes.push(Node {
            state: NodeState {
                visible: c.visible,
                active: true,
                text: None,
                bitmap: None,
                external_texture: None,
                external_size: None,
                slice: None,
                hover_texture: None,
                tint: None,
                value: initial_value(c),
                items: Vec::new(),
                section_rows: Vec::new(),
                popup_groups: HashMap::new(),
                popup_aliases: HashMap::new(),
                flagged: Vec::new(),
                disabled_items: Vec::new(),
                row_icons: Vec::new(),
                text_color: None,
                back: None,
                scroll_y: 0,
                cursor: 0,
                select_anchor: None,
                frame: 0,
                row_height: 16,
                moved: (0, 0),
                resized: (0, 0),
                maximized: false,
                minimized: None,
                name_text: false,
            },
            ctrl,
            parent,
            children: Vec::new(),
            rect: authored_rect(c),
        });
        if let Some(n) = &c.name {
            self.names.entry(n.clone()).or_insert(id);
            if let Some((old, _)) = self.pressed_rebuilt.take_if(|(_, p)| p == n)
                && let Some((pressed, _)) = &mut self.pressed
                && *pressed == old
            {
                *pressed = id;
                if let Some(drag) = self.row_drag.as_mut().filter(|d| d.list == old) {
                    drag.list = id;
                }
            }
            if let Some((old, _)) = self.popup_rebuilt.take_if(|(_, p)| p == n)
                && let Some(open) = &mut self.popup
                && open.node == old
            {
                open.node = id;
            }
        }
        for ch in &c.children {
            let cid = self.insert(ch, Some(id));
            self.nodes[id].children.push(cid);
        }
        id
    }

    /// Add a runtime-created control (script-built HUD, brick tiles, …).
    pub fn add(&mut self, parent: NodeId, c: Control) -> NodeId {
        let id = self.insert(&c, Some(parent));
        self.nodes[parent].children.push(id);
        id
    }

    /// Remove all children of `parent` (nodes stay allocated but detached).
    pub fn clear_children(&mut self, parent: NodeId) {
        let kids = std::mem::take(&mut self.nodes[parent].children);
        for k in kids {
            self.detach(k);
        }
    }

    fn detach(&mut self, id: NodeId) {
        let kids = std::mem::take(&mut self.nodes[id].children);
        for k in kids {
            self.detach(k);
        }
        self.nodes[id].parent = None;
        self.nodes[id].state.visible = false;
        if let Some(n) = self.nodes[id].ctrl.name.clone() {
            if self.pressed.is_some_and(|(p, _)| p == id) {
                self.pressed_rebuilt = Some((id, n.clone()));
            }
            if self.popup.as_ref().is_some_and(|p| p.node == id) {
                self.popup_rebuilt = Some((id, n.clone()));
            }
            if self.names.get(&n) == Some(&id) {
                self.names.remove(&n);
            }
        }
        if self.focus == Some(id) {
            self.focus = None;
        }
        if self.hover == Some(id) {
            self.hover = None;
        }
    }

    /// Move a control, keeping its state (typed text, picks), under another
    /// parent at `position`, drawn last there, like Torque's `add` of a
    /// control that already has a parent.
    pub fn reparent(&mut self, id: NodeId, parent: NodeId, position: [i32; 2]) {
        if let Some(old) = self.nodes[id].parent {
            self.nodes[old].children.retain(|k| *k != id);
        }
        self.nodes[id].parent = Some(parent);
        self.nodes[parent].children.push(id);
        self.nodes[id].ctrl.position = position;
    }

    /// Move a child to the end of its parent's list (drawn last / on top),
    /// like Torque `pushToBack`.
    pub fn push_to_back(&mut self, id: NodeId) {
        if let Some(p) = self.nodes[id].parent {
            let kids = &mut self.nodes[p].children;
            kids.retain(|k| *k != id);
            kids.push(id);
        }
    }

    pub fn id(&self, name: &str) -> Option<NodeId> {
        self.names.get(name).copied()
    }
    /// Find a control by its original command string.
    pub fn by_command(&self, command: &str) -> Option<NodeId> {
        self.walk()
            .find(|&n| self.nodes[n].ctrl.command.as_deref() == Some(command))
    }
    /// The yes (or no) button of a message box: the one whose command
    /// calls the dialog's `yesCallback` (`noCallback`), however the layout
    /// wires it ([`message_answer`]).
    pub fn answer_button(&self, yes: bool) -> Option<NodeId> {
        self.walk().find(|&n| {
            self.nodes[n]
                .ctrl
                .command
                .as_deref()
                .and_then(message_answer)
                == Some(yes)
        })
    }
    /// Find a control by displayed/authored text within a class.
    pub fn by_text(&self, class: &str, text: &str) -> Option<NodeId> {
        self.walk()
            .find(|&n| self.nodes[n].ctrl.class == class && self.text_of(n) == text)
    }
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }
    pub fn state(&mut self, id: NodeId) -> &mut NodeState {
        &mut self.nodes[id].state
    }
    /// Show `icon` in a bitmap control; [`IconRef::None`] restores the
    /// layout's own image (its authored placeholder).
    ///
    /// [`IconRef::None`]: crate::api::IconRef::None
    pub fn set_icon(&mut self, id: NodeId, icon: &crate::api::IconRef) {
        use crate::api::IconRef;
        let state = &mut self.nodes[id].state;
        state.bitmap = match icon {
            IconRef::Pack(p) => Some(p.clone()),
            _ => None,
        };
        state.external_texture = match icon {
            IconRef::External(id) => Some(*id),
            _ => None,
        };
    }
    pub fn text_of(&self, id: NodeId) -> String {
        let n = &self.nodes[id];
        n.state
            .text
            .clone()
            .or_else(|| n.ctrl.text.clone())
            .unwrap_or_default()
    }
    pub fn set_text(&mut self, id: NodeId, t: impl Into<String>) {
        let t = t.into();
        let n = &mut self.nodes[id];
        if matches!(n.state.value, Value::Text(_)) {
            n.state.cursor = t.chars().count();
            n.state.select_anchor = None;
            n.state.value = Value::Text(t.clone());
        }
        n.state.text = Some(t);
    }
    pub fn set_visible(&mut self, id: NodeId, v: bool) {
        self.nodes[id].state.visible = v;
    }
    pub fn set_active(&mut self, id: NodeId, v: bool) {
        self.nodes[id].state.active = v;
    }
    /// The list's disabled rows (by item id); a click on one neither selects
    /// it nor fires events, and its text draws greyed out.
    pub fn set_disabled_items<I>(&mut self, id: NodeId, items: I)
    where
        I: IntoIterator<Item = i64>,
    {
        if let Some(n) = self.nodes.get_mut(id) {
            n.state.disabled_items = items.into_iter().collect();
        }
    }
    pub fn bool_value(&self, id: NodeId) -> bool {
        matches!(self.nodes[id].state.value, Value::Bool(true))
    }
    pub fn set_bool(&mut self, id: NodeId, v: bool) {
        self.nodes[id].state.value = Value::Bool(v);
    }
    pub fn edit_text(&self, id: NodeId) -> String {
        match &self.nodes[id].state.value {
            Value::Text(t) => t.clone(),
            _ => self.text_of(id),
        }
    }
    pub fn selected(&self, id: NodeId) -> Option<i64> {
        match self.nodes[id].state.value {
            Value::Selected(s) => s,
            _ => None,
        }
    }
    pub fn select(&mut self, id: NodeId, sel: Option<i64>) {
        self.nodes[id].state.value = Value::Selected(sel);
    }
    pub fn selected_text(&self, id: NodeId) -> Option<String> {
        let s = self.selected(id)?;
        self.nodes[id]
            .state
            .items
            .iter()
            .find(|(_, i)| *i == s)
            .map(|(t, _)| t.clone())
    }
    pub fn num(&self, id: NodeId) -> f32 {
        match self.nodes[id].state.value {
            Value::Num(v) => v,
            _ => 0.0,
        }
    }
    pub fn set_num(&mut self, id: NodeId, v: f32) {
        self.nodes[id].state.value = Value::Num(v);
    }

    /// Visible = this node and all ancestors visible.
    pub fn is_shown(&self, mut id: NodeId) -> bool {
        loop {
            let n = &self.nodes[id];
            if !n.state.visible {
                return false;
            }
            match n.parent {
                Some(p) => id = p,
                None => return id == self.root,
            }
        }
    }

    /// Depth-first ids in tree (draw) order.
    pub fn walk(&self) -> impl Iterator<Item = NodeId> + '_ {
        let mut stack = vec![self.root];
        std::iter::from_fn(move || {
            let id = stack.pop()?;
            stack.extend(self.nodes[id].children.iter().rev());
            Some(id)
        })
    }

    // ---------------------------------------------------------------- layout

    /// Lay out for a logical canvas. The root always fills the canvas
    /// (GuiCanvas::maintainSizing); children follow GuiControl::parentResized
    /// from their authored extents.
    pub fn layout(&mut self, w: i32, h: i32) {
        self.canvas = (w, h);
        let root = self.root;
        let authored = authored_rect(&self.nodes[root].ctrl);
        self.nodes[root].rect = Rect::new(0, 0, w, h);
        self.layout_children(root, (authored.w, authored.h), Rect::new(0, 0, w, h));
    }

    /// Lay out again for the current canvas (after content changed size).
    pub fn relayout(&mut self) {
        let (w, h) = self.canvas;
        self.layout(w, h);
    }

    fn layout_children(&mut self, id: NodeId, old_parent: (i32, i32), parent_rect: Rect) {
        let is_scroll = self.nodes[id].ctrl.class == "GuiScrollCtrl";
        let scroll_y = self.nodes[id].state.scroll_y;
        let kids = self.nodes[id].children.clone();
        for k in kids {
            let c = &self.nodes[k].ctrl;
            let a = authored_rect(c);
            let r = resize(
                a,
                c.h_sizing,
                c.v_sizing,
                c.min_extent,
                old_parent,
                (parent_rect.w, parent_rect.h),
            );
            let mut abs = r.offset(parent_rect.x, parent_rect.y);
            let (moved, resized) = (self.nodes[k].state.moved, self.nodes[k].state.resized);
            if resized != (0, 0) {
                abs.w = (abs.w + resized.0).min(parent_rect.w);
                abs.h = (abs.h + resized.1).min(parent_rect.h);
            }
            if moved != (0, 0) || resized != (0, 0) {
                abs = keep_inside(abs.offset(moved.0, moved.1), parent_rect);
            }
            if self.nodes[k].state.maximized {
                abs = parent_rect;
            } else if let Some(title) = self.nodes[k].state.minimized {
                abs.h = title;
            }
            if is_scroll {
                abs = abs.offset(0, -scroll_y);
            }
            // Like Torque's GuiTextListCtrl::setSize, a list grows to hold every
            // row; its scroll parent clips and scrolls it. Otherwise rows past
            // the authored extent are clipped away and cannot be reached.
            if self.nodes[k].ctrl.class == "GuiTextListCtrl" {
                abs.h = abs.h.max(self.list_height(k));
                // `fitParentWidth`: fill the parent, less the given gutter.
                if let Some(gutter) = self.nodes[k]
                    .ctrl
                    .field("fitParentWidth")
                    .and_then(|g| g.parse::<i32>().ok())
                {
                    abs.w = (parent_rect.w - gutter).max(0);
                }
            }
            // GuiConsole sizes itself to its log: one row per line, at least
            // as wide as the scroll area it sits in.
            if self.nodes[k].ctrl.class == "GuiConsole" {
                abs.h = self.list_height(k);
                abs.w = abs.w.max(parent_rect.w - a.x);
            }
            self.nodes[k].rect = abs;
            self.layout_children(k, (a.w, a.h), abs);
        }
    }

    // ------------------------------------------------------------- rendering

    pub fn draw(&self, pack: &Pack, dl: &mut DrawList) {
        self.draw_node(pack, dl, self.root);
        if let Some(p) = &self.popup {
            self.draw_popup_list(pack, dl, p);
        }
        if let Some(drag) = self.row_drag.as_ref().filter(|d| d.moving) {
            self.draw_dragged_row(pack, dl, drag);
        }
    }

    /// The dragged row follows the pointer, highlighted as its list
    /// draws a selected row.
    fn draw_dragged_row(&self, pack: &Pack, dl: &mut DrawList, drag: &RowDrag) {
        let Some(style) = self.style(pack, drag.list) else {
            return;
        };
        let rh = self.list_row_height(pack, drag.list);
        let w = self.nodes[drag.list].rect.w;
        let row = Rect::new(self.mouse.0 + 8, self.mouse.1 - rh / 2, w, rh);
        dl.fill(row, style.fill_color_hl.unwrap_or([128, 128, 255, 255]));
        let text = drag.text.split('\t').collect::<Vec<_>>().join("  ");
        let cell = Rect::new(row.x + 2, row.y, row.w - 2, rh);
        if dl.push_clip(cell) {
            self.draw_text_outlined(
                pack,
                dl,
                drag.list,
                cell,
                &text,
                Some(Justify::Left),
                None,
                false,
            );
            dl.pop_clip();
        }
    }

    fn style<'a>(&self, pack: &'a Pack, id: NodeId) -> Option<&'a Style> {
        pack.data.styles.get(&self.nodes[id].ctrl.style)
    }

    /// Profile font, falling back to GuiDefaultProfile's and then Arial 14
    /// (Torque's GuiControlProfile defaults for profiles without fontType).
    fn font_id<'a>(pack: &'a Pack, style: &'a Style) -> Option<&'a str> {
        style
            .font
            .as_deref()
            .or_else(|| {
                pack.data
                    .styles
                    .get("GuiDefaultProfile")
                    .and_then(|d| d.font.as_deref())
            })
            .or_else(|| {
                pack.data
                    .fonts
                    .contains_key("arial_14")
                    .then_some("arial_14")
            })
    }

    fn profile_font<'a>(pack: &'a Pack, profile: &str) -> Option<Font<'a>> {
        let style = pack.data.styles.get(profile)?;
        Font::get(pack, Self::font_id(pack, style)?)
    }

    /// Line height of a profile's font, or 0 without one.
    pub fn profile_line_height(pack: &Pack, profile: &str) -> i32 {
        Self::profile_font(pack, profile).map_or(0, |font| font.line_height())
    }

    /// Height a `GuiMLTextCtrl` of this profile reflows `text` to at
    /// `width`, line by line as `draw_ml` lays it out.
    pub fn ml_height(pack: &Pack, profile: &str, text: &str, width: i32) -> i32 {
        Self::ml_layout(pack, profile, None, 0, text, width).map_or(0, |l| l.height)
    }

    /// The link under `point` in ML text laid out in `rect`, as
    /// `GuiMLTextCtrl::onMouseDown` finds the clicked atom's URL.
    pub fn ml_link_at(
        pack: &Pack,
        profile: &str,
        text: &str,
        rect: Rect,
        point: (i32, i32),
    ) -> Option<String> {
        let layout = Self::ml_layout(pack, profile, None, 0, text, rect.w)?;
        layout
            .link_at(point.0 - rect.x, point.1 - rect.y)
            .map(str::to_string)
    }

    /// `GuiMLTextCtrl::scrollToTag`: scroll the control's scroll parent so
    /// its `<tag:id>` is at the top. False when it has no such tag.
    pub fn scroll_to_tag(&mut self, pack: &Pack, id: NodeId, tag: &str) -> bool {
        let text = self.text_of(id);
        let Some(y) = Self::ml_layout(
            pack,
            &self.nodes[id].ctrl.style,
            None,
            0,
            &text,
            self.nodes[id].rect.w,
        )
        .and_then(|l| l.anchor_y(tag)) else {
            return false;
        };
        let Some(scroll) = self.nodes[id]
            .parent
            .filter(|&p| self.nodes[p].ctrl.class == "GuiScrollCtrl")
        else {
            return false;
        };
        let top = self.nodes[id].ctrl.position[1];
        self.scroll_to(scroll, top + y);
        true
    }

    fn ml_layout(
        pack: &Pack,
        profile: &str,
        tint: Option<Rgba>,
        line_spacing: i32,
        text: &str,
        width: i32,
    ) -> Option<ml::Layout> {
        let style = pack.data.styles.get(profile)?;
        let font = Font::get(pack, Self::font_id(pack, style)?)?;
        let defaults = ml::MlDefaults {
            font: font.id,
            // A runtime tint overrides the profile colour.
            color: tint.or(style.font_color).unwrap_or(geom::BLACK),
            palette: &style.font_colors,
            allow_color_chars: true,
            justify: Justify::Left,
            line_spacing,
            link: ml::profile_link(&style.font_colors, 4).unwrap_or(ml::DEFAULT_LINK),
            link_hl: ml::profile_link(&style.font_colors, 5).unwrap_or(ml::DEFAULT_LINK_HL),
        };
        Some(ml::layout(pack, text, width, &defaults))
    }

    /// `getPixelWidth`: the width of a control's text in its profile font.
    pub fn pixel_width(&self, pack: &Pack, id: NodeId) -> i32 {
        Self::profile_text_width(pack, &self.nodes[id].ctrl.style, &self.text_of(id))
    }

    pub fn profile_text_width(pack: &Pack, profile: &str, text: &str) -> i32 {
        Self::profile_font(pack, profile).map_or(0, |font| font.width(text))
    }

    /// Line height of a control's profile font.
    pub fn line_height(&self, pack: &Pack, id: NodeId) -> i32 {
        Self::profile_font(pack, &self.nodes[id].ctrl.style).map_or(0, |font| font.line_height())
    }

    fn draw_node(&self, pack: &Pack, dl: &mut DrawList, id: NodeId) {
        let n = &self.nodes[id];
        if !n.state.visible {
            return;
        }
        // A font outline draws a pixel past each glyph, and descenders reach
        // the bottom of the line, so a control as tall as its text (chat,
        // the mouse tip) would cut the outline under `g` and `y`.
        let mut clip = self.bounds(id);
        if self
            .style(pack, id)
            .is_some_and(|s| s.font_outline.is_some())
        {
            clip = clip.inset(-1);
        }
        if !dl.push_clip(clip) {
            return;
        }
        self.draw_self(pack, dl, id);
        let skip_children = matches!(n.ctrl.class.as_str(), "GuiShapeNameHud");
        if !skip_children {
            if n.ctrl.class == "GuiScrollCtrl" {
                let inner = self.scroll_content_rect(pack, id);
                if dl.push_clip(inner) {
                    for &k in &n.children {
                        self.draw_node(pack, dl, k);
                    }
                    dl.pop_clip();
                }
            } else {
                for &k in &n.children {
                    self.draw_node(pack, dl, k);
                }
            }
        }
        dl.pop_clip();
    }

    fn skin_piece(&self, pack: &Pack, image: &str, idx: usize) -> Option<[f32; 4]> {
        let s = pack.data.skins.get(image)?;
        let p = s.pieces.get(idx)?;
        Some([p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32])
    }

    /// Full-screen backgrounds fill the canvas by cropping, never by
    /// stretching, so screenshots keep their aspect on any window shape.
    fn blit_cover(&self, pack: &Pack, dl: &mut DrawList, image: &str, r: Rect, tint: Rgba) {
        if let Some((w, h)) = pack.image_size(image) {
            dl.image(
                TexKey::Image(image.to_string()),
                cover_src((w as f32, h as f32), (r.w as f32, r.h as f32)),
                [r.x as f32, r.y as f32, r.w as f32, r.h as f32],
                tint,
                Filter::Linear,
            );
        }
    }

    fn blit(&self, pack: &Pack, dl: &mut DrawList, image: &str, r: Rect, tint: Rgba) {
        if let Some((w, h)) = pack.image_size(image) {
            dl.image(
                TexKey::Image(image.to_string()),
                [0.0, 0.0, w as f32, h as f32],
                [r.x as f32, r.y as f32, r.w as f32, r.h as f32],
                tint,
                Filter::Linear,
            );
        }
    }

    fn blit_tiled(&self, pack: &Pack, dl: &mut DrawList, image: &str, r: Rect, tint: Rgba) {
        let Some((w, h)) = pack.image_size(image) else {
            return;
        };
        if !dl.push_clip(r) {
            return;
        }
        let (w, h) = (w as i32, h as i32);
        let mut y = r.y;
        while y < r.bottom() {
            let mut x = r.x;
            while x < r.right() {
                dl.image(
                    TexKey::Image(image.to_string()),
                    [0.0, 0.0, w as f32, h as f32],
                    [x as f32, y as f32, w as f32, h as f32],
                    tint,
                    Filter::Linear,
                );
                x += w;
            }
            y += h;
        }
        dl.pop_clip();
    }

    fn piece(&self, dl: &mut DrawList, image: &str, src: [f32; 4], dst: Rect) {
        dl.image(
            TexKey::Image(image.to_string()),
            src,
            [dst.x as f32, dst.y as f32, dst.w as f32, dst.h as f32],
            WHITE,
            Filter::Nearest,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_in(
        &self,
        pack: &Pack,
        dl: &mut DrawList,
        id: NodeId,
        r: Rect,
        text: &str,
        justify: Option<Justify>,
        color: Option<Rgba>,
    ) {
        self.draw_text_outlined(pack, dl, id, r, text, justify, color, true);
    }

    /// `draw_text_in`, with the profile's `doFontOutline` only when
    /// `outline` (Blockland outlines labels and chat, not list rows).
    #[allow(clippy::too_many_arguments)]
    fn draw_text_outlined(
        &self,
        pack: &Pack,
        dl: &mut DrawList,
        id: NodeId,
        r: Rect,
        text: &str,
        justify: Option<Justify>,
        color: Option<Rgba>,
        outline: bool,
    ) {
        let Some(style) = self.style(pack, id) else {
            return;
        };
        let Some(fid) = Self::font_id(pack, style) else {
            return;
        };
        let Some(font) = Font::get(pack, fid) else {
            return;
        };
        let just = justify.unwrap_or(style.justify);
        let color =
            color.unwrap_or_else(|| text::style_color(style, false, !self.nodes[id].state.active));
        let lines: Vec<&str> = text.split('\n').collect();
        let total = font.line_height() * lines.len() as i32;
        let mut y = r.y + (r.h - total) / 2;
        for line in lines {
            let w = font.width(line);
            let x = match just {
                Justify::Left => r.x,
                Justify::Center => r.x + (r.w - w) / 2,
                Justify::Right => r.right() - w,
            };
            font.draw_outlined(
                dl,
                x as f32,
                y as f32,
                line,
                color,
                style.font_outline.filter(|_| outline),
                &style.font_colors,
            );
            y += font.line_height();
        }
    }

    fn draw_ml(&self, pack: &Pack, dl: &mut DrawList, id: NodeId, r: Rect, text: &str) {
        let n = &self.nodes[id];
        let Some(style) = self.style(pack, id) else {
            return;
        };
        // `allowColorChars` (absent on the HUD's own ML controls, which all
        // use the palette). `lineSpacing` is never read by Torque's layout.
        let text = if n.ctrl.field("allowColorChars") == Some("0") {
            std::borrow::Cow::Owned(
                text.chars()
                    .filter(|c| !(0xE000..=0xE00C).contains(&(*c as u32)))
                    .collect(),
            )
        } else {
            std::borrow::Cow::Borrowed(text)
        };
        let Some(layout) = Self::ml_layout(pack, &n.ctrl.style, n.state.tint, 0, &text, r.w) else {
            return;
        };
        ml::draw(pack, dl, &layout, (r.x, r.y), style.font_outline);
    }

    /// A host texture over `r`: stretched, or as nine slices when `slice`
    /// (left, top, right, bottom texels) and the texture's size are known.
    fn draw_external(
        dl: &mut DrawList,
        id: u64,
        size: Option<[u32; 2]>,
        slice: Option<[i32; 4]>,
        r: Rect,
        tint: Rgba,
    ) {
        let whole = [r.x as f32, r.y as f32, r.w as f32, r.h as f32];
        let (Some([tw, th]), Some([l, t, rt, b])) = (size, slice) else {
            dl.image(
                TexKey::External(id),
                [0.0, 0.0, 1.0, 1.0],
                whole,
                tint,
                Filter::Linear,
            );
            return;
        };
        let (tw, th) = (tw.max(1) as f32, th.max(1) as f32);
        // Edges shrink together when the rectangle is smaller than their sum.
        let fit = |a: i32, c: i32, span: i32| {
            let (a, c) = (a.max(0), c.max(0));
            if a + c > span && a + c > 0 {
                let k = span as f32 / (a + c) as f32;
                ((a as f32 * k) as i32, (c as f32 * k) as i32)
            } else {
                (a, c)
            }
        };
        let (dl_, dr) = fit(l, rt, r.w);
        let (dt, db) = fit(t, b, r.h);
        let xs = [0, dl_, r.w - dr, r.w];
        let ys = [0, dt, r.h - db, r.h];
        let us = [0.0, l as f32 / tw, 1.0 - rt as f32 / tw, 1.0];
        let vs = [0.0, t as f32 / th, 1.0 - b as f32 / th, 1.0];
        for row in 0..3 {
            for col in 0..3 {
                let (w, h) = (xs[col + 1] - xs[col], ys[row + 1] - ys[row]);
                if w <= 0 || h <= 0 {
                    continue;
                }
                dl.image(
                    TexKey::External(id),
                    [us[col], vs[row], us[col + 1], vs[row + 1]],
                    [
                        (r.x + xs[col]) as f32,
                        (r.y + ys[row]) as f32,
                        w as f32,
                        h as f32,
                    ],
                    tint,
                    Filter::Linear,
                );
            }
        }
    }

    fn draw_self(&self, pack: &Pack, dl: &mut DrawList, id: NodeId) {
        let n = &self.nodes[id];
        let r = n.rect;
        let style = self.style(pack, id);
        let hovered = self.hover == Some(id);
        let down = matches!(self.pressed, Some((p, MouseButton::Left)) if p == id) && hovered;
        let text = self.text_of(id);
        match n.ctrl.class.as_str() {
            "GuiWindowCtrl" => self.draw_window(pack, dl, id),
            "GuiBitmapCtrl"
            | "GuiChunkedBitmapCtrl"
            | "GuiFadeinBitmapCtrl"
            | "GuiCrossHairHud" => {
                let bmp = n.state.bitmap.clone().or_else(|| n.ctrl.bitmap.clone());
                if let Some(id) = n.state.external_texture {
                    Self::draw_external(
                        dl,
                        id,
                        n.state.external_size,
                        n.state.slice,
                        r,
                        n.state.tint.unwrap_or(WHITE),
                    );
                } else if let Some(b) = bmp {
                    let tint = n.state.tint.unwrap_or(WHITE);
                    if n.ctrl.field("wrap") == Some("1") {
                        self.blit_tiled(pack, dl, &b, r, tint);
                    } else if r == Rect::new(0, 0, self.canvas.0, self.canvas.1) {
                        self.blit_cover(pack, dl, &b, r, tint);
                    } else {
                        self.blit(pack, dl, &b, r, tint);
                    }
                }
            }
            "GuiAnimatedBitmapCtrl" => {
                if let Some(b) = &n.ctrl.bitmap {
                    self.blit(pack, dl, &format!("{b}_{:02}", n.state.frame), r, WHITE);
                }
            }
            "GuiBitmapButtonCtrl" => {
                let base = n.state.bitmap.clone().or_else(|| n.ctrl.bitmap.clone());
                if let Some(host) = n.state.external_texture {
                    // The host's picture for this button, and its own for the pointer over it.
                    let id = n
                        .state
                        .hover_texture
                        .filter(|_| hovered && n.state.active)
                        .unwrap_or(host);
                    // The control's colour is the caption's on a host picture (a panel button's `color`), not a tint.
                    let tint = n.state.tint.unwrap_or(WHITE);
                    Self::draw_external(dl, id, None, None, r, tint);
                } else if let Some(b) = base {
                    let st = if !n.state.active {
                        "_i"
                    } else if down {
                        "_d"
                    } else if hovered {
                        "_h"
                    } else {
                        "_n"
                    };
                    let img = [format!("{b}{st}"), format!("{b}_n"), b.clone()]
                        .into_iter()
                        .find(|i| pack.has_image(i));
                    if let Some(img) = img {
                        let tint = n.state.tint.or(n.ctrl.color).unwrap_or(WHITE);
                        self.blit(pack, dl, &img, r, tint);
                    }
                }
                if !text.trim().is_empty()
                    && let Some(s) = style
                {
                    let color = n
                        .ctrl
                        .color
                        .filter(|_| n.state.external_texture.is_some())
                        .unwrap_or_else(|| {
                            text::style_color(s, hovered && n.state.active, !n.state.active)
                        });
                    self.draw_text_in(pack, dl, id, r, &text, Some(Justify::Center), Some(color));
                }
            }
            "GuiButtonCtrl" => {
                if let Some(s) = style {
                    let fill = if down { s.fill_color_hl } else { s.fill_color }
                        .unwrap_or([200, 200, 200, 255]);
                    dl.fill(r, fill);
                    dl.frame(r, s.border_color.unwrap_or(geom::BLACK));
                    self.draw_text_in(pack, dl, id, r, &text, Some(Justify::Center), None);
                }
            }
            "GuiSwatchCtrl" => {
                if let Some(c) = n.state.tint.or(n.ctrl.color) {
                    dl.fill(r, c);
                }
            }
            "GuiTextCtrl" => {
                if style.is_some() {
                    self.draw_text_in(pack, dl, id, r, &text, None, None);
                }
            }
            "GuiMLTextCtrl" => self.draw_ml(pack, dl, id, r, &text),
            "GuiTextEditCtrl" | "GuiMLTextEditCtrl" => {
                if let Some(s) = style {
                    if s.opaque {
                        dl.fill(r, s.fill_color.unwrap_or(WHITE));
                    }
                    if s.border != 0 {
                        dl.frame(r, s.border_color.unwrap_or(geom::BLACK));
                    }
                    let t = self.edit_text(id);
                    let shown = if n.ctrl.field("password") == Some("1") {
                        "*".repeat(t.chars().count())
                    } else {
                        t
                    };
                    let inner = Rect::new(r.x + s.text_offset[0] + 2, r.y, r.w - 4, r.h);
                    let font = Self::font_id(pack, s).and_then(|f| Font::get(pack, f));
                    let before: String = shown.chars().take(n.state.cursor).collect();
                    // Like GuiTextEditCtrl, text slides left once the caret
                    // passes the right edge, so long input stays editable.
                    let scroll = match &font {
                        Some(f) if n.ctrl.class == "GuiTextEditCtrl" => {
                            (f.width(&before) - (inner.w - 2)).max(0)
                        }
                        _ => 0,
                    };
                    if self.focus == Some(id)
                        && let Some((s, e)) = self.selected_range(id)
                        && dl.push_clip(inner)
                    {
                        // Single-line edits highlight the exact range; wrapped
                        // multi-line ones fall back to the whole field.
                        let (x0, width) = if n.ctrl.class == "GuiTextEditCtrl" {
                            let before: String = shown.chars().take(s).collect();
                            let sel: String = shown.chars().skip(s).take(e - s).collect();
                            (
                                font.as_ref().map_or(0, |f| f.width(&before)),
                                font.as_ref().map_or(inner.w, |f| f.width(&sel)).max(1),
                            )
                        } else {
                            (0, inner.w)
                        };
                        dl.fill(
                            Rect::new(inner.x + x0 - scroll, inner.y, width, inner.h),
                            [120, 170, 230, 255],
                        );
                        dl.pop_clip();
                    }
                    if n.ctrl.class == "GuiMLTextEditCtrl" {
                        self.draw_ml(pack, dl, id, inner.offset(0, 2), &shown);
                    } else if scroll > 0 {
                        if dl.push_clip(inner) {
                            let moved =
                                Rect::new(inner.x - scroll, inner.y, inner.w + scroll, inner.h);
                            self.draw_text_in(
                                pack,
                                dl,
                                id,
                                moved,
                                &shown,
                                Some(Justify::Left),
                                None,
                            );
                            dl.pop_clip();
                        }
                    } else {
                        self.draw_text_in(pack, dl, id, inner, &shown, Some(Justify::Left), None);
                    }
                    if self.focus == Some(id)
                        && (self.time_ms / 500).is_multiple_of(2)
                        && let Some(f) = font
                    {
                        let cx = inner.x - scroll + f.width(&before);
                        let lh = f.line_height();
                        dl.fill(
                            Rect::new(cx, r.y + (r.h - lh) / 2, 1, lh),
                            s.font_color.unwrap_or(geom::BLACK),
                        );
                    }
                }
            }
            "GuiCheckBoxCtrl" | "GuiRadioCtrl" => {
                if let Some(s) = style
                    && let Some(bmp) = s.bitmap.as_deref()
                {
                    let on = matches!(n.state.value, Value::Bool(true));
                    let idx = match (n.state.active, on) {
                        (true, false) => 0,
                        (true, true) => 1,
                        (false, false) => 2,
                        (false, true) => 3,
                    };
                    if let Some(src) = self.skin_piece(pack, bmp, idx) {
                        let (pw, ph) = (src[2] as i32, src[3] as i32);
                        self.piece(dl, bmp, src, Rect::new(r.x, r.y + (r.h - ph) / 2, pw, ph));
                        let tr = Rect::new(r.x + pw + 3, r.y, r.w - pw - 3, r.h);
                        self.draw_text_in(pack, dl, id, tr, &text, Some(Justify::Left), None);
                    }
                }
            }
            "GuiPopUpMenuCtrl" => {
                if let Some(s) = style {
                    dl.fill(
                        r,
                        if hovered {
                            s.fill_color_hl
                        } else {
                            s.fill_color
                        }
                        .unwrap_or([149, 152, 166, 255]),
                    );
                    dl.frame(r, s.border_color.unwrap_or(geom::BLACK));
                    let label = self.selected_text(id).unwrap_or_else(|| text.clone());
                    let inner = Rect::new(r.x + 4, r.y, r.w - 20, r.h);
                    let color = s.font_color.unwrap_or(geom::BLACK);
                    let searching = self.popup.is_some_and(|p| p.node == id);
                    if searching && dl.push_clip(inner) {
                        // Type-to-filter: the typed text, the rest of the
                        // highlighted match as grey ghost text, and a caret.
                        let typed = &self.popup_query;
                        let ghost = self.popup_ghost().unwrap_or_default();
                        let font = Self::font_id(pack, s).and_then(|f| Font::get(pack, f));
                        let tw = font.as_ref().map_or(0, |f| f.width(typed));
                        let grey = s.font_color_na.unwrap_or([128, 128, 128, 255]);
                        if typed.is_empty() {
                            // Typing replaces the open picker's placeholder.
                            let placeholder = self.nodes[id]
                                .ctrl
                                .field("searchPlaceholder")
                                .unwrap_or(&label);
                            self.draw_text_in(
                                pack,
                                dl,
                                id,
                                inner,
                                placeholder,
                                Some(Justify::Left),
                                Some(grey),
                            );
                        } else {
                            self.draw_text_in(
                                pack,
                                dl,
                                id,
                                inner,
                                typed,
                                Some(Justify::Left),
                                Some(color),
                            );
                            let rest =
                                Rect::new(inner.x + tw, inner.y, (inner.w - tw).max(0), inner.h);
                            self.draw_text_in(
                                pack,
                                dl,
                                id,
                                rest,
                                &ghost,
                                Some(Justify::Left),
                                Some(grey),
                            );
                        }
                        if (self.time_ms / 500).is_multiple_of(2)
                            && let Some(f) = font
                        {
                            let lh = f.line_height();
                            dl.fill(Rect::new(inner.x + tw, r.y + (r.h - lh) / 2, 1, lh), color);
                        }
                        dl.pop_clip();
                    } else if dl.push_clip(inner) {
                        self.draw_text_in(
                            pack,
                            dl,
                            id,
                            inner,
                            &label,
                            Some(Justify::Left),
                            Some(color),
                        );
                        dl.pop_clip();
                    }
                    self.draw_scroll_arrow(
                        pack,
                        dl,
                        Rect::new(r.right() - 16, r.y + (r.h - 14) / 2, 14, 14),
                        scroll::DOWN,
                    );
                }
            }
            "GuiScrollCtrl" => self.draw_scroll(pack, dl, id),
            "GuiTextListCtrl" => self.draw_list(pack, dl, id),
            "GuiConsole" => self.draw_console(pack, dl, id),
            "GuiSliderCtrl" => {
                let (lo, hi) = self.range(id);
                let v = self.num(id);
                let t = if hi > lo {
                    ((v - lo) / (hi - lo)).clamped(0.0, 1.0)
                } else {
                    0.0
                };
                let mid = r.y + r.h / 2;
                dl.fill(Rect::new(r.x + 4, mid - 1, r.w - 8, 2), geom::BLACK);
                if let Some(ticks) = n
                    .ctrl
                    .field("ticks")
                    .and_then(|t| t.parse::<i32>().ok())
                    .filter(|t| *t > 0)
                {
                    for i in 0..=ticks + 1 {
                        let x = r.x + 4 + (r.w - 8) * i / (ticks + 1);
                        dl.fill(Rect::new(x, mid + 3, 1, 3), geom::BLACK);
                    }
                }
                let tx = r.x + 4 + ((r.w - 8) as f32 * t) as i32;
                let thumb = Rect::new(tx - 4, mid - 8, 8, 16);
                dl.fill(thumb, [149, 152, 166, 255]);
                dl.frame(thumb, geom::BLACK);
            }
            // Torque GuiHealthBarHud: background fill, the value bar in
            // damageFillColor, then the frame.
            "GuiHealthBarHud" => {
                let color = |field: &str| -> Option<Rgba> {
                    let c: Vec<u8> = n
                        .ctrl
                        .field(field)?
                        .split_whitespace()
                        .filter_map(|x| x.parse::<f32>().ok())
                        .map(|x| (x.clamped(0.0, 1.0) * 255.0) as u8)
                        .collect();
                    c.try_into().ok()
                };
                let on = |field: &str| n.ctrl.field(field).is_some_and(|v| v == "1");
                if on("showFill")
                    && let Some(c) = color("fillColor")
                {
                    dl.fill(r, c);
                }
                let f = self.num(id).clamped(0.0, 1.0);
                let bar = if on("flipped") {
                    let w = (r.w as f32 * f) as i32;
                    Rect::new(r.x + r.w - w, r.y, w, r.h)
                } else {
                    Rect::new(r.x, r.y, (r.w as f32 * f) as i32, r.h)
                };
                if let Some(c) = color("damageFillColor") {
                    dl.fill(bar, c);
                }
                if on("showFrame")
                    && let Some(c) = color("frameColor")
                {
                    dl.frame(r, c);
                }
            }
            "GuiProgressCtrl" => {
                if let Some(s) = style {
                    let f = self.num(id).clamped(0.0, 1.0);
                    dl.fill(
                        Rect::new(r.x, r.y, (r.w as f32 * f) as i32, r.h),
                        s.fill_color.unwrap_or([0, 0, 128, 128]),
                    );
                    if s.border != 0 {
                        dl.frame(r, s.border_color.unwrap_or(geom::BLACK));
                    }
                }
            }
            _ => {
                // Containers (GuiControl, GameTSCtrl, GuiObjectView host views …)
                // draw only an opaque fill when their profile asks for one.
                if let Some(s) = style
                    && s.opaque
                    && n.ctrl.class == "GuiControl"
                    && n.parent.is_some()
                {
                    dl.fill(r, s.fill_color.unwrap_or([200, 200, 200, 255]));
                }
            }
        }
    }

    fn draw_window(&self, pack: &Pack, dl: &mut DrawList, id: NodeId) {
        let n = &self.nodes[id];
        let r = n.rect;
        let Some(style) = self.style(pack, id) else {
            return;
        };
        let Some(img) = style.bitmap.as_deref() else {
            dl.fill(r, style.fill_color.unwrap_or([200, 200, 200, 255]));
            return;
        };
        let Some(skin) = pack.data.skins.get(img) else {
            return;
        };
        if skin.pieces.len() < 23 {
            return;
        }
        let p = |i: usize| {
            let q = skin.pieces[i];
            (
                [q[0] as f32, q[1] as f32, q[2] as f32, q[3] as f32],
                q[2] as i32,
                q[3] as i32,
            )
        };
        let (tl, tlw, tlh) = p(win::TOP_LEFT);
        let (tr, trw, trh) = p(win::TOP_RIGHT);
        let (t, _, th) = p(win::TOP);
        let (l, lw, _) = p(win::LEFT);
        let (rt, rw, _) = p(win::RIGHT);
        let (bl, blw, blh) = p(win::BOTTOM_LEFT);
        let (b, _, bh) = p(win::BOTTOM);
        let (br, brw, brh) = p(win::BOTTOM_RIGHT);
        dl.fill(
            Rect::new(r.x + lw, r.y + th, r.w - lw - rw, r.h - th - bh),
            style.fill_color.unwrap_or([200, 200, 200, 255]),
        );
        self.piece(dl, img, tl, Rect::new(r.x, r.y, tlw, tlh));
        self.piece(dl, img, tr, Rect::new(r.right() - trw, r.y, trw, trh));
        self.piece(dl, img, t, Rect::new(r.x + tlw, r.y, r.w - tlw - trw, th));
        self.piece(dl, img, l, Rect::new(r.x, r.y + tlh, lw, r.h - tlh - blh));
        self.piece(
            dl,
            img,
            rt,
            Rect::new(r.right() - rw, r.y + trh, rw, r.h - trh - brh),
        );
        self.piece(dl, img, bl, Rect::new(r.x, r.bottom() - blh, blw, blh));
        self.piece(
            dl,
            img,
            br,
            Rect::new(r.right() - brw, r.bottom() - brh, brw, brh),
        );
        self.piece(
            dl,
            img,
            b,
            Rect::new(r.x + blw, r.bottom() - bh, r.w - blw - brw, bh),
        );
        if n.ctrl.field("canClose") != Some("0") {
            let state = if self.pressed.map(|p| p.0) == Some(id) && self.hover_close(id) {
                2
            } else if self.hover == Some(id) && self.hover_close(id) {
                1
            } else {
                0
            };
            let (c, cw, ch) = p(win::CLOSE + state);
            self.piece(dl, img, c, self.close_rect(id, cw, ch));
        }
        // Maximize and minimize, left of the close box; each shows Normal
        // (restore) while the window is in its state.
        for (field, slot, on, piece) in [
            ("canMaximize", 1, n.state.maximized, win::MAXIMIZE),
            ("canMinimize", 2, n.state.minimized.is_some(), win::MINIMIZE),
        ] {
            if n.ctrl.field(field) == Some("1") {
                let (c, cw, ch) = p(if on { win::NORMAL } else { piece });
                let r = self.title_button(id, slot);
                self.piece(dl, img, c, Rect::new(r.x, r.y, cw, ch));
            }
        }
        let title = self.text_of(id);
        if let Some(f) = style.font.as_deref().and_then(|f| Font::get(pack, f)) {
            let x = r.x + style.text_offset[0] + 4;
            let y = r.y + style.text_offset[1];
            f.draw_outlined(
                dl,
                x as f32,
                y as f32,
                &title,
                style.font_color.unwrap_or(WHITE),
                style.font_outline,
                &style.font_colors,
            );
        }
    }

    /// The window skin's title bar: its top edge piece.
    fn title_height(&self, pack: &Pack, id: NodeId) -> i32 {
        self.style(pack, id)
            .and_then(|s| s.bitmap.as_deref())
            .and_then(|img| pack.data.skins.get(img))
            .and_then(|skin| skin.pieces.get(win::TOP))
            .map_or(20, |q| q[3] as i32)
    }

    /// Move a window by (dx, dy), keeping it inside its parent (the screen).
    fn drag_window(&mut self, id: NodeId, dx: i32, dy: i32) {
        let r = self.nodes[id].rect;
        let parent = self.nodes[id]
            .parent
            .map_or(Rect::new(0, 0, self.canvas.0, self.canvas.1), |p| {
                self.nodes[p].rect
            });
        let to = keep_inside(r.offset(dx, dy), parent);
        let moved = &mut self.nodes[id].state.moved;
        moved.0 += to.x - r.x;
        moved.1 += to.y - r.y;
        self.relayout();
    }

    /// Grow or shrink a window by (dw, dh). It never shrinks below its
    /// authored size, so the dialog's own layout keeps its room, nor grows
    /// past its parent (the screen); its children follow their sizing flags.
    fn resize_window(&mut self, id: NodeId, dw: i32, dh: i32) {
        let r = self.nodes[id].rect;
        let parent = self.nodes[id]
            .parent
            .map_or(Rect::new(0, 0, self.canvas.0, self.canvas.1), |p| {
                self.nodes[p].rect
            });
        let resized = &mut self.nodes[id].state.resized;
        resized.0 = (resized.0 + dw).clamp(0, (parent.right() - r.x - r.w + resized.0).max(0));
        resized.1 = (resized.1 + dh).clamp(0, (parent.bottom() - r.y - r.h + resized.1).max(0));
        self.relayout();
    }

    /// Title bar box `slot` from the right: 0 close, 1 maximize, 2 minimize.
    fn title_button(&self, id: NodeId, slot: i32) -> Rect {
        let r = self.nodes[id].rect;
        Rect::new(r.right() - 20 - slot * 18, r.y + 3, 16, 16)
    }

    fn close_rect(&self, id: NodeId, cw: i32, ch: i32) -> Rect {
        let r = self.nodes[id].rect;
        Rect::new(r.right() - cw - 4, r.y + 3, cw, ch)
    }

    fn hover_close(&self, _id: NodeId) -> bool {
        self.close_hot
    }

    fn range(&self, id: NodeId) -> (f32, f32) {
        let r: Vec<f32> = self.nodes[id]
            .ctrl
            .field("range")
            .unwrap_or("0 1")
            .split_whitespace()
            .filter_map(|v| v.parse().ok())
            .collect();
        if r.len() == 2 {
            (r[0], r[1])
        } else {
            (0.0, 1.0)
        }
    }

    fn scroll_bitmap<'a>(&self, pack: &'a Pack, id: NodeId) -> Option<&'a str> {
        let s = self.style(pack, id)?;
        s.bitmap.as_deref().filter(|b| {
            pack.data
                .skins
                .get(*b)
                .is_some_and(|k| k.pieces.len() >= 18)
        })
    }

    fn scroll_bar_width(&self, pack: &Pack, id: NodeId) -> i32 {
        let n = &self.nodes[id];
        let mode = n.ctrl.field("vScrollBar").unwrap_or("dynamic");
        if mode == "alwaysOff" {
            return 0;
        }
        if mode == "dynamic" && self.content_height(id) <= n.rect.h {
            return 0;
        }
        self.scroll_bitmap(pack, id)
            .and_then(|b| self.skin_piece(pack, b, scroll::UP * scroll::STATES))
            .map_or(12, |p| p[2] as i32)
    }

    /// Heights of the scroll bar's up and down arrows.
    fn scroll_arrows(&self, pack: &Pack, id: NodeId) -> (i32, i32) {
        let part = |p: usize| {
            self.scroll_bitmap(pack, id)
                .and_then(|b| self.skin_piece(pack, b, p * scroll::STATES))
                .map_or(12, |r| r[3] as i32)
        };
        (part(scroll::UP), part(scroll::DOWN))
    }

    fn scroll_step(&self, id: NodeId) -> i32 {
        self.nodes[id]
            .ctrl
            .field("rowHeight")
            .and_then(|r| r.parse::<i32>().ok())
            .filter(|r| *r > 0)
            .unwrap_or(32)
    }

    pub fn content_height(&self, id: NodeId) -> i32 {
        self.nodes[id]
            .children
            .iter()
            .map(|&k| {
                let c = &self.nodes[k];
                if matches!(c.ctrl.class.as_str(), "GuiTextListCtrl" | "GuiConsole") {
                    c.ctrl.position[1] + self.list_height(k)
                } else {
                    c.ctrl.position[1] + c.rect.h
                }
            })
            .max()
            .unwrap_or(0)
    }

    pub fn scroll_content_rect(&self, pack: &Pack, id: NodeId) -> Rect {
        let r = self.nodes[id].rect;
        Rect::new(r.x, r.y, r.w - self.scroll_bar_width(pack, id), r.h)
    }

    fn draw_scroll_arrow(&self, pack: &Pack, dl: &mut DrawList, r: Rect, part: usize) {
        if let Some(src) = self.skin_piece(pack, SCROLL_SKIN, part * scroll::STATES) {
            self.piece(dl, SCROLL_SKIN, src, r);
        }
    }

    fn draw_scroll(&self, pack: &Pack, dl: &mut DrawList, id: NodeId) {
        let n = &self.nodes[id];
        let r = n.rect;
        if let Some(back) = n.state.back {
            dl.fill(r, back);
        } else if let Some(s) = self.style(pack, id)
            && s.opaque
        {
            dl.fill(r, s.fill_color.unwrap_or(WHITE));
        }
        let bw = self.scroll_bar_width(pack, id);
        let Some(img) = self.scroll_bitmap(pack, id) else {
            return;
        };
        if bw == 0 {
            return;
        }
        self.draw_scrollbar(
            pack,
            dl,
            img,
            Rect::new(r.right() - bw, r.y, bw, r.h),
            self.content_height(id),
            r.h,
            n.state.scroll_y,
        );
    }

    /// Arrows, page track and a thumb sized for `visible` of `content`
    /// pixels scrolled by `offset`.
    #[allow(clippy::too_many_arguments)]
    fn draw_scrollbar(
        &self,
        pack: &Pack,
        dl: &mut DrawList,
        img: &str,
        bar: Rect,
        content: i32,
        visible: i32,
        offset: i32,
    ) {
        let get = |part: usize| self.skin_piece(pack, img, part * scroll::STATES);
        let (Some(up), Some(dn), Some(page)) =
            (get(scroll::UP), get(scroll::DOWN), get(scroll::PAGE))
        else {
            return;
        };
        let (x, bw) = (bar.x, bar.w);
        let uh = up[3] as i32;
        let dh = dn[3] as i32;
        self.piece(dl, img, page, Rect::new(x, bar.y + uh, bw, bar.h - uh - dh));
        self.piece(dl, img, up, Rect::new(x, bar.y, bw, uh));
        self.piece(dl, img, dn, Rect::new(x, bar.bottom() - dh, bw, dh));
        if let Some((ty, th)) = thumb(bar.y + uh, bar.h - uh - dh, content, visible, offset)
            && let (Some(t0), Some(t1), Some(t2)) = (
                get(scroll::THUMB_TOP),
                get(scroll::THUMB),
                get(scroll::THUMB_BOTTOM),
            )
        {
            let (h0, h2) = (t0[3] as i32, t2[3] as i32);
            self.piece(dl, img, t0, Rect::new(x, ty, bw, h0));
            self.piece(
                dl,
                img,
                t1,
                Rect::new(x, ty + h0, bw, (th - h0 - h2).max(0)),
            );
            self.piece(dl, img, t2, Rect::new(x, ty + th - h2, bw, h2));
        }
    }

    /// A text list row's height in pixels with `profile`'s font.
    pub fn profile_row_height(pack: &Pack, profile: &str) -> i32 {
        pack.data
            .styles
            .get(profile)
            .and_then(|s| Self::font_id(pack, s))
            .and_then(|f| pack.font(f))
            .map_or(16, |f| f.line_height as i32 + 2)
    }

    fn list_row_height(&self, pack: &Pack, id: NodeId) -> i32 {
        self.style(pack, id)
            .and_then(|s| Self::font_id(pack, s))
            .and_then(|f| pack.font(f))
            .map_or(16, |f| f.line_height as i32 + 2)
    }

    /// Cache every text list's row height from its profile font so layout,
    /// scrolling and hit tests agree with drawing.
    pub fn measure(&mut self, pack: &Pack) {
        for id in 0..self.nodes.len() {
            match self.nodes[id].ctrl.class.as_str() {
                "GuiTextListCtrl" => {
                    self.nodes[id].state.row_height = self.list_row_height(pack, id)
                }
                // GuiConsole cells are exactly one font line tall.
                "GuiConsole" => {
                    self.nodes[id].state.row_height = self.line_height(pack, id).max(1);
                }
                _ => {}
            }
        }
    }

    fn list_height(&self, id: NodeId) -> i32 {
        self.nodes[id].state.items.len() as i32 * self.nodes[id].state.row_height
    }

    /// A control's extent for drawing and hit tests. Text lists grow to hold
    /// every row (GuiTextListCtrl sizes itself to its cells); authored lists
    /// are often only a few pixels tall.
    fn bounds(&self, id: NodeId) -> Rect {
        let n = &self.nodes[id];
        let mut r = n.rect;
        if n.ctrl.class == "GuiTextListCtrl" {
            r.h = r.h.max(self.list_height(id));
        }
        r
    }

    fn draw_list(&self, pack: &Pack, dl: &mut DrawList, id: NodeId) {
        let n = &self.nodes[id];
        let r = n.rect;
        let rh = self.list_row_height(pack, id);
        let Some(style) = self.style(pack, id) else {
            return;
        };
        let cols = self.list_columns(id);
        let check = self.list_check_column(id);
        let check_style = pack
            .data
            .styles
            .get(n.ctrl.field("checkProfile").unwrap_or("GuiCheckBoxProfile"));
        let sel = self.selected(id);
        for (i, (text, item)) in n.state.items.iter().enumerate() {
            let inset = self.list_row_inset(id, *item);
            let row = Rect::new(r.x + inset, r.y + i as i32 * rh, (r.w - inset).max(0), rh);
            if Some(*item) == sel {
                dl.fill(row, style.fill_color_hl.unwrap_or([128, 128, 255, 255]));
            } else if n.state.section_rows.contains(item) {
                dl.fill(row, [218, 225, 236, 255]);
            }
            if let Some(Some(key)) = n.state.row_icons.get(i) {
                let side = (rh - 2) as f32;
                dl.image(
                    TexKey::External(*key),
                    [0.0, 0.0, 1.0, 1.0],
                    [r.x as f32 + 1.0, row.y as f32 + 1.0, side, side],
                    crate::geom::WHITE,
                    crate::draw::Filter::Linear,
                );
            }
            for (c, field) in text.split('\t').enumerate() {
                let x = cols.get(c).copied().unwrap_or(0);
                if x >= 9999 {
                    continue;
                }
                let next = cols.get(c + 1).copied().unwrap_or(row.w);
                let cell = Rect::new(row.x + x + 2, row.y, (next - x - 2).max(0), rh);
                if Some(c) == check
                    && let Some((on, active)) = parse_check_cell(field)
                    && let Some(bmp) = check_style.and_then(|s| s.bitmap.as_deref())
                {
                    let idx = match (active, on) {
                        (true, false) => 0,
                        (true, true) => 1,
                        (false, false) => 2,
                        (false, true) => 3,
                    };
                    if let Some(src) = self.skin_piece(pack, bmp, idx) {
                        // The box at its own size, shrunk to fit the row.
                        let size = (src[2] as i32).min(src[3] as i32).min(rh);
                        let at = Rect::new(cell.x, row.y + (rh - size) / 2, size, size);
                        self.piece(dl, bmp, src, at);
                        if field == MIXED_CHECK_CELL && size > 6 {
                            dl.fill(
                                Rect::new(at.x + 3, at.y + (size - 2) / 2, size - 6, 2),
                                check_style
                                    .and_then(|s| s.font_color)
                                    .unwrap_or(geom::BLACK),
                            );
                        }
                        continue;
                    }
                }
                // Join Server's ServerListProfile sets doFontOutline (black
                // on black), but v20's text lists drew rows without it.
                if dl.push_clip(cell) {
                    let color = n
                        .state
                        .disabled_items
                        .contains(item)
                        .then_some(style.font_color_na.unwrap_or([128, 128, 128, 255]))
                        .or_else(|| {
                            n.state
                                .flagged
                                .contains(item)
                                .then_some(WARNING)
                                .or(n.state.text_color)
                        });
                    self.draw_text_outlined(
                        pack,
                        dl,
                        id,
                        cell,
                        field,
                        Some(Justify::Left),
                        color,
                        false,
                    );
                    dl.pop_clip();
                }
            }
        }
    }

    fn list_row_inset(&self, id: NodeId, item: i64) -> i32 {
        let sections = &self.nodes[id].state.section_rows;
        if sections.is_empty() || sections.contains(&item) {
            0
        } else {
            10
        }
    }

    /// A text list's column starts (`columns`), in pixels from its left.
    fn list_columns(&self, id: NodeId) -> Vec<i32> {
        self.nodes[id]
            .ctrl
            .field("columns")
            .unwrap_or("0")
            .split_whitespace()
            .filter_map(|c| c.parse().ok())
            .collect()
    }

    /// The text list column whose [`check_cell`]s draw as check boxes and
    /// toggle with one click (`checkColumn`), if it has one.
    fn list_check_column(&self, id: NodeId) -> Option<usize> {
        self.nodes[id]
            .ctrl
            .field("checkColumn")?
            .trim()
            .parse()
            .ok()
    }

    /// GuiConsole rows: item ids are log levels (0 normal, 1 warning,
    /// 2 error) drawn in the profile's normal, HL and NA font colours, 3px
    /// in. Only rows inside the scroll area are drawn.
    fn draw_console(&self, pack: &Pack, dl: &mut DrawList, id: NodeId) {
        let n = &self.nodes[id];
        let Some(style) = self.style(pack, id) else {
            return;
        };
        let r = n.rect;
        let rh = n.state.row_height.max(1);
        let visible = n.parent.map_or(r, |p| self.nodes[p].rect);
        let first = ((visible.y - r.y) / rh).max(0) as usize;
        let last = ((visible.bottom() - r.y) / rh + 1).max(0) as usize;
        let black = geom::BLACK;
        for (i, (text, level)) in n.state.items.iter().enumerate().take(last).skip(first) {
            let color = match level {
                1 => style.font_color_hl,
                2 => style.font_color_na,
                _ => style.font_color,
            };
            let row = Rect::new(r.x + 3, r.y + i as i32 * rh, r.w - 3, rh);
            self.draw_text_in(
                pack,
                dl,
                id,
                row,
                text,
                Some(Justify::Left),
                Some(color.unwrap_or(black)),
            );
        }
    }

    fn draw_popup_list(&self, pack: &Pack, dl: &mut DrawList, p: &Popup) {
        let n = &self.nodes[p.node];
        let Some(style) = self.style(pack, p.node) else {
            return;
        };
        let r = p.rect;
        dl.fill(r, WHITE);
        dl.frame(r, geom::BLACK);
        let shown = self.popup_shown.len();
        let bar = p.scroll_bar(shown);
        let text_w = r.w - 2 - bar.map_or(0, |b| b.w);
        let visible = self
            .popup_shown
            .iter()
            .enumerate()
            .skip(p.scroll)
            .take(p.rows);
        for (row, (i, item)) in visible.enumerate() {
            let text = match item {
                PopupRow::Item(item) => n.state.items.get(*item).map(|(text, _)| text.clone()),
                PopupRow::Group(group) => Some(format!("{group} >")),
                PopupRow::Back => Some("< Back".into()),
            };
            let Some(text) = text else {
                continue;
            };
            let row = Rect::new(r.x + 1, r.y + 1 + (row as i32) * p.row_h, text_w, p.row_h);
            if Some(i) == p.hover {
                dl.fill(row, style.fill_color_hl.unwrap_or([171, 171, 171, 255]));
            }
            let t = Rect::new(row.x + 3, row.y, row.w - 6, p.row_h);
            if dl.push_clip(t) {
                self.draw_text_in(
                    pack,
                    dl,
                    p.node,
                    t,
                    &text,
                    Some(Justify::Left),
                    Some(geom::BLACK),
                );
                dl.pop_clip();
            }
        }
        if let Some(bar) = bar {
            self.draw_scrollbar(
                pack,
                dl,
                SCROLL_SKIN,
                bar,
                shown as i32 * p.row_h,
                p.rows as i32 * p.row_h,
                p.scroll as i32 * p.row_h,
            );
        }
    }

    /// Lay out the list for `id` below the control (above it when the canvas
    /// has no room), at least as wide as its widest item, with the selected
    /// item highlighted and scrolled into view.
    fn open_popup(&mut self, pack: &Pack, id: NodeId) {
        let n = &self.nodes[id];
        let items = n.state.items.len();
        let font = self
            .style(pack, id)
            .and_then(|s| Self::font_id(pack, s))
            .and_then(|f| Font::get(pack, f));
        let row_h = self.list_row_height(pack, id).max(n.rect.h - 2);
        let max_rows = n
            .ctrl
            .field("maxPopupHeight")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(200)
            / row_h.max(1);
        let rows = items.min(max_rows.max(1) as usize).max(1);
        let bar = if rows < items { POPUP_BAR } else { 0 };
        let widest = font.map_or(0, |f| {
            n.state
                .items
                .iter()
                .map(|(t, _)| f.width(t))
                .chain(
                    n.state
                        .popup_groups
                        .values()
                        .map(|g| f.width(&format!("{g} >"))),
                )
                .max()
                .unwrap_or(0)
        });
        let w = n.rect.w.max(widest + 8 + bar).min(self.canvas.0);
        let h = rows as i32 * row_h + 2;
        let mut y = n.rect.bottom();
        if y + h > self.canvas.1 {
            y = (n.rect.y - h).max(0);
        }
        let x = n.rect.x.min(self.canvas.0 - w).max(0);
        let selected = self
            .selected(id)
            .and_then(|s| n.state.items.iter().position(|(_, i)| *i == s));
        let mut p = Popup {
            node: id,
            rect: Rect::new(x, y, w, h),
            row_h,
            rows,
            capacity: max_rows.max(1) as usize,
            scroll: 0,
            hover: selected,
            dragging: true,
        };
        if let Some(i) = selected {
            p.scroll_to(i, items);
        }
        self.popup_query.clear();
        self.popup_keys = self.nodes[id]
            .state
            .items
            .iter()
            .map(|(t, item_id)| {
                let alias = self.nodes[id]
                    .state
                    .popup_aliases
                    .get(item_id)
                    .filter(|_| !pinned_key(&search_key(t)));
                search_key(&alias.map_or_else(|| t.clone(), |a| format!("{t} {a}")))
            })
            .collect();
        self.popup_group = None;
        self.popup = Some(p);
        self.refilter_popup();
    }

    /// The control whose list is open, if any.
    pub fn open_popup_node(&self) -> Option<NodeId> {
        self.popup.map(|p| p.node)
    }

    /// Whether typed text belongs to this view: a focused text box, or an
    /// open dropdown's type-to-filter search. The platform only delivers
    /// characters (and enables the IME) while this holds.
    pub fn takes_text(&self) -> bool {
        self.popup.is_some()
            || self.focus.is_some_and(|n| {
                matches!(
                    self.nodes[n].ctrl.class.as_str(),
                    "GuiTextEditCtrl" | "GuiMLTextEditCtrl"
                )
            })
    }

    /// The control typed text goes into: the open dropdown, else the
    /// focused control. The IME candidate window sits under it.
    pub fn text_node(&self) -> Option<NodeId> {
        self.open_popup_node().or(self.focus)
    }

    /// The focused entry line's text, if an edit control has focus; a
    /// dropdown filter is not an entry line and has none.
    pub fn focused_edit_text(&self) -> Option<String> {
        let n = self.focus?;
        matches!(
            self.nodes[n].ctrl.class.as_str(),
            "GuiTextEditCtrl" | "GuiMLTextEditCtrl"
        )
        .then(|| self.edit_text(n))
    }

    /// What the player has typed into the open dropdown to filter it.
    pub fn popup_query(&self) -> Option<&str> {
        self.popup.map(|_| self.popup_query.as_str())
    }

    /// Visible rows. Disclosure rows have no selectable item ID and use
    /// i64::MIN here for inspection only; they never emit a Changed event.
    pub fn popup_rows(&self) -> Vec<(String, i64)> {
        let Some(p) = self.popup else {
            return Vec::new();
        };
        self.popup_shown
            .iter()
            .filter_map(|row| match row {
                PopupRow::Item(i) => self.nodes[p.node].state.items.get(*i).cloned(),
                PopupRow::Group(group) => Some((format!("{group} >"), i64::MIN)),
                PopupRow::Back => Some(("< Back".into(), i64::MIN)),
            })
            .collect()
    }

    /// A highlighted ordinary item; disclosure rows do not select values.
    pub fn popup_highlight(&self) -> Option<(String, i64)> {
        let p = self.popup?;
        let PopupRow::Item(item) = self.popup_shown.get(p.hover?)? else {
            return None;
        };
        self.nodes[p.node].state.items.get(*item).cloned()
    }

    /// Rest of the highlighted item after the typed text, shown as grey
    /// autocomplete when the item starts with it.
    pub fn popup_ghost(&self) -> Option<String> {
        if self.popup_query.is_empty() {
            return None;
        }
        let (text, _) = self.popup_highlight()?;
        let text = text.trim();
        let n = self.popup_query.chars().count();
        let head: String = text.chars().take(n).collect();
        (head.to_lowercase() == self.popup_query.to_lowercase())
            .then(|| text.chars().skip(n).collect())
    }

    /// Re-filter the open dropdown after the query changed. The highlight
    /// goes to the best match (the current choice when the query is empty).
    fn refilter_popup(&mut self) {
        let Some(mut p) = self.popup else {
            return;
        };
        let q = search_key(&self.popup_query);
        self.popup_shown.clear();
        let state = &self.nodes[p.node].state;
        if !q.is_empty() {
            let mut indices = Vec::new();
            filter_keys(&self.popup_keys, &q, &mut indices);
            self.popup_shown
                .extend(indices.into_iter().map(PopupRow::Item));
        } else if let Some(group) = &self.popup_group {
            self.popup_shown.push(PopupRow::Back);
            self.popup_shown
                .extend(state.items.iter().enumerate().filter_map(|(i, (_, id))| {
                    (state.popup_groups.get(id) == Some(group)).then_some(PopupRow::Item(i))
                }));
        } else {
            let selected = self.selected(p.node);
            let mut groups = Vec::new();
            for (i, (_, id)) in state.items.iter().enumerate() {
                if let Some(group) = state.popup_groups.get(id).filter(|g| !g.is_empty()) {
                    if !groups.contains(group) {
                        groups.push(group.clone());
                    }
                    // Keep the authored choice visible even if its family is collapsed.
                    if Some(*id) == selected {
                        self.popup_shown.push(PopupRow::Item(i));
                    }
                } else {
                    self.popup_shown.push(PopupRow::Item(i));
                }
            }
            self.popup_shown
                .extend(groups.into_iter().map(PopupRow::Group));
        }
        let anchor = self.nodes[p.node].rect;
        let room = (self.canvas.1 - anchor.bottom())
            .max(anchor.y)
            .max(p.row_h + 2);
        let capacity = p
            .capacity
            .min(((room - 2) / p.row_h.max(1)).max(1) as usize);
        p.rows = self.popup_shown.len().min(capacity).max(1);
        p.rect.h = p.rows as i32 * p.row_h + 2;
        p.rect.y = if anchor.bottom() + p.rect.h <= self.canvas.1 {
            anchor.bottom()
        } else {
            (anchor.y - p.rect.h).max(0)
        };
        p.scroll = 0;
        p.hover = if q.is_empty() {
            self.popup_shown.iter().position(|row| match row {
                PopupRow::Item(i) => state
                    .items
                    .get(*i)
                    .is_some_and(|(_, id)| Some(*id) == self.selected(p.node)),
                _ => false,
            })
        } else {
            self.popup_shown.iter().position(|row| match row {
                // A clear choice stays pinned during ordinary searches, but
                // typing its exact name is itself a deliberate selection.
                PopupRow::Item(i) => !pinned_key(&self.popup_keys[*i]) || self.popup_keys[*i] == q,
                _ => false,
            })
        };
        if let Some(i) = p.hover {
            p.scroll_to(i, self.popup_shown.len());
        }
        self.popup = Some(p);
    }

    pub fn close_popup(&mut self) {
        self.popup = None;
    }

    fn choose_popup_item(&mut self, mut p: Popup, row: usize, out: &mut Vec<ViewEvent>) {
        let Some(choice) = self.popup_shown.get(row).cloned() else {
            return;
        };
        match choice {
            PopupRow::Item(i) => {
                self.popup = None;
                if let Some((_, item)) = self.nodes[p.node].state.items.get(i).cloned() {
                    self.nodes[p.node].state.value = Value::Selected(Some(item));
                    out.push(ViewEvent {
                        node: p.node,
                        kind: EventKind::Changed,
                    });
                }
            }
            PopupRow::Group(group) => {
                self.popup_group = Some(group);
                self.popup_query.clear();
                p.dragging = false;
                self.popup = Some(p);
                self.refilter_popup();
                if let Some(p) = &mut self.popup {
                    p.hover = None;
                }
            }
            PopupRow::Back => {
                self.popup_group = None;
                self.popup_query.clear();
                p.dragging = false;
                self.popup = Some(p);
                self.refilter_popup();
                if let Some(p) = &mut self.popup {
                    p.hover = None;
                }
            }
        }
    }

    fn scroll_popup(&mut self, rows: i32) {
        if let Some(p) = &mut self.popup {
            let items = self.popup_shown.len();
            let max = items.saturating_sub(p.rows) as i32;
            p.scroll = (p.scroll as i32 + rows).clamp(0, max) as usize;
        }
    }

    /// Mouse press while a list is open: rows choose, the scroll bar
    /// scrolls, anything else closes the list without reaching the control
    /// underneath.
    fn popup_mouse_down(&mut self, mut p: Popup, x: i32, y: i32, out: &mut Vec<ViewEvent>) {
        let items = self.popup_shown.len();
        if let Some(i) = p.row_at(x, y, items) {
            self.choose_popup_item(p, i, out);
        } else if let Some(bar) = p.scroll_bar(items).filter(|b| b.contains(x, y)) {
            let step = if y < bar.y + POPUP_BAR {
                -1
            } else if y >= bar.bottom() - POPUP_BAR {
                1
            } else if y < bar.y + bar.h / 2 {
                -(p.rows as i32)
            } else {
                p.rows as i32
            };
            p.dragging = false;
            self.popup = Some(p);
            self.scroll_popup(step);
        } else {
            self.popup = None;
        }
    }

    /// Keyboard while a list is open. The list owns every key so nothing
    /// leaks to the dialog or gameplay underneath.
    /// Typing filters it (`char`): Backspace edits the filter, Escape clears
    /// it and then closes, Enter or Tab takes the highlighted row.
    fn popup_key(&mut self, mut p: Popup, key: Key, out: &mut Vec<ViewEvent>) {
        let items = self.popup_shown.len();
        let last = items.saturating_sub(1);
        let cur = p.hover;
        let next = match key {
            Key::Escape if !self.popup_query.is_empty() => {
                self.popup_query.clear();
                self.refilter_popup();
                return;
            }
            Key::Escape if self.popup_group.is_some() => {
                self.popup_group = None;
                self.refilter_popup();
                return;
            }
            Key::Escape => {
                self.popup = None;
                return;
            }
            Key::Backspace => {
                if self.popup_query.pop().is_some() || self.popup_group.take().is_some() {
                    self.refilter_popup();
                }
                return;
            }
            Key::Return | Key::NumpadEnter | Key::Tab => {
                match cur {
                    Some(i) => self.choose_popup_item(p, i, out),
                    None => self.popup = None,
                }
                return;
            }
            Key::Up => cur.map_or(last, |i| i.saturating_sub(1)),
            Key::Down => cur.map_or(0, |i| (i + 1).min(last)),
            Key::PageUp => cur.map_or(0, |i| i.saturating_sub(p.rows)),
            Key::PageDown => cur.map_or(0, |i| (i + p.rows).min(last)),
            Key::Home => 0,
            Key::End => last,
            _ => return,
        };
        if items > 0 {
            p.hover = Some(next);
            p.scroll_to(next, items);
            self.popup = Some(p);
        }
    }

    // ------------------------------------------------------------------ input

    fn clickable(&self, id: NodeId) -> bool {
        matches!(
            self.nodes[id].ctrl.class.as_str(),
            "GuiBitmapButtonCtrl"
                | "GuiButtonCtrl"
                | "GuiCheckBoxCtrl"
                | "GuiRadioCtrl"
                | "GuiPopUpMenuCtrl"
                | "GuiTextEditCtrl"
                | "GuiMLTextEditCtrl"
                | "GuiTextListCtrl"
                | "GuiSliderCtrl"
                | "GuiScrollCtrl"
                | "GuiWindowCtrl"
        )
    }

    /// Deepest visible control containing the point (respecting parent clips).
    pub fn hit(&self, x: i32, y: i32) -> Option<NodeId> {
        self.hit_in(
            self.root,
            x,
            y,
            Rect::new(0, 0, self.canvas.0, self.canvas.1),
        )
    }

    fn hit_in(&self, id: NodeId, x: i32, y: i32, clip: Rect) -> Option<NodeId> {
        let n = &self.nodes[id];
        if !n.state.visible {
            return None;
        }
        let c = clip.intersect(&self.bounds(id))?;
        if !c.contains(x, y) {
            return None;
        }
        if n.ctrl.class != "GuiShapeNameHud" {
            for &k in n.children.iter().rev() {
                if let Some(h) = self.hit_in(k, x, y, c) {
                    return Some(h);
                }
            }
        }
        Some(id)
    }

    /// Nearest clickable ancestor-or-self of the hit control.
    fn target(&self, x: i32, y: i32) -> Option<NodeId> {
        let mut id = self.hit(x, y)?;
        loop {
            if self.clickable(id) && self.nodes[id].state.active {
                return Some(id);
            }
            id = self.nodes[id].parent?;
        }
    }

    /// Another modal view (or another application) owns the pointer. Reset
    /// hover so a later real entry produces exactly one new Hover event.
    pub fn mouse_leave(&mut self) {
        self.hover = None;
        self.scroll_drag = None;
        self.window_drag = None;
        self.window_resize = None;
        self.edit_drag = None;
        self.row_drag = None;
        self.close_hot = false;
    }

    pub fn mouse_move(&mut self, x: i32, y: i32, out: &mut Vec<ViewEvent>) {
        self.mouse = (x, y);
        if let Some(p) = &mut self.popup {
            let items = self.popup_shown.len();
            if let Some(i) = p.row_at(x, y, items) {
                p.hover = Some(i);
            }
            return;
        }
        if let Some((id, grab, uh, dh)) = self.scroll_drag {
            self.drag_scroll(id, y - grab, uh, dh);
            return;
        }
        if let Some((id, lx, ly)) = self.window_drag {
            self.drag_window(id, x - lx, y - ly);
            self.window_drag = Some((id, x, y));
            return;
        }
        if let Some((id, lx, ly, w, h)) = self.window_resize {
            self.resize_window(id, if w { x - lx } else { 0 }, if h { y - ly } else { 0 });
            self.window_resize = Some((id, x, y, w, h));
            return;
        }
        if let Some(drag) = &mut self.row_drag
            && !drag.moving
        {
            drag.moving = (x - drag.from.0).abs().max((y - drag.from.1).abs()) >= ROW_DRAG_START;
        }
        if let Some((id, MouseButton::Left)) = self.pressed
            && self.nodes[id].ctrl.class == "GuiSliderCtrl"
        {
            self.slide_to(id, x);
            out.push(ViewEvent {
                node: id,
                kind: EventKind::Changed,
            });
        }
        if let Some((id, MouseButton::Left)) = self.pressed
            && let Some((pid, press_idx, bounds)) = self.edit_drag.clone()
            && pid == id
        {
            // First move after the press starts the selection at the pressed
            // character; later moves extend it (V21-style).
            let n = &mut self.nodes[pid];
            if n.state.select_anchor.is_none() {
                n.state.select_anchor = Some(press_idx);
            }
            let idx = Self::index_at(&bounds, x);
            if idx != n.state.cursor {
                n.state.cursor = idx;
                out.push(ViewEvent {
                    node: pid,
                    kind: EventKind::Changed,
                });
            }
        }
        let t = self.target(x, y);
        if t != self.hover {
            self.hover = t;
            if let Some(h) = t {
                out.push(ViewEvent {
                    node: h,
                    kind: EventKind::Hover,
                });
            }
        }
        self.close_hot = self.hover.is_some_and(|h| {
            self.nodes[h].ctrl.class == "GuiWindowCtrl" && self.close_rect(h, 16, 16).contains(x, y)
        });
    }

    fn slide_to(&mut self, id: NodeId, x: i32) {
        let r = self.nodes[id].rect;
        let (lo, hi) = self.range(id);
        let t = ((x - r.x - 4) as f32 / (r.w - 8).max(1) as f32).clamped(0.0, 1.0);
        let mut v = lo + t * (hi - lo);
        if let Some(ticks) = self.nodes[id]
            .ctrl
            .field("snap")
            .filter(|s| *s == "1")
            .and(self.nodes[id].ctrl.field("ticks"))
            .and_then(|t| t.parse::<f32>().ok())
        {
            let step = (hi - lo) / (ticks + 1.0);
            v = lo + ((v - lo) / step).round() * step;
        }
        self.nodes[id].state.value = Value::Num(v);
    }

    pub fn mouse_down(
        &mut self,
        b: MouseButton,
        x: i32,
        y: i32,
        pack: &Pack,
        out: &mut Vec<ViewEvent>,
    ) {
        self.mouse = (x, y);
        if let Some(p) = self.popup {
            self.popup_mouse_down(p, x, y, out);
            return;
        }
        let Some(t) = self.target(x, y) else {
            self.focus = None;
            return;
        };
        self.pressed = Some((t, b));
        let class = self.nodes[t].ctrl.class.clone();
        // GuiWindowCtrl::onMouseDown: a press on the title bar, off the close
        // box, drags the window (`canMove`).
        // GuiWindowCtrl::onMouseDown: its right and bottom edges resize it
        // (`resizeWidth`, `resizeHeight`); the title bar, off the close
        // box, drags it (`canMove`).
        let edges = (class == "GuiWindowCtrl" && b == MouseButton::Left).then(|| {
            let r = self.nodes[t].rect;
            let c = &self.nodes[t].ctrl;
            (
                c.field("resizeWidth") == Some("1") && x >= r.right() - RESIZE_EDGE,
                c.field("resizeHeight") == Some("1") && y >= r.bottom() - RESIZE_EDGE,
            )
        });
        if let Some((w, h)) = edges.filter(|(w, h)| *w || *h) {
            self.window_resize = Some((t, x, y, w, h));
        } else if class == "GuiWindowCtrl"
            && b == MouseButton::Left
            && self.nodes[t].ctrl.field("canMove") != Some("0")
            && y < self.nodes[t].rect.y + self.title_height(pack, t)
            && !(0..3).any(|slot| self.title_button(t, slot).contains(x, y))
        {
            self.window_drag = Some((t, x, y));
        }
        self.link = None;
        match class.as_str() {
            // `GuiMLTextCtrl::onURL`: a press on a link.
            "GuiMLTextCtrl" if b == MouseButton::Left => {
                let r = self.nodes[t].rect;
                let text = self.text_of(t);
                if let Some(url) =
                    Self::ml_link_at(pack, &self.nodes[t].ctrl.style, &text, r, (x, y))
                {
                    self.link = Some(url);
                    out.push(ViewEvent {
                        node: t,
                        kind: EventKind::Click,
                    });
                }
            }
            "GuiTextEditCtrl" | "GuiMLTextEditCtrl" => {
                self.focus = Some(t);
                self.nodes[t].state.select_anchor = None;
                let len = self.edit_text(t).chars().count();
                self.nodes[t].state.cursor = len;
                // Remember where the press landed so a drag can select from
                // that character (single-line edits, like V21's mouse
                // selection over chat text).
                if b == MouseButton::Left {
                    self.edit_drag = self
                        .char_bounds(t, pack)
                        .map(|b| (t, Self::index_at(&b, x), b));
                }
            }
            "GuiSliderCtrl" if b == MouseButton::Left => {
                self.slide_to(t, x);
                out.push(ViewEvent {
                    node: t,
                    kind: EventKind::Changed,
                });
            }
            "GuiPopUpMenuCtrl"
                if b == MouseButton::Left && !self.nodes[t].state.items.is_empty() =>
            {
                self.open_popup(pack, t);
            }
            // GuiScrollCtrl: arrows step a row, the thumb drags and the
            // track pages by the visible height.
            "GuiScrollCtrl" if b == MouseButton::Left => {
                let r = self.nodes[t].rect;
                let bw = self.scroll_bar_width(pack, t);
                if bw > 0 && x >= r.right() - bw {
                    let (uh, dh) = self.scroll_arrows(pack, t);
                    let offset = self.nodes[t].state.scroll_y;
                    let content = self.content_height(t);
                    let track = (r.y + uh, r.h - uh - dh);
                    if y < r.y + uh {
                        self.scroll_by(t, -self.scroll_step(t));
                    } else if y >= r.bottom() - dh {
                        self.scroll_by(t, self.scroll_step(t));
                    } else if let Some((ty, th)) = thumb(track.0, track.1, content, r.h, offset) {
                        if y < ty {
                            self.scroll_by(t, -r.h);
                        } else if y >= ty + th {
                            self.scroll_by(t, r.h);
                        } else {
                            self.scroll_drag = Some((t, y - ty, uh, dh));
                        }
                    }
                }
            }
            "GuiTextListCtrl" if b == MouseButton::Left => {
                let r = self.nodes[t].rect;
                let rh = self.list_row_height(pack, t);
                let i = ((y - r.y) / rh.max(1)) as usize;
                if let Some((text, item)) = self.nodes[t].state.items.get(i).cloned() {
                    // A disabled row (Start Game's map list greys out every
                    // map but a mode's own): the click neither selects it nor
                    // fires events.
                    if self.nodes[t].state.disabled_items.contains(&item) {
                        return;
                    }
                    // A click on the row's check box toggles it at once and
                    // is never half of a double-click.
                    let check = self.list_check_column(t).filter(|&c| {
                        let cols = self.list_columns(t);
                        let inset = self.list_row_inset(t, item);
                        let from = cols.get(c).copied().unwrap_or(0);
                        let to = cols.get(c + 1).copied().unwrap_or(r.w - inset);
                        (from..to).contains(&(x - r.x - inset))
                            && text.split('\t').nth(c).and_then(parse_check_cell).is_some()
                    });
                    if check.is_some() {
                        self.nodes[t].state.value = Value::Selected(Some(item));
                        out.push(ViewEvent {
                            node: t,
                            kind: EventKind::Changed,
                        });
                        out.push(ViewEvent {
                            node: t,
                            kind: EventKind::Toggle,
                        });
                        self.last_click = None;
                        return;
                    }
                    let double = self.last_click.is_some_and(|(n, when)| {
                        n == t
                            && self.time_ms.saturating_sub(when) < 400
                            && self.selected(t) == Some(item)
                    });
                    self.nodes[t].state.value = Value::Selected(Some(item));
                    out.push(ViewEvent {
                        node: t,
                        kind: EventKind::Changed,
                    });
                    if double {
                        out.push(ViewEvent {
                            node: t,
                            kind: EventKind::Submit,
                        });
                    }
                    self.last_click = Some((t, self.time_ms));
                    if self.drags_rows(t) {
                        self.row_drag = Some(RowDrag {
                            list: t,
                            item,
                            text,
                            from: (x, y),
                            moving: false,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    /// A text list whose rows can be dragged to another such list.
    fn drags_rows(&self, id: NodeId) -> bool {
        let n = &self.nodes[id];
        n.ctrl.class == "GuiTextListCtrl" && n.ctrl.field("dragRows") == Some("1") && n.state.active
    }

    /// The row-dragging list under a point: the list itself, or the
    /// scroll holding it when the point is below its last row.
    fn drop_list_at(&self, x: i32, y: i32) -> Option<NodeId> {
        let mut id = self.hit(x, y)?;
        loop {
            if self.drags_rows(id) {
                return Some(id);
            }
            if self.nodes[id].ctrl.class == "GuiScrollCtrl"
                && let Some(&list) = self.nodes[id]
                    .children
                    .iter()
                    .find(|&&k| self.drags_rows(k))
            {
                return Some(list);
            }
            id = self.nodes[id].parent?;
        }
    }

    /// Where the last [`EventKind::Drop`] put its row, once.
    pub fn take_drop(&mut self) -> Option<RowDrop> {
        self.dropped.take()
    }

    /// End a row drag at the point: a [`EventKind::Drop`] on the list it
    /// was let go over. True when the release was a drag, not a click.
    fn drop_row(&mut self, pack: &Pack, x: i32, y: i32, out: &mut Vec<ViewEvent>) -> bool {
        let Some(drag) = self.row_drag.take() else {
            return false;
        };
        if !drag.moving {
            return false;
        }
        let Some(to) = self.drop_list_at(x, y) else {
            return true;
        };
        let r = self.nodes[to].rect;
        let rh = self.list_row_height(pack, to).max(1);
        let at = (r.contains(x, y))
            .then(|| self.nodes[to].state.items.get(((y - r.y) / rh) as usize))
            .flatten()
            .map(|(_, item)| *item);
        self.dropped = Some(RowDrop {
            from: drag.list,
            item: drag.item,
            to,
            at,
        });
        out.push(ViewEvent {
            node: to,
            kind: EventKind::Drop,
        });
        true
    }

    pub fn mouse_up(
        &mut self,
        b: MouseButton,
        x: i32,
        y: i32,
        _pack: &Pack,
        out: &mut Vec<ViewEvent>,
    ) {
        self.mouse = (x, y);
        self.scroll_drag = None;
        self.window_drag = None;
        self.window_resize = None;
        if let Some(mut open) = self.popup {
            // Press-drag-release over a row picks it, like Torque's list.
            let items = self.popup_shown.len();
            match open.row_at(x, y, items) {
                Some(i) if open.dragging => self.choose_popup_item(open, i, out),
                _ => {
                    open.dragging = false;
                    self.popup = Some(open);
                }
            }
            self.pressed = None;
            return;
        }
        if b == MouseButton::Left && self.drop_row(_pack, x, y, out) {
            self.pressed = None;
            return;
        }
        let Some((p, pb)) = self.pressed.take() else {
            return;
        };
        self.edit_drag = None;
        if pb != b {
            return;
        }
        let over = self.target(x, y) == Some(p);
        if !over {
            return;
        }
        let class = self.nodes[p].ctrl.class.clone();
        match (class.as_str(), b) {
            ("GuiWindowCtrl", MouseButton::Left) if self.close_rect(p, 16, 16).contains(x, y) => {
                out.push(ViewEvent {
                    node: p,
                    kind: EventKind::Close,
                });
            }
            ("GuiWindowCtrl", MouseButton::Left)
                if self.nodes[p].ctrl.field("canMaximize") == Some("1")
                    && self.title_button(p, 1).contains(x, y) =>
            {
                let s = &mut self.nodes[p].state;
                s.maximized = !s.maximized;
                s.minimized = None;
                self.relayout();
            }
            ("GuiWindowCtrl", MouseButton::Left)
                if self.nodes[p].ctrl.field("canMinimize") == Some("1")
                    && self.title_button(p, 2).contains(x, y) =>
            {
                let title = self.title_height(_pack, p);
                let s = &mut self.nodes[p].state;
                s.minimized = if s.minimized.is_some() {
                    None
                } else {
                    Some(title + 4)
                };
                s.maximized = false;
                self.relayout();
            }
            ("GuiCheckBoxCtrl", MouseButton::Left) => {
                let v = !self.bool_value(p);
                self.set_bool(p, v);
                out.push(ViewEvent {
                    node: p,
                    kind: EventKind::Changed,
                });
                out.push(ViewEvent {
                    node: p,
                    kind: EventKind::Click,
                });
            }
            ("GuiRadioCtrl", MouseButton::Left) => {
                self.select_radio(p);
                out.push(ViewEvent {
                    node: p,
                    kind: EventKind::Changed,
                });
                out.push(ViewEvent {
                    node: p,
                    kind: EventKind::Click,
                });
            }
            ("GuiBitmapButtonCtrl" | "GuiButtonCtrl", MouseButton::Left) => {
                let double = self
                    .last_click
                    .is_some_and(|(n, when)| n == p && self.time_ms.saturating_sub(when) < 400);
                out.push(ViewEvent {
                    node: p,
                    kind: EventKind::Click,
                });
                if double {
                    out.push(ViewEvent {
                        node: p,
                        kind: EventKind::DoubleClick,
                    });
                }
                self.last_click = Some((p, self.time_ms));
            }
            ("GuiBitmapButtonCtrl" | "GuiButtonCtrl", MouseButton::Right) => {
                out.push(ViewEvent {
                    node: p,
                    kind: EventKind::RightClick,
                });
            }
            ("GuiTextEditCtrl" | "GuiMLTextEditCtrl", MouseButton::Left) => {
                // A drag that ended back on its start point selected nothing:
                // collapse to the plain-click state (caret at end of text).
                let len = self.edit_text(p).chars().count();
                let s = &mut self.nodes[p].state;
                if s.select_anchor == Some(s.cursor) {
                    s.select_anchor = None;
                    s.cursor = len;
                }
            }
            _ => {}
        }
    }

    /// Radio buttons: exclusive within the same parent and `groupNum`.
    pub fn select_radio(&mut self, id: NodeId) {
        let group = self.nodes[id].ctrl.group;
        if let Some(parent) = self.nodes[id].parent {
            for k in self.nodes[parent].children.clone() {
                if self.nodes[k].ctrl.class == "GuiRadioCtrl" && self.nodes[k].ctrl.group == group {
                    self.nodes[k].state.value = Value::Bool(k == id);
                }
            }
        }
    }

    pub fn scroll_by(&mut self, id: NodeId, dy: i32) {
        let to = self.nodes[id].state.scroll_y + dy;
        self.scroll_to(id, to);
    }

    /// Set a scroll control's offset and move its children with it.
    pub fn scroll_to(&mut self, id: NodeId, y: i32) {
        let max = (self.content_height(id) - self.nodes[id].rect.h).max(0);
        let y = y.clamp(0, max);
        if self.nodes[id].state.scroll_y == y {
            return;
        }
        self.nodes[id].state.scroll_y = y;
        let a = authored_rect(&self.nodes[id].ctrl);
        let r = self.nodes[id].rect;
        self.layout_children(id, (a.w, a.h), r);
    }

    /// Scrolls a text list's scroll parent the least that shows `row`.
    pub fn reveal_row(&mut self, list: NodeId, row: i64) {
        let Some(scroll) = self.nodes[list]
            .parent
            .filter(|&p| self.nodes[p].ctrl.class == "GuiScrollCtrl")
        else {
            return;
        };
        let rh = self.nodes[list].state.row_height;
        let top = self.nodes[list].ctrl.position[1] + row as i32 * rh;
        let shown = self.nodes[scroll].rect.h;
        let y = self.nodes[scroll].state.scroll_y;
        if top < y {
            self.scroll_to(scroll, top);
        } else if top + rh > y + shown {
            self.scroll_to(scroll, top + rh - shown);
        }
    }

    /// Thumb dragged so its top is at `thumb_y`.
    fn drag_scroll(&mut self, id: NodeId, thumb_y: i32, uh: i32, dh: i32) {
        let r = self.nodes[id].rect;
        let content = self.content_height(id);
        let Some((_, th)) = thumb(r.y + uh, r.h - uh - dh, content, r.h, 0) else {
            return;
        };
        let free = (r.h - uh - dh - th).max(1);
        let t = (thumb_y - r.y - uh).clamp(0, free);
        let to = (t as i64 * (content - r.h) as i64 / free as i64) as i32;
        self.scroll_to(id, to);
    }

    /// Mouse wheel: scroll the innermost scroll control under the cursor.
    /// Returns true if consumed.
    pub fn wheel(&mut self, delta: i32) -> bool {
        if self.popup.is_some() {
            self.scroll_popup(-delta);
            return true;
        }
        let Some(mut id) = self.hit(self.mouse.0, self.mouse.1) else {
            return false;
        };
        loop {
            if self.nodes[id].ctrl.class == "GuiScrollCtrl" {
                self.scroll_by(id, -delta * self.scroll_step(id));
                return true;
            }
            match self.nodes[id].parent {
                Some(p) => id = p,
                None => return false,
            }
        }
    }

    /// Ctrl+wheel: the nearest scroll control under the cursor moves a page
    /// per notch (its height less one row, so the last row stays in view).
    /// Returns false when nothing under the cursor scrolls; an open popup
    /// keeps the plain wheel.
    pub fn wheel_page(&mut self, delta: i32) -> bool {
        if self.popup.is_some() {
            return self.wheel(delta);
        }
        let Some(mut id) = self.hit(self.mouse.0, self.mouse.1) else {
            return false;
        };
        loop {
            if self.nodes[id].ctrl.class == "GuiScrollCtrl" {
                let step = self.scroll_step(id);
                let page = (self.nodes[id].rect.h - step).max(step);
                self.scroll_by(id, -delta * page);
                return true;
            }
            match self.nodes[id].parent {
                Some(p) => id = p,
                None => return false,
            }
        }
    }

    /// The active selection of an edit control as (start, end) char indices,
    /// or None when the caret is collapsed.
    pub fn selected_range(&self, n: NodeId) -> Option<(usize, usize)> {
        let len = self.edit_text(n).chars().count();
        let c = self.nodes[n].state.cursor.min(len);
        let a = self.nodes[n].state.select_anchor?.min(len);
        (a != c).then(|| (a.min(c), a.max(c)))
    }

    /// The selected text of the focused edit control, if any. Ctrl/Cmd+C
    /// copies this before falling back to the whole line.
    pub fn focused_edit_selection(&self) -> Option<String> {
        let f = self.focus?;
        let (s, e) = self.selected_range(f)?;
        Some(self.edit_text(f).chars().skip(s).take(e - s).collect())
    }

    /// Ctrl/Cmd+X: remove the focused edit's selection, or the whole line
    /// when nothing is selected (mirroring what Ctrl/Cmd+C copies). The
    /// caret lands where the cut range began. Returns true when a text box
    /// had focus.
    pub fn cut_focused_edit(&mut self, out: &mut Vec<ViewEvent>) -> bool {
        let Some(f) = self.focus else {
            return false;
        };
        if !matches!(
            self.nodes[f].ctrl.class.as_str(),
            "GuiTextEditCtrl" | "GuiMLTextEditCtrl"
        ) {
            return false;
        }
        let len = self.edit_text(f).chars().count();
        let c = self.nodes[f].state.cursor.min(len);
        let (s, e) = match self.nodes[f].state.select_anchor {
            Some(a) if a != c => (a.min(c), a.max(c)),
            _ => (0, len),
        };
        let mut t: Vec<char> = self.edit_text(f).chars().collect();
        t.drain(s..e);
        self.nodes[f].state.select_anchor = None;
        self.nodes[f].state.cursor = s;
        let text: String = t.into_iter().collect();
        self.nodes[f].state.value = Value::Text(text);
        out.push(ViewEvent {
            node: f,
            kind: EventKind::Changed,
        });
        true
    }

    /// Absolute x of every character boundary in a single-line edit's text,
    /// laid out the way the renderer draws it: style offset plus 2px inset,
    /// minus caret scroll. None without a measurable font (bare fixtures) or
    /// for wrapped multi-line edits, so mouse selection degrades gracefully.
    fn char_bounds(&self, id: NodeId, pack: &Pack) -> Option<Vec<i32>> {
        let n = &self.nodes[id];
        if n.ctrl.class != "GuiTextEditCtrl" {
            return None;
        }
        let s = self.style(pack, id)?;
        let font = Self::font_id(pack, s).and_then(|f| Font::get(pack, f))?;
        let t = self.edit_text(id);
        let shown = if n.ctrl.field("password") == Some("1") {
            "*".repeat(t.chars().count())
        } else {
            t
        };
        let r = n.rect;
        let inner_x = r.x + s.text_offset[0] + 2;
        let before: String = shown.chars().take(n.state.cursor).collect();
        let scroll = (font.width(&before) - (r.w - 4 - 2)).max(0);
        let base = inner_x - scroll;
        let mut xs = Vec::with_capacity(shown.chars().count() + 1);
        let mut pref = String::new();
        xs.push(base);
        for ch in shown.chars() {
            pref.push(ch);
            xs.push(base + font.width(&pref));
        }
        Some(xs)
    }

    /// Char index under pixel x for `char_bounds` offsets: the caret snaps to
    /// the nearer edge of the character under x, like a text editor.
    fn index_at(bounds: &[i32], x: i32) -> usize {
        let mut idx = 0;
        for (k, &b) in bounds.iter().enumerate() {
            if b <= x {
                idx = k;
            } else {
                break;
            }
        }
        if idx + 1 < bounds.len() && x - bounds[idx] > (bounds[idx + 1] - bounds[idx]) / 2 {
            idx += 1;
        }
        idx
    }

    /// Keyboard for the focused edit control. Returns true if consumed.
    pub fn key(&mut self, key: Key, mods: Modifiers, out: &mut Vec<ViewEvent>) -> bool {
        if let Some(p) = self.popup {
            self.popup_key(p, key, out);
            return true;
        }
        let Some(f) = self.focus else { return false };
        if !self.is_shown(f) {
            self.focus = None;
            return false;
        }
        let mut t: Vec<char> = self.edit_text(f).chars().collect();
        let cur = self.nodes[f].state.cursor.min(t.len());
        if key == Key::Letter('a')
            && (mods.ctrl || mods.cmd)
            && !mods.alt
            && matches!(
                self.nodes[f].ctrl.class.as_str(),
                "GuiTextEditCtrl" | "GuiMLTextEditCtrl"
            )
        {
            // Select the whole line: anchor at the start, caret at the end.
            self.nodes[f].state.select_anchor = Some(0);
            self.nodes[f].state.cursor = t.len();
            return true;
        }
        // Shift+arrows extend the selection from its anchor (or start one at
        // the caret), like V21's text editing.
        if mods.shift
            && !mods.ctrl
            && !mods.cmd
            && !mods.alt
            && matches!(key, Key::Left | Key::Right | Key::Home | Key::End)
        {
            let cur = self.nodes[f].state.cursor.min(t.len());
            if self.nodes[f].state.select_anchor.is_none() {
                self.nodes[f].state.select_anchor = Some(cur);
            }
            match key {
                Key::Left => self.nodes[f].state.cursor = cur.saturating_sub(1),
                Key::Right => self.nodes[f].state.cursor = (cur + 1).min(t.len()),
                Key::Home => self.nodes[f].state.cursor = 0,
                _ => self.nodes[f].state.cursor = t.len(),
            }
            return true;
        }
        if let Some((s, e)) = self.selected_range(f) {
            match key {
                // Backspace/Delete remove the whole selection.
                Key::Backspace | Key::Delete => {
                    t.drain(s..e);
                    self.nodes[f].state.select_anchor = None;
                    self.nodes[f].state.cursor = s;
                    let text: String = t.into_iter().collect();
                    self.nodes[f].state.value = Value::Text(text);
                    out.push(ViewEvent {
                        node: f,
                        kind: EventKind::Changed,
                    });
                    return true;
                }
                // A plain arrow collapses the selection to the edge it points
                // at (Notepad/VS Code semantics), without moving past it.
                Key::Left => {
                    self.nodes[f].state.select_anchor = None;
                    self.nodes[f].state.cursor = s;
                    return true;
                }
                Key::Right => {
                    self.nodes[f].state.select_anchor = None;
                    self.nodes[f].state.cursor = e;
                    return true;
                }
                _ => {}
            }
        }
        if matches!(key, Key::Home | Key::End) {
            self.nodes[f].state.select_anchor = None;
        }
        match key {
            Key::Backspace if cur > 0 => {
                t.remove(cur - 1);
                self.nodes[f].state.cursor = cur - 1;
            }
            Key::Delete if cur < t.len() => {
                t.remove(cur);
            }
            Key::Left => self.nodes[f].state.cursor = cur.saturating_sub(1),
            Key::Right => self.nodes[f].state.cursor = (cur + 1).min(t.len()),
            Key::Home => self.nodes[f].state.cursor = 0,
            Key::End => self.nodes[f].state.cursor = t.len(),
            Key::Return | Key::NumpadEnter => {
                out.push(ViewEvent {
                    node: f,
                    kind: EventKind::Submit,
                });
                return true;
            }
            Key::Tab => {
                self.focus_next(f, mods.shift);
                return true;
            }
            Key::Backspace | Key::Delete => {}
            _ => return false,
        }
        let s: String = t.into_iter().collect();
        self.nodes[f].state.value = Value::Text(s);
        out.push(ViewEvent {
            node: f,
            kind: EventKind::Changed,
        });
        true
    }

    fn focus_next(&mut self, from: NodeId, back: bool) {
        let edits: Vec<NodeId> = self
            .walk()
            .filter(|&n| {
                matches!(self.nodes[n].ctrl.class.as_str(), "GuiTextEditCtrl")
                    && self.is_shown(n)
                    && self.nodes[n].state.active
            })
            .collect();
        if let Some(i) = edits.iter().position(|&e| e == from) {
            let j = if back {
                (i + edits.len() - 1) % edits.len()
            } else {
                (i + 1) % edits.len()
            };
            self.focus = Some(edits[j]);
            let len = self.edit_text(edits[j]).chars().count();
            self.nodes[edits[j]].state.select_anchor = None;
            self.nodes[edits[j]].state.cursor = len;
        }
    }

    /// Typed character for the focused edit control.
    /// With a dropdown open, the character goes into its type-to-filter
    /// query instead.
    pub fn char(&mut self, c: char, out: &mut Vec<ViewEvent>) -> bool {
        if self.popup.is_some() {
            if !c.is_control() && text::to_cp1252(c).is_some() && self.popup_query.len() < 64 {
                self.popup_query.push(c);
                self.refilter_popup();
            }
            return true;
        }
        let Some(f) = self.focus else { return false };
        let c = if self.nodes[f].state.name_text {
            match bri_console::names::name_char(c) {
                Some(c) => c,
                None => return true,
            }
        } else if c.is_control() || text::to_cp1252(c).is_none() {
            return true;
        } else {
            c
        };
        let max = self.nodes[f]
            .ctrl
            .field("maxLength")
            .and_then(|m| m.parse::<usize>().ok())
            .unwrap_or(255);
        let mut t: Vec<char> = self.edit_text(f).chars().collect();
        if let Some((s, e)) = self.selected_range(f) {
            // Typing replaces the selection, like a normal text editor.
            t.drain(s..e);
            self.nodes[f].state.cursor = s;
            self.nodes[f].state.select_anchor = None;
        }
        if t.len() >= max {
            return true;
        }
        let cur = self.nodes[f].state.cursor.min(t.len());
        t.insert(cur, c);
        self.nodes[f].state.cursor = cur + 1;
        self.nodes[f].state.value = Value::Text(t.into_iter().collect());
        out.push(ViewEvent {
            node: f,
            kind: EventKind::Changed,
        });
        true
    }

    /// Accelerator lookup: first visible, active control (tree order) whose
    /// `accelerator` matches (GuiCanvas accelerator map semantics).
    pub fn accelerator(&self, key: Key, mods: Modifiers) -> Option<NodeId> {
        let pressed = Chord { mods, key };
        self.walk().find(|&n| {
            let c = &self.nodes[n].ctrl;
            c.accelerator
                .as_deref()
                .and_then(Chord::parse)
                .is_some_and(|a| {
                    a == pressed
                        || (a.key == Key::Return && key == Key::NumpadEnter && a.mods == mods)
                })
                && self.is_shown(n)
                && self.nodes[n].state.active
        })
    }

    pub fn tick(&mut self, dt_ms: u64) {
        self.time_ms += dt_ms;
    }
}

/// GuiControl::parentResized for one control (Torque3D guiControl.cpp:1348).
pub fn resize(
    a: Rect,
    h: HSizing,
    v: VSizing,
    min: [i32; 2],
    old: (i32, i32),
    new: (i32, i32),
) -> Rect {
    let (dx, dy) = (new.0 - old.0, new.1 - old.1);
    if matches!((h, v), (HSizing::Relative, VSizing::Relative)) && old.0 > 0 && old.1 > 0 {
        return relative_uniform(a, min, old, new);
    }
    let (mut x, mut y, mut w, mut hh) = (a.x, a.y, a.w, a.h);
    match h {
        HSizing::Center => x = (new.0 - a.w) >> 1,
        HSizing::Width => w = a.w + dx,
        HSizing::Left => x = a.x + dx,
        HSizing::Relative if old.0 != 0 => {
            x = (a.x as f32 / old.0 as f32 * new.0 as f32).round() as i32;
            w = (a.w as f32 / old.0 as f32 * new.0 as f32).round() as i32;
        }
        _ => {}
    }
    match v {
        VSizing::Center => y = (new.1 - a.h) >> 1,
        VSizing::Height => hh = a.h + dy,
        VSizing::Top => y = a.y + dy,
        VSizing::Relative if old.1 != 0 => {
            y = (a.y as f32 / old.1 as f32 * new.1 as f32).round() as i32;
            hh = (a.h as f32 / old.1 as f32 * new.1 as f32).round() as i32;
        }
        _ => {}
    }
    // GuiControl::resize clamps the extent to minExtent.
    Rect::new(x, y, w.max(min[0]), hh.max(min[1]))
}

/// Source rectangle (pixels) of an image that covers `dst` at its own aspect,
/// cropping the overflow evenly from both sides.
pub(crate) fn cover_src(img: (f32, f32), dst: (f32, f32)) -> [f32; 4] {
    if img.0 <= 0.0 || img.1 <= 0.0 || dst.0 <= 0.0 || dst.1 <= 0.0 {
        return [0.0, 0.0, img.0, img.1];
    }
    let k = (dst.0 / img.0).max(dst.1 / img.1);
    let (w, h) = (dst.0 / k, dst.1 / k);
    [(img.0 - w) / 2.0, (img.1 - h) / 2.0, w, h]
}

/// Torque scales a relative/relative control by the parent's change on each
/// axis separately, which squashes the main menu's text bitmaps on any aspect
/// other than 4:3. Keep v20's relative placement but scale the extent by one
/// factor so art keeps its aspect. Inside its relative cell the control hugs
/// the parent edge it was authored against, otherwise it stays centred.
fn relative_uniform(a: Rect, min: [i32; 2], old: (i32, i32), new: (i32, i32)) -> Rect {
    let sx = new.0 as f32 / old.0 as f32;
    let sy = new.1 as f32 / old.1 as f32;
    let k = sx.min(sy);
    let w = ((a.w as f32 * k).round() as i32).max(min[0]);
    let h = ((a.h as f32 * k).round() as i32).max(min[1]);
    let place = |pos: i32, len: i32, parent: i32, s: f32, fit: i32| {
        let (start, cell) = (pos as f32 * s, len as f32 * s);
        let slack = cell - fit as f32;
        (if pos <= 0 {
            start
        } else if pos + len >= parent {
            start + slack
        } else {
            start + slack / 2.0
        })
        .round() as i32
    };
    Rect::new(
        place(a.x, a.w, old.0, sx, w),
        place(a.y, a.h, old.1, sy, h),
        w,
        h,
    )
}

/// The answer a message box button's command gives: v20 wires its buttons
/// `MessageCallback(MessageBoxYesNoDlg,MessageBoxYesNoDlg.yesCallback);`,
/// so the dialog callback it names (`yesCallback`, `noCallback`) is the
/// answer, whatever the button says. `None` for any other command.
pub fn message_answer(command: &str) -> Option<bool> {
    let command = command.to_ascii_lowercase();
    if command.contains("nocallback") {
        Some(false)
    } else if command.contains("yescallback") {
        Some(true)
    } else {
        None
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn relative_controls_scale_uniformly_on_widescreen() {
        // v20's main menu Join button, left edge, on a 16:9 canvas.
        let join = Rect::new(0, 200, 224, 40);
        let r = resize(
            join,
            HSizing::Relative,
            VSizing::Relative,
            [8, 2],
            (640, 480),
            (960, 540),
        );
        assert_eq!(r, Rect::new(0, 225, 252, 45));
        // The About button, authored past the right edge, hugs it.
        let about = Rect::new(520, 390, 160, 30);
        let r = resize(
            about,
            HSizing::Relative,
            VSizing::Relative,
            [8, 2],
            (640, 480),
            (960, 540),
        );
        assert_eq!((r.w, r.h), (180, 34));
        assert_eq!(r.x + r.w, 1020);
        // 4:3 matches Torque exactly.
        let r = resize(
            about,
            HSizing::Relative,
            VSizing::Relative,
            [8, 2],
            (640, 480),
            (1280, 960),
        );
        assert_eq!(r, Rect::new(1040, 780, 320, 60));
    }

    #[test]
    fn backgrounds_crop_to_cover() {
        assert_eq!(
            cover_src((640.0, 480.0), (960.0, 540.0)),
            [0.0, 60.0, 640.0, 360.0]
        );
        assert_eq!(
            cover_src((640.0, 480.0), (640.0, 480.0)),
            [0.0, 0.0, 640.0, 480.0]
        );
    }
}
