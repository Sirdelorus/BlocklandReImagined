//! Initial native menu/connection screens. Remaining gameplay dialogs are
//! explicit development notices until their models are wired to controls.
use super::*;
use crate::api::*;
use crate::binds::{BindMap, DEFAULT_KEYBOARD, DEFAULT_MOUSE};
use crate::models::chat::{ChatSend, chat_send};
use crate::ui::{Callback, MessageBox};
use crate::view::{EventKind, message_answer};
use bri_console::Clamp;

const SERVER_TYPE: &str = "$Pref::Net::ServerType";
const MAX_PLAYERS: &str = "$Pref::Server::MaxPlayers";
/// Start Game's native Game Mode button (v20 had no game modes).
const GAME_MODE_BUTTON: &str = "SM_GameMode";
const GAME_MODE_COMMAND: &str = "nativegamemodes";
const COLORSET_BUTTON: &str = "SM_ColorSets";
const COLORSET_SUMMARY: &str = "SM_ColorSetName";
const COLORSET_COMMAND: &str = "nativecolorsets";

pub struct NativeScreen {
    id: ScreenId,
    view: View,
    map_ids: Vec<String>,
    server_addresses: Vec<String>,
    request: Option<RequestId>,
    /// The game mode the Start Game controls last showed.
    shown_mode: Option<Option<String>>,
    /// A local chooser changes prefs without waiting for a host action result.
    shown_colorset: Option<String>,
    /// Chat input: the sent line Up and Down have recalled, if any.
    history: Option<usize>,
    /// Join Server's sort: v20's `JS_serverList.sortedBy` column and
    /// `sortedAsc`. None keeps the host's order.
    server_sort: Option<(usize, bool)>,
    /// Extra room inserted for the admin-only Rule Workshop row.
    escape_workshop_layout_delta: i32,
}

/// One Join Server row's text in v20's sort column `col` (`JS_sortList`
/// and `JS_sortNumList`; 10 is the name without its favourite star).
enum SortKey {
    Text(String),
    Number(u64),
}
fn server_sort_key(s: &ServerInfo, col: usize) -> SortKey {
    let yes = |b: bool| SortKey::Text(if b { "Yes" } else { "" }.into());
    match col {
        0 => yes(s.password),
        1 => yes(s.dedicated),
        3 => SortKey::Number(s.ping_ms.map_or(u64::MAX, u64::from)),
        4 => SortKey::Number(u64::from(s.players)),
        7 => SortKey::Number(u64::from(s.bricks)),
        8 => SortKey::Text(s.map.to_lowercase()),
        _ => SortKey::Text(s.name.to_lowercase()),
    }
}
/// `JS_sortList(col, defaultDescending)`: the same column again flips the
/// order; a new column starts ascending unless it defaults to descending.
fn next_server_sort(current: Option<(usize, bool)>, command: &str) -> Option<(usize, bool)> {
    let args = command.split_once('(')?.1.split_once(')')?.0;
    let mut args = args.split(',').map(str::trim);
    let col = args.next()?.parse().ok()?;
    let descending = args.next().is_some_and(|a| a != "0");
    Some(match current {
        Some((c, asc)) if c == col => (col, !asc),
        _ => (col, !descending),
    })
}

/// The main menu's corner line: this build, and a newer release if found.
fn main_menu_version(core: &Core) -> String {
    let version = if core.version.is_empty() {
        "ReImagined".to_string()
    } else {
        format!("ReImagined {}", core.version)
    };
    match &core.newer_version {
        Some((name, _)) => format!("{version} - {name} is available"),
        None => version,
    }
}

impl NativeScreen {
    pub fn new(id: ScreenId, core: &Core) -> Self {
        let name = match id {
            ScreenId::MainMenu => "MainMenuGui",
            ScreenId::DefaultControls => "defaultControlsGui",
            ScreenId::StartMission => "startMissionGui",
            ScreenId::JoinServer => "JoinServerGui",
            ScreenId::ManualJoin => "ManualJoin",
            ScreenId::Connecting => "connectingGui",
            ScreenId::Loading => "LoadingGui",
            ScreenId::EscapeMenu => "escapeMenu",
            ScreenId::Play => "PlayGui",
            ScreenId::MessageInput(_) => "newMessageHud",
            ScreenId::About => "aboutDlg",
            _ => "MessageBoxOKDlg",
        };
        let mut s = Self {
            id,
            view: layout_view(core, name),
            map_ids: vec![],
            server_addresses: vec![],
            request: None,
            shown_mode: None,
            shown_colorset: None,
            server_sort: None,
            escape_workshop_layout_delta: 0,
            history: None,
        };
        // Preferences are data; script strings are never evaluated.
        for n in s.view.walk().collect::<Vec<_>>() {
            if let Some(var) = s.view.node(n).ctrl.variable.clone()
                && let Some(value) = core.prefs.get(&var)
            {
                s.view.set_text(n, value);
            }
        }
        match id {
            ScreenId::MainMenu => {
                for name in ["MM_AuthBar", "DemoBanner", "buyNowButton_W", "buyNowButton_B", "mm_Fade"] { s.visible(name, false); }
                if core.pack.has_image("screenshots/icepalace") { s.icon("MM_BG", &IconRef::Pack("screenshots/icepalace".into())); }
            }
            ScreenId::DefaultControls => {
                let mouse = if core.settings.binds.is_none() { DEFAULT_MOUSE } else { core.settings.mouse_type };
                s.radio(&format!("OPT_Mouse{}", mouse.min(3)));
                s.radio(&format!("OPT_Keyboard{}", core.settings.keyboard_type.min(1)));
                s.visible("DefaultControls_CancelBlocker", false);
            }
            ScreenId::StartMission => {
                for name in ["SM_demoBanner1", "SM_demoBanner2"] { s.visible(name, false); }
                s.hide_password_field("TxtServerPassword");
                // Internet hosts are joined by direct IP; there is no master
                // server listing.
                if let Some(n) = s.view.id("SM_PlayerCountMenu") {
                    s.view.state(n).items = (1..=32).map(|i| (i.to_string(), i)).collect();
                }
                let kind = core.prefs.str_or(SERVER_TYPE, "SinglePlayer");
                let radio = if kind.eq_ignore_ascii_case("LAN") {
                    "SM_OptLAN"
                } else if kind.eq_ignore_ascii_case("Internet") {
                    "SM_OptInternet"
                } else {
                    "SM_OptSinglePlayer"
                };
                s.radio(radio);
                s.server_type(core, radio != "SM_OptSinglePlayer");
                s.game_mode_button();
                s.colorset_button();
            }
            ScreenId::JoinServer => {
                s.visible("JSG_demoBanner", false); s.visible("JSG_demoBanner2", false);
                s.visible("JS_QueryInternetBlocker", false);
                // Filters narrowed the master server's list, and a LAN query
                // cannot be cancelled; neither applies to direct IP.
                for command in ["canvas.pushDialog(\"filtersGui\");", "joinServerGui.cancel();"] {
                    if let Some(n) = s.view.by_command(command) {
                        s.view.set_visible(n, false);
                    }
                }
                // There is no master server: Query Internet becomes the star
                // for servers the player wants to keep in the list.
                if let Some(n) = s.view.by_command("JoinServerGui.queryWebMaster();") {
                    s.view.set_text(n, "Favorite");
                }
            }
            ScreenId::About => s.set("aboutText", "Blockland ReImagined\nOriginal Blockland by Eric Hartman and contributors.\nNative engine rewrite — development build."),
            ScreenId::MessageInput(ch) => {
                // newMessageHud::open: "\c0SAY:" or "\c1TEAM:".
                s.set("NMH_Channel", if ch == ChatChannel::Say { "\u{E000}SAY:" } else { "\u{E001}TEAM:" });
                let size = super::options::chat_size(&core.prefs);
                for (name, style) in [("NMH_Type", "HUDChatTextEditSize"), ("NMH_Channel", "BlockChatChannelSize")] {
                    if let Some(n) = s.view.id(name) {
                        s.view.nodes[n].ctrl.style = format!("{style}{size}Profile");
                    }
                }
                s.view.focus = s.view.id("NMH_Type");
                s.place_chat_box(core);
            }
            ScreenId::ManualJoin => {
                s.hide_password_field("MJ_txtJoinPass");
                s.view.focus = s.view.id("MJ_txtIP");
            }
            // escapeMenu::onWake: plain buttons unless $Pref::Gui::ColorEscapeMenu.
            ScreenId::EscapeMenu if !core.prefs.bool_or("$Pref::Gui::ColorEscapeMenu", true) => {
                for n in s.view.walk().collect::<Vec<_>>() {
                    if s.view.node(n).ctrl.name.as_deref().is_some_and(|m| m.starts_with("EM_")) {
                        s.view.state(n).tint = Some(crate::geom::WHITE);
                    }
                }
            }
            ScreenId::Connecting | ScreenId::Loading | ScreenId::EscapeMenu | ScreenId::Play => {}
            _ => {
                s.set("MBOKFrame", "Interface under construction");
                s.set("MBOKText", "This screen isn't available yet.");
            }
        }
        if id == ScreenId::EscapeMenu {
            let parent = s
                .view
                .walk()
                .find(|n| s.view.node(*n).ctrl.class == "GuiWindowCtrl")
                .unwrap_or(s.view.root);

            // The authored pause menu's first gap is only 24 px. Reflow only
            // when this admin-only action is available; hidden clients keep
            // the original native positions and window size.
            let mut b = button(
                "BlockButtonProfile",
                Rect::new(10, 75, 200, 38),
                "base/client/ui/button1",
                "Make a Game",
                "ruleworkshop",
            );
            b.name = Some("EM_RuleWorkshop".into());
            let n = s.view.add(parent, b);
            s.view.set_visible(n, core.in_game() && core.is_admin());
        }
        if id == ScreenId::EscapeMenu {
            s.reflow_escape_workshop(core.in_game() && core.is_admin());
        }
        s.refresh(core);
        s
    }
    /// `newMessageHud::updatePosition` and `updateTypePosition`: the box sits
    /// right under the chat text, the typing field right after the channel
    /// label, and the field's height follows its font (`autoSizeHeight`).
    fn place_chat_box(&mut self, core: &Core) {
        let (Some(bx), Some(channel), Some(field)) = (
            self.view.id("NMH_Box"),
            self.view.id("NMH_Channel"),
            self.view.id("NMH_Type"),
        ) else {
            return;
        };
        let pack = &core.pack;
        let h = self.view.line_height(pack, field) + 4;
        let x = self.view.node(channel).ctrl.position[0] + self.view.pixel_width(pack, channel) + 2;
        let y = super::play::chat_bottom(core);
        let w = self.view.node(bx).ctrl.extent[0];
        let placed = |c: &crate::schema::Control| (c.position, c.extent);
        let before = (
            placed(&self.view.node(bx).ctrl),
            placed(&self.view.node(field).ctrl),
        );
        let nodes = &mut self.view.nodes;
        nodes[bx].ctrl.position[1] = y;
        nodes[bx].ctrl.extent[1] = h;
        nodes[channel].ctrl.extent[1] = h;
        nodes[field].ctrl.position = [x, 0];
        nodes[field].ctrl.extent = [(w - x - 2).max(1), h];
        if before
            != (
                placed(&self.view.node(bx).ctrl),
                placed(&self.view.node(field).ctrl),
            )
        {
            self.view.layout(core.logical.0, core.logical.1);
        }
    }
    fn set(&mut self, name: &str, text: &str) {
        if let Some(n) = self.view.id(name) {
            self.view.set_text(n, text);
        }
    }
    /// Join passwords are not checked by any server yet, so their fields
    /// and the "Password" label on the same row stay hidden.
    fn hide_password_field(&mut self, name: &str) {
        let Some(field) = self.view.id(name) else {
            return;
        };
        let (parent, y) = (
            self.view.node(field).parent,
            self.view.node(field).ctrl.position[1],
        );
        let labels: Vec<_> = self
            .view
            .walk()
            .filter(|&n| {
                let node = self.view.node(n);
                n != field
                    && node.parent == parent
                    && !node.ctrl.class.contains("Edit")
                    && (node.ctrl.position[1] - y).abs() <= 8
                    && node
                        .ctrl
                        .text
                        .as_deref()
                        .is_some_and(|t| t.to_ascii_lowercase().contains("password"))
            })
            .collect();
        for n in labels.into_iter().chain([field]) {
            self.view.set_visible(n, false);
        }
    }
    fn visible(&mut self, name: &str, value: bool) {
        if let Some(n) = self.view.id(name) {
            self.view.set_visible(n, value);
        }
    }
    fn radio(&mut self, name: &str) {
        if let Some(n) = self.view.id(name) {
            self.view.select_radio(n);
        }
    }
    fn edit(&self, name: &str) -> String {
        self.view
            .id(name)
            .map(|n| self.view.edit_text(n))
            .unwrap_or_default()
    }
    fn checked(&self, name: &str) -> bool {
        self.view.id(name).is_some_and(|n| self.view.bool_value(n))
    }
    fn selected(&self, name: &str) -> Option<usize> {
        self.view
            .id(name)
            .and_then(|n| self.view.selected(n))
            .and_then(|i| i.try_into().ok())
    }
    fn icon(&mut self, name: &str, icon: &IconRef) {
        if let Some(n) = self.view.id(name) {
            self.view.set_icon(n, icon);
        }
    }
    /// Start Game's Game Mode button, above Start in the same column.
    fn game_mode_button(&mut self) {
        let Some(start) = self.view.by_command("SM_StartMission();") else {
            return;
        };
        let parent = self.view.node(start).parent.unwrap_or(self.view.root);
        // Beside v20's Advanced Config / Music Files / Add-Ons row: above
        // Launch Game it covered the map preview's description.
        let anchor = self
            .view
            .by_command("canvas.pushDialog(AddOnsGui);")
            .filter(|&n| self.view.node(n).parent == Some(parent));
        let (rect, h_sizing, v_sizing) = match anchor {
            Some(tab) => {
                let c = &self.view.node(tab).ctrl;
                let ([x, y], [w, h]) = (c.position, c.extent);
                // Wide enough for "Game Mode: <name>"; the tab row ends well
                // before the dialog's right edge, so there is room.
                (Rect::new(x + w + 7, y, 200, h), c.h_sizing, c.v_sizing)
            }
            None => {
                let c = &self.view.node(start).ctrl;
                let ([x, y], [w, h]) = (c.position, c.extent);
                (Rect::new(x, y - h - 4, w, h), c.h_sizing, c.v_sizing)
            }
        };
        let mut b = button(
            "BlockButtonProfile",
            rect,
            "base/client/ui/button1",
            "Game Mode: Custom",
            GAME_MODE_COMMAND,
        );
        b.name = Some(GAME_MODE_BUTTON.into());
        b.h_sizing = h_sizing;
        b.v_sizing = v_sizing;
        self.view.add(parent, b);
    }
    /// Show the chosen game mode: its name on the button. When it plays on
    /// one map, every other row of the list is greyed out - the mode's own
    /// stays pickable (SpeedKart loads its tracks onto it as saves). The
    /// Add-Ons tab stays open while a mode is chosen: the mode runs the
    /// Add-Ons it names (shown on and locked there), and any others can still
    /// be turned on alongside it.
    fn show_game_mode(&mut self, core: &Core) {
        let mode = super::modes::chosen(core);
        self.shown_mode = Some(mode.map(|m| m.id.clone()));
        let label = format!("Game Mode: {}", mode.map_or("Custom", |m| m.name.as_str()));
        self.set(GAME_MODE_BUTTON, &label);
        let fixed = mode.and_then(|m| m.map.clone());
        if let Some(n) = self.view.id("SM_missionList") {
            match fixed.as_deref() {
                Some(fixed_id) => {
                    // Keep the list open: grey out every row but this one.
                    self.view.set_disabled_items(
                        n,
                        self.map_ids
                            .iter()
                            .enumerate()
                            .filter(|(_, id)| *id != fixed_id)
                            .map(|(i, _)| i as i64),
                    );
                    if let Some(i) = self.map_ids.iter().position(|id| id == fixed_id) {
                        self.view.select(n, Some(i as i64));
                    }
                }
                None => self.view.set_disabled_items(n, std::iter::empty()),
            }
        }
    }

    fn colorset_button(&mut self) {
        let Some(start) = self.view.by_command("SM_StartMission();") else {
            return;
        };
        let parent = self.view.node(start).parent.unwrap_or(self.view.root);
        let anchor = self
            .view
            .by_command("canvas.pushDialog(AddOnsGui);")
            .filter(|&n| self.view.node(n).parent == Some(parent))
            .unwrap_or(start);
        let control = &self.view.node(anchor).ctrl;
        let y = control.position[1] - 28;
        let (h_sizing, v_sizing) = (control.h_sizing, control.v_sizing);
        let mut button = control.clone();
        button.children.clear();
        button.position = [20, y];
        button.extent = [100, 22];
        button.variable = None;
        button.accelerator = None;
        button.name = Some(COLORSET_BUTTON.into());
        button.text = Some("Colorsets...".into());
        button.command = Some(COLORSET_COMMAND.into());
        button.h_sizing = h_sizing;
        button.v_sizing = v_sizing;
        self.view.add(parent, button);
        let mut summary = text("GuiTextProfile", Rect::new(130, y + 2, 348, 18), "");
        summary.name = Some(COLORSET_SUMMARY.into());
        summary.h_sizing = h_sizing;
        summary.v_sizing = v_sizing;
        self.view.add(parent, summary);
    }

    fn colorset_available(&self, core: &Core) -> bool {
        let selected = core.prefs.str_or(HOST_COLORSET_PREF, "");
        core.host_colorsets
            .iter()
            .any(|choice| choice.id == selected)
    }

    fn show_colorsets(&mut self, core: &Core) {
        let selected = core.prefs.str_or(HOST_COLORSET_PREF, "");
        self.shown_colorset = Some(selected.into());
        self.set(
            COLORSET_SUMMARY,
            &super::host_colorsets::label(core, selected),
        );
        if let Some(button) = self.view.id(COLORSET_BUTTON) {
            self.view.set_active(button, self.request.is_none());
        }
    }
    /// startMissionGui::ClickSinglePlayer/ClickLAN/ClickInternet: single
    /// player greys the server options out and plays alone.
    fn server_type(&mut self, core: &Core, lan: bool) {
        self.visible("SM_OptionsBlocker", !lan);
        if let Some(n) = self.view.id("SM_PlayerCountMenu") {
            let players = if lan {
                core.prefs.i64_or(MAX_PLAYERS, 8).clamp(1, 32)
            } else {
                1
            };
            self.view.select(n, Some(players));
        }
    }
    fn refresh(&mut self, core: &Core) {
        if self.id == ScreenId::EscapeMenu {
            self.reflow_escape_workshop(core.in_game() && core.is_admin());
        }
        match self.id {
            ScreenId::MainMenu => {
                self.visible("MM_BG", core.menu_background.is_none());
                self.set("MM_Version", &main_menu_version(core));
            }
            ScreenId::StartMission => {
                let selected = self
                    .selected("SM_missionList")
                    .and_then(|i| self.map_ids.get(i))
                    .cloned();
                let mut maps: Vec<_> = core.maps.iter().collect();
                maps.sort_by_key(|m| m.name.to_ascii_lowercase());
                self.map_ids = maps.iter().map(|m| m.id.clone()).collect();
                if let Some(n) = self.view.id("SM_missionList") {
                    self.view.state(n).items = maps
                        .iter()
                        .enumerate()
                        .map(|(i, m)| (m.name.clone(), i as i64))
                        .collect();
                    let i = selected
                        .and_then(|id| self.map_ids.iter().position(|x| *x == id))
                        .or_else(|| (!maps.is_empty()).then_some(0));
                    self.view.select(n, i.map(|i| i as i64));
                }
                self.show_game_mode(core);
                self.show_colorsets(core);
                self.map_preview(core);
                if let Some(n) = self.view.by_command("SM_StartMission();") {
                    self.view.set_active(
                        n,
                        !maps.is_empty() && self.request.is_none() && self.colorset_available(core),
                    );
                }
            }
            ScreenId::JoinServer => {
                let selected = self
                    .selected("JS_serverList")
                    .and_then(|i| self.server_addresses.get(i))
                    .cloned();
                let mut servers: Vec<&ServerInfo> = core.servers.iter().collect();
                if let Some((col, asc)) = self.server_sort {
                    servers.sort_by(|a, b| {
                        let order = match (server_sort_key(a, col), server_sort_key(b, col)) {
                            (SortKey::Number(x), SortKey::Number(y)) => x.cmp(&y),
                            (SortKey::Text(x), SortKey::Text(y)) => x.cmp(&y),
                            _ => std::cmp::Ordering::Equal,
                        };
                        if asc { order } else { order.reverse() }
                    });
                }
                self.server_addresses = servers.iter().map(|s| s.address.clone()).collect();
                if let Some(n) = self.view.id("JS_serverList") {
                    self.view.state(n).items = servers
                        .iter()
                        .enumerate()
                        .map(|(i, s)| {
                            (
                                format!(
                                    "{}\t{}\t{}{}\t{}\t{}\t/\t{}\t{}\t{}",
                                    if s.password { "Yes" } else { "" },
                                    if s.dedicated { "Yes" } else { "" },
                                    if s.favorite { "* " } else { "" },
                                    s.name,
                                    s.ping_ms.map(|p| p.to_string()).unwrap_or_default(),
                                    s.players,
                                    s.max_players,
                                    s.bricks,
                                    s.map
                                ),
                                i as i64,
                            )
                        })
                        .collect();
                    self.view.select(
                        n,
                        selected
                            .and_then(|s| self.server_addresses.iter().position(|x| *x == s))
                            .map(|i| i as i64),
                    );
                }
                let selected = self.selected("JS_serverList").and_then(|i| servers.get(i));
                if let Some(n) = self.view.by_command("JoinServerGui.queryWebMaster();") {
                    self.view.set_text(
                        n,
                        if selected.is_some_and(|s| s.favorite) {
                            "Unfavorite"
                        } else {
                            "Favorite"
                        },
                    );
                }
                self.visible("JS_queryStatus", core.lan_querying);
                self.set(
                    "JS_statusText",
                    if core.lan_querying {
                        "Looking for games..."
                    } else {
                        ""
                    },
                );
            }
            ScreenId::Connecting => {
                if let ConnectionState::Connecting { text } = &core.conn {
                    self.set("Connecting_Text", text);
                }
            }
            ScreenId::Loading => {
                if let ConnectionState::Loading {
                    map,
                    preview,
                    status,
                    progress,
                } = &core.conn
                {
                    // Players see the map's name, not its content id.
                    let info = core.maps.iter().find(|m| m.id == *map || m.name == *map);
                    self.set(
                        "LOAD_MapName",
                        info.map_or(map.as_str(), |m| m.name.as_str()),
                    );
                    self.icon("LOAD_MapPicture", preview);
                    self.set(
                        "LOAD_MapDescription",
                        info.map_or("", |m| m.description.as_str()),
                    );
                    self.set("LoadingProgressTxt", status);
                    if let Some(n) = self.view.id("LoadingProgress") {
                        self.view.set_num(
                            n,
                            if progress.is_finite() {
                                progress.clamped(0.0, 1.0)
                            } else {
                                0.0
                            },
                        );
                    }
                }
            }
            _ => {}
        }
    }
    fn reflow_escape_workshop(&mut self, visible: bool) {
        let Some(window) = self
            .view
            .walk()
            .find(|&n| self.view.node(n).ctrl.class == "GuiWindowCtrl")
        else {
            return;
        };
        let desired = if visible { 26 } else { 0 };
        let delta = desired - self.escape_workshop_layout_delta;
        if delta == 0 {
            return;
        }
        for &child in &self.view.node(window).children.clone() {
            let control = &mut self.view.nodes[child].ctrl;
            if control
                .name
                .as_deref()
                .is_some_and(|name| name.starts_with("EM_") && name != "EM_RuleWorkshop")
                && control.position[1] >= 93
            {
                control.position[1] += delta;
            }
        }
        self.view.nodes[window].ctrl.extent[1] += delta;
        self.escape_workshop_layout_delta = desired;
    }
    fn map_preview(&mut self, core: &Core) {
        let map = self
            .selected("SM_missionList")
            .and_then(|i| self.map_ids.get(i))
            .and_then(|id| core.maps.iter().find(|m| m.id == *id));
        self.set("SM_MapName", map.map_or("", |m| m.name.as_str()));
        self.set(
            "SM_MapDescription",
            map.map_or("", |m| m.description.as_str()),
        );
        self.icon(
            "SM_MapPreview",
            &map.map_or(IconRef::None, |m| m.preview.clone()),
        );
    }
    fn cancel(&mut self, core: &mut Core) {
        match self.id {
            ScreenId::Loading | ScreenId::Connecting => {
                core.request(UiAction::CancelConnect);
            }
            ScreenId::MainMenu | ScreenId::Play => return,
            _ if self.request.is_some() => {
                core.request(UiAction::CancelConnect);
            }
            _ => {}
        }
        core.pop(self.id);
    }
    fn submit_chat(&mut self, core: &mut Core, ch: ChatChannel) {
        core.chat.remember_sent(&self.edit("NMH_Type"));
        match chat_send(ch, &self.edit("NMH_Type")) {
            ChatSend::Close => core.pop(self.id),
            ChatSend::Send(a) => {
                core.request(a);
                core.pop(self.id);
            }
            ChatSend::Blocked { title, text } => core.message_ok(&title, &text),
        }
    }
    fn host(&mut self, core: &mut Core) {
        if self.request.is_some() {
            return;
        }
        if !self.colorset_available(core) {
            core.message_ok(
                "Color set unavailable",
                "Choose an installed color set before starting the game.",
            );
            return;
        }
        let Some(id) = self
            .selected("SM_missionList")
            .and_then(|i| self.map_ids.get(i))
            .cloned()
        else {
            return;
        };
        if !core.maps.iter().any(|m| m.id == id) {
            return;
        }
        let pref = |key: &str| {
            self.view
                .walk()
                .find(|&n| {
                    self.view
                        .node(n)
                        .ctrl
                        .variable
                        .as_deref()
                        .is_some_and(|v| v.eq_ignore_ascii_case(key))
                })
                .map(|n| self.view.edit_text(n))
                .unwrap_or_default()
        };
        let mode = if self.checked("SM_OptInternet") {
            ServerMode::Internet
        } else if self.checked("SM_OptLAN") {
            ServerMode::Lan
        } else {
            ServerMode::SinglePlayer
        };
        let max_players = self
            .selected("SM_PlayerCountMenu")
            .unwrap_or(1)
            .clamp(1, 32) as u32;
        core.prefs.set(
            SERVER_TYPE,
            match mode {
                ServerMode::SinglePlayer => "SinglePlayer",
                ServerMode::Lan => "LAN",
                ServerMode::Internet => "Internet",
            },
        );
        if mode != ServerMode::SinglePlayer {
            core.prefs.set(MAX_PLAYERS, max_players.to_string());
        }
        core.save_settings();
        let game_mode = super::modes::chosen(core).cloned();
        let map = game_mode.as_ref().and_then(|m| m.map.clone()).unwrap_or(id);
        let action = UiAction::HostGame {
            map,
            mode,
            game_mode: game_mode.map(|m| m.id),
            max_players,
            server_name: self.edit("TxtServerName"),
            password: String::new(),
            admin_password: pref("$Pref::Server::AdminPassword"),
            super_admin_password: pref("$Pref::Server::SuperAdminPassword"),
        };
        self.request = Some(core.request_pending(action, Pending::Other));
        self.refresh(core);
    }
    fn join(&mut self, core: &mut Core) {
        if self.request.is_some() {
            return;
        }
        let (address, password) = if self.id == ScreenId::ManualJoin {
            (self.edit("MJ_txtIP").trim().to_string(), String::new())
        } else {
            let Some(address) = self
                .selected("JS_serverList")
                .and_then(|i| self.server_addresses.get(i))
                .cloned()
            else {
                return;
            };
            // Passworded entries use the same direct-IP dialog, already filled.
            if core
                .servers
                .iter()
                .any(|s| s.address == address && s.password)
            {
                core.prefs.set("$pref::Join::Address", &address);
                core.push(ScreenId::ManualJoin);
                return;
            }
            (address, String::new())
        };
        if address.is_empty() {
            core.message_ok("Connect to IP", "Enter a server address.");
            return;
        }
        if self.id == ScreenId::ManualJoin {
            // v20 remembers the last typed address for next time.
            core.prefs.set("$pref::Join::Address", &address);
            core.save_settings();
        }
        self.request =
            Some(core.request_pending(UiAction::JoinServer { address, password }, Pending::Other));
    }
}

impl Screen for NativeScreen {
    fn id(&self) -> ScreenId {
        self.id
    }
    fn view(&self) -> &View {
        &self.view
    }
    fn view_mut(&mut self) -> &mut View {
        &mut self.view
    }
    fn cursor(&self) -> bool {
        !matches!(self.id, ScreenId::Play | ScreenId::MessageInput(_))
    }
    fn modal(&self) -> bool {
        self.id != ScreenId::Play
    }
    fn blocks_accelerators(&self) -> bool {
        true
    }
    fn captures_keyboard(&self) -> bool {
        self.id != ScreenId::Play
    }
    fn on_wake(&mut self, core: &mut Core) {
        if self.id == ScreenId::StartMission {
            core.request(UiAction::RefreshHostColorsets);
        }
        // Back at the main menu from a first-run Tutorial: the name question.
        if self.id == ScreenId::MainMenu
            && core.prefs.str_or(crate::ui::NAME_PROMPT, "") == "after_tutorial"
        {
            core.name_prompt();
        }
        // LAN games and saved servers are listed as soon as the list opens.
        if self.id == ScreenId::JoinServer && !core.lan_querying {
            core.request(UiAction::QueryLan);
        }
        if self.id == ScreenId::ManualJoin {
            self.set("MJ_txtIP", core.prefs.str_or("$pref::Join::Address", ""));
        }
    }
    fn on_sleep(&mut self, core: &mut Core) {
        if matches!(self.id, ScreenId::MessageInput(_)) {
            core.request(UiAction::StopTyping);
        }
        if let Some(id) = self.request.take() {
            core.pending.remove(&id);
        }
    }
    fn on_update(&mut self, core: &mut Core) {
        self.refresh(core);
    }
    fn draw(&self, pack: &Pack, dl: &mut DrawList, core: &Core) {
        if self.id == ScreenId::MainMenu
            && let Some(background) = &core.menu_background
        {
            let (w, h) = (core.logical.0 as f32, core.logical.1 as f32);
            let mut photo = |picture: PanelPicture, alpha: u8| {
                let (pw, ph) = (picture.size[0] as f32, picture.size[1] as f32);
                if pw <= 0.0 || ph <= 0.0 {
                    return;
                }
                let [x, y, sw, sh] = crate::view::cover_src((pw, ph), (w, h));
                dl.image(
                    crate::pack::TexKey::External(picture.key),
                    [x / pw, y / ph, sw / pw, sh / ph],
                    [0.0, 0.0, w, h],
                    [255, 255, 255, alpha],
                    crate::draw::Filter::Linear,
                );
            };
            photo(background.current, 255);
            if let Some(next) = background.next {
                photo(
                    next,
                    (background.blend.clamped(0.0, 1.0) * 255.0).round() as u8,
                );
            }
        }
        self.view.draw(pack, dl);
    }
    fn tick(&mut self, _dt_ms: u64, core: &mut Core) {
        // The Game Mode dialog stores its choice; show it once it closes.
        if self.id == ScreenId::StartMission
            && (self.shown_mode.as_ref() != Some(&super::modes::chosen(core).map(|m| m.id.clone()))
                || self.shown_colorset.as_deref()
                    != Some(core.prefs.str_or(HOST_COLORSET_PREF, "")))
        {
            self.refresh(core);
        }
        // The box follows the chat as lines arrive and fade.
        if matches!(self.id, ScreenId::MessageInput(_)) {
            self.place_chat_box(core);
        }
    }
    fn on_result(
        &mut self,
        id: RequestId,
        _kind: Option<&Pending>,
        result: &Result<(), String>,
        core: &mut Core,
    ) -> bool {
        if self.request != Some(id) {
            return false;
        }
        self.request = None;
        if let Err(reason) = result {
            core.message_ok("Request Rejected", reason);
        }
        self.refresh(core);
        true
    }
    fn on_key(&mut self, key: Key, _mods: Modifiers, core: &mut Core) -> bool {
        if key == Key::Escape {
            self.cancel(core);
            return self.id != ScreenId::Play;
        }
        // Press Up to Repeat Chat: Up and Down walk the lines sent before.
        if matches!(self.id, ScreenId::MessageInput(_))
            && matches!(key, Key::Up | Key::Down)
            && core.prefs.bool_or("$pref::Chat::ChatRepeat", false)
        {
            let sent = &core.chat.sent;
            let at = match (key, self.history) {
                (Key::Up, None) => sent.len().checked_sub(1),
                (Key::Up, Some(i)) => Some(i.saturating_sub(1)),
                (_, Some(i)) if i + 1 < sent.len() => Some(i + 1),
                _ => None,
            };
            self.history = at;
            let text = at.and_then(|i| sent.get(i)).cloned().unwrap_or_default();
            if let Some(n) = self.view.id("NMH_Type") {
                self.view.set_text(n, text);
            }
            return true;
        }
        if matches!(key, Key::Return | Key::NumpadEnter) {
            if let ScreenId::MessageInput(ch) = self.id {
                self.submit_chat(core, ch);
                return true;
            }
            if self.id == ScreenId::ManualJoin {
                self.join(core);
                return true;
            }
        }
        false
    }
    fn on_event(&mut self, ev: &ViewEvent, core: &mut Core) {
        if ev.kind == EventKind::Close {
            self.cancel(core);
            return;
        }
        if ev.kind == EventKind::Changed {
            // A text box bound to a preference writes it as it is typed in,
            // as Torque's `variable` does: Start Game remembers the server
            // name and passwords for next time.
            let node = self.view.node(ev.node);
            if node.ctrl.class == "GuiTextEditCtrl"
                && let Some(var) = node.ctrl.variable.clone()
            {
                core.prefs.set(&var, self.view.edit_text(ev.node));
            }
            match self.view.node(ev.node).ctrl.name.as_deref() {
                Some("SM_missionList") => self.map_preview(core),
                Some("JS_serverList") => self.refresh(core),
                // NMH_Type::type: the first typed character, unless it starts
                // a slash command, shows this player as talking.
                Some("NMH_Type") => {
                    let text = self.edit("NMH_Type");
                    if text.chars().count() == 1 && text != "/" {
                        core.request(UiAction::StartTyping);
                    }
                }
                _ => {}
            }
            return;
        }
        if !matches!(
            ev.kind,
            EventKind::Click | EventKind::Submit | EventKind::DoubleClick
        ) {
            return;
        }
        // Picking a server relabels the Favorite button.
        if self.view.node(ev.node).ctrl.name.as_deref() == Some("JS_serverList") {
            self.refresh(core);
        }
        let command = command_of(&self.view, ev.node).to_ascii_lowercase();
        // Exact allowlist only: never evaluate script or infer arbitrary actions.
        match command.as_str() {
            "quit();" if core.unsaved_changes => core.confirm_unsaved(Callback::Quit),
            "quit();" => {
                core.request(UiAction::Quit);
            }
            "quitgame();" if core.unsaved_changes => core.confirm_unsaved(Callback::Quit),
            "quitgame();" => {
                core.message_yes_no("Quit", "Quit Blockland ReImagined?", Callback::Quit)
            }
            "ruleworkshop" => core.push(ScreenId::RuleWorkshop),
            "canvas.pushdialog(startmissiongui);" => core.push(ScreenId::StartMission),
            "canvas.pushdialog(joinservergui);" => core.push(ScreenId::JoinServer),
            "canvas.pushdialog(optionsdlg);" => core.push(ScreenId::Options),
            // v20 Start Game's Add-Ons tab opens the same Add-Ons screen.
            "canvas.pushdialog(addonsgui);" | "canvas.pushdialog(addonsgui)" => {
                core.push(ScreenId::AddOns)
            }
            "canvas.pushdialog(avatargui);" => core.push(ScreenId::Avatar),
            "canvas.pushdialog(aboutdlg);" => core.push(ScreenId::About),
            "canvas.pushdialog(\"manualjoin\");" => core.push(ScreenId::ManualJoin),
            c if c.starts_with("gethelp(") => {
                let page = c.split('"').nth(1).map(str::to_string);
                core.get_help(page);
            }
            "mm_tutorial();" => {
                core.request(UiAction::StartTutorial);
            }
            "sm_startmission();" => self.host(core),
            GAME_MODE_COMMAND => core.push(ScreenId::GameModes),
            COLORSET_COMMAND if self.request.is_none() => core.push(ScreenId::HostColorsets),
            "canvas.pushdialog(serverconfiggui);" => core.push(ScreenId::ServerConfig),
            "canvas.pushdialog(musicfilesgui);" => core.push(ScreenId::MusicFiles),
            "sm_missionlist.select();" => self.map_preview(core),
            "startmissiongui.clicklan();" | "startmissiongui.clickinternet();" => {
                self.server_type(core, true)
            }
            "startmissiongui.clicksingleplayer();" => self.server_type(core, false),
            "defaultcontrolsgui.apply();" => {
                let first_run = core.settings.binds.is_none();
                let mouse = (0..=3)
                    .find(|i| self.checked(&format!("OPT_Mouse{i}")))
                    .unwrap_or(DEFAULT_MOUSE);
                let keyboard = (0..=1)
                    .find(|i| self.checked(&format!("OPT_Keyboard{i}")))
                    .unwrap_or(DEFAULT_KEYBOARD);
                core.settings.mouse_type = mouse;
                core.settings.keyboard_type = keyboard;
                core.binds =
                    BindMap::defaults(&core.pack.data.data, mouse, keyboard, core.platform);
                if !core.options_open {
                    core.save_settings();
                }
                core.pop(self.id);
                if first_run {
                    core.first_run_welcome();
                }
            }
            c if c.starts_with("js_sortlist(") || c.starts_with("js_sortnumlist(") => {
                self.server_sort = next_server_sort(self.server_sort, c);
                self.refresh(core);
            }
            "joinservergui.querylan();" => {
                core.request(UiAction::QueryLan);
            }
            // A double click must not star and unstar at once.
            "joinservergui.querywebmaster();" if ev.kind != EventKind::DoubleClick => {
                if let Some(address) = self
                    .selected("JS_serverList")
                    .and_then(|i| self.server_addresses.get(i))
                    .cloned()
                {
                    core.request(UiAction::ToggleFavorite { address });
                }
            }
            "joinservergui.querywebmaster();" => {}
            "mj_connect();" | "joinservergui.join();" => self.join(core),
            "connectinggui::cancel();" => self.cancel(core),
            "disconnect();" if self.id == ScreenId::Loading => self.cancel(core),
            "escapefromgame();" if core.unsaved_changes => {
                core.confirm_unsaved(Callback::Disconnect)
            }
            "escapefromgame();" => {
                core.message_yes_no("Disconnect", "Leave this game?", Callback::Disconnect)
            }
            "escapemenu::clicksavebricks();" => core.push(ScreenId::SaveBricks),
            "escapemenu::clickloadbricks();" => core.push(ScreenId::LoadBricks),
            "escapemenu::clickadmin();" => {
                core.request(UiAction::OpenAdmin);
            }
            "canvas.pushdialog(newplayerlistgui);canvas.popdialog(escapemenu);" => {
                core.pop(self.id);
                core.push(ScreenId::PlayerList);
            }
            "escapemenu::clickminigames();" => {
                core.pop(self.id);
                core.push(ScreenId::MiniGames);
            }
            "canvas.popdialog(startmissiongui);"
            | "canvas.popdialog(defaultcontrolsgui);"
            | "canvas.popdialog(joinservergui);"
            | "canvas.popdialog(manualjoin);"
            | "canvas.popdialog(aboutdlg);"
            | "canvas.popdialog(newmessagehud);" => self.cancel(core),
            "messagecallback(messageboxokdlg,messageboxokdlg.callback);" => self.cancel(core),
            "" => {}
            _ => core.message_ok("Interface under construction", "This isn't available yet."),
        }
    }
}

pub struct MessageScreen {
    view: View,
    message: MessageBox,
}

/// v20's `MBSetText`: the message box grows to fit its reflowed text, and
/// the buttons (bottom-anchored) move down with the frame's bottom edge.
/// The Yes/No box is authored one line tall.
/// Grow a button about its centre so a longer label than v20's Yes/No
/// ("Trust and join") is not clipped.
fn widen_to_label(view: &mut View, pack: &Pack, button: NodeId) {
    let want = view.pixel_width(pack, button) + 16;
    let c = &mut view.nodes[button].ctrl;
    let grow = want - c.extent[0];
    if grow > 0 {
        c.extent[0] += grow;
        c.position[0] -= grow / 2;
    }
}
fn fit_message(view: &mut View, pack: &Pack, prefix: &str) {
    let (Some(frame), Some(text)) = (
        view.id(&format!("{prefix}Frame")),
        view.id(&format!("{prefix}Text")),
    ) else {
        return;
    };
    let c = &view.node(text).ctrl;
    let want = View::ml_height(pack, &c.style, &view.text_of(text), c.extent[0]);
    let dy = want - c.extent[1];
    if dy <= 0 {
        return;
    }
    view.nodes[text].ctrl.extent[1] += dy;
    for k in view.node(frame).children.clone() {
        if k != text && matches!(view.node(k).ctrl.v_sizing, VSizing::Top) {
            view.nodes[k].ctrl.position[1] += dy;
        }
    }
    view.nodes[frame].ctrl.extent[1] += dy;
    view.nodes[frame].ctrl.position[1] -= dy / 2;
}
impl MessageScreen {
    pub fn new(core: &Core, message: MessageBox) -> Self {
        let mut view = layout_view(
            core,
            if message.yes_no {
                "MessageBoxYesNoDlg"
            } else {
                "MessageBoxOKDlg"
            },
        );
        let prefix = if message.yes_no { "MBYesNo" } else { "MBOK" };
        if let Some(n) = view.id(&format!("{prefix}Frame")) {
            view.set_text(n, &message.title);
        }
        if let Some(n) = view.id(&format!("{prefix}Text")) {
            view.set_text(n, &message.text);
        }
        if let Some([yes, no]) = &message.buttons {
            for n in view.walk().collect::<Vec<_>>() {
                let answer = view
                    .node(n)
                    .ctrl
                    .command
                    .as_deref()
                    .and_then(message_answer);
                if let Some(answer) = answer {
                    view.set_text(n, if answer { yes } else { no });
                    widen_to_label(&mut view, &core.pack, n);
                }
            }
        }
        fit_message(&mut view, &core.pack, prefix);
        Self { view, message }
    }
    fn answer(&self, yes: bool, core: &mut Core) {
        core.pop(ScreenId::MessageBox);
        match if yes {
            &self.message.on_yes
        } else {
            &self.message.on_no
        } {
            Callback::None => {}
            Callback::Quit => {
                core.request(UiAction::Quit);
            }
            Callback::Disconnect => {
                core.request(UiAction::Disconnect);
            }
            Callback::RemapForce { command, input } => {
                core.binds.force_remap(command, *input);
                core.save_settings();
            }
            // optionsDlg.clearAllBinds: only the remappable controls; Options
            // saves them when it closes.
            Callback::ClearBinds => {
                for c in core.edit_remap_commands().to_vec() {
                    core.edit_binds_mut().unbind_command(&c);
                }
            }
            Callback::DefaultProfileBinds => {
                let viewed = core.profiles.viewed.clone();
                core.profiles.reset(&viewed);
            }
            Callback::DefaultBinds => core.push(ScreenId::DefaultControls),
            Callback::OverwriteSave {
                name,
                description,
                events,
                ownership,
            } => {
                core.request_pending(
                    UiAction::SaveBricks {
                        name: name.clone(),
                        description: description.clone(),
                        events: *events,
                        ownership: *ownership,
                        overwrite: true,
                    },
                    Pending::Save,
                );
            }
            Callback::CloseEvents => core.pop(ScreenId::WrenchEvents),
            Callback::Request(action) => {
                core.request((**action).clone());
            }
            Callback::IgnoreTrust { from } => {
                super::trust::answer(core, *from, crate::api::TrustAnswer::Ignore)
            }
            Callback::AddOn { id, enabled } => {
                core.request(UiAction::SetAddOnEnabled {
                    id: id.clone(),
                    enabled: *enabled,
                });
            }
            Callback::DefaultAddOns => {
                core.request(UiAction::DefaultAddOns);
            }
            Callback::OpenUrl(url) => {
                core.request(UiAction::OpenUrl(url.clone()));
            }
            Callback::Push(screen) => core.push(*screen),
            Callback::NamePrompt => core.name_prompt(),
            Callback::TutorialThenName => {
                core.prefs.set(crate::ui::NAME_PROMPT, "after_tutorial");
                core.save_settings();
                core.request(UiAction::StartTutorial);
            }
            Callback::MiniGame { game, operation } => {
                let valid = match operation {
                    MiniGameOperation::AcceptInvite
                    | MiniGameOperation::RejectInvite
                    | MiniGameOperation::IgnoreInvite => {
                        core.minigames.invitations.iter().any(|i| i.game == *game)
                    }
                    // The Add-On Settings window ends or resets the game it
                    // edits, which may be another player's.
                    MiniGameOperation::Reset | MiniGameOperation::End => {
                        core.minigames.active_game == Some(*game)
                            || core.minigames.can_manage(*game)
                    }
                    _ => core.minigames.active_game == Some(*game),
                };
                if !valid {
                    return;
                }
                let action = match operation {
                    MiniGameOperation::Reset => UiAction::ResetMiniGame { game: *game },
                    MiniGameOperation::End => UiAction::EndMiniGame { game: *game },
                    MiniGameOperation::Leave => UiAction::LeaveMiniGame { game: *game },
                    MiniGameOperation::RejectInvite => UiAction::RejectMiniGameInvite {
                        game: *game,
                        ignore_owner: false,
                    },
                    MiniGameOperation::IgnoreInvite => UiAction::RejectMiniGameInvite {
                        game: *game,
                        ignore_owner: true,
                    },
                    _ => return,
                };
                // CreateMiniGameGui::end closes the editor with the request.
                if *operation == MiniGameOperation::End {
                    core.pop(ScreenId::MiniGameSettings);
                }
                core.minigame_request(*operation, action);
            }
        }
    }
}
impl Screen for MessageScreen {
    fn id(&self) -> ScreenId {
        ScreenId::MessageBox
    }
    fn view(&self) -> &View {
        &self.view
    }
    fn view_mut(&mut self) -> &mut View {
        &mut self.view
    }
    fn blocks_accelerators(&self) -> bool {
        true
    }
    fn captures_keyboard(&self) -> bool {
        true
    }
    fn on_key(&mut self, key: Key, _mods: Modifiers, core: &mut Core) -> bool {
        match key {
            Key::Escape => self.answer(false, core),
            Key::Return | Key::NumpadEnter => self.answer(true, core),
            _ => return false,
        }
        true
    }
    fn on_event(&mut self, ev: &ViewEvent, core: &mut Core) {
        if ev.kind == EventKind::Click {
            let c = command_of(&self.view, ev.node);
            self.answer(message_answer(&c) != Some(false), core);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colorset_fixture() -> crate::ui::Ui {
        let mut ui = crate::ui::Ui::new(
            crate::testing::screens_pack(),
            crate::ui::UiConfig {
                size: (1024, 768),
                scale: Some(1.0),
                platform: crate::binds::Platform::Windows,
            },
            Settings {
                binds: Some(vec![]),
                ..Default::default()
            },
        );
        ui.core.maps = vec![MapInfo {
            id: "slate".into(),
            name: "Slate".into(),
            description: String::new(),
            preview: IconRef::None,
        }];
        ui.core
            .host_colorsets
            .extend([host_colorset("first"), host_colorset("second")]);
        ui
    }

    fn host_colorset(id: &str) -> HostColorset {
        HostColorset {
            id: id.into(),
            name: "A creator's colors".into(),
            divisions: vec![],
        }
    }

    fn choose_colorset(screen: &mut NativeScreen, core: &mut Core, id: &str) {
        let mut chooser = super::super::host_colorsets::HostColorsets::new(core);
        let index = core
            .host_colorsets
            .iter()
            .position(|choice| choice.id == id)
            .unwrap();
        chooser.on_event(
            &ViewEvent {
                node: chooser.view().id(&format!("HC_Choice{index}")).unwrap(),
                kind: EventKind::Changed,
            },
            core,
        );
        chooser.on_event(
            &ViewEvent {
                node: chooser.view().id("HC_Use").unwrap(),
                kind: EventKind::Click,
            },
            core,
        );
        screen.on_update(core);
    }

    #[test]
    fn colorset_choice_persists_without_changing_host_payload_or_raw_fields() {
        let mut ui = colorset_fixture();
        let mut screen = NativeScreen::new(ScreenId::StartMission, &ui.core);
        screen.layout(1024, 768, &mut ui.core);
        for (name, raw) in [
            ("TxtServerName", "My unfinished name "),
            ("TxtServerAdminPasswordCRAP", "private phrase"),
        ] {
            let node = screen.view.id(name).unwrap();
            screen.view.set_text(node, raw);
            screen.on_event(
                &ViewEvent {
                    node,
                    kind: EventKind::Changed,
                },
                &mut ui.core,
            );
        }
        let players = screen.view.id("SM_PlayerCountMenu").unwrap();
        screen.view.select(players, Some(17));
        choose_colorset(&mut screen, &mut ui.core, "second");
        assert_eq!(ui.core.prefs.get(HOST_COLORSET_PREF), Some("second"));
        assert!(
            ui.drain_actions()
                .iter()
                .any(|(_, action)| matches!(action, UiAction::SaveSettings(_)))
        );
        ui.apply(UiUpdate::HostColorsets(vec![
            host_colorset("second"),
            host_colorset("first"),
        ]));
        screen.on_update(&mut ui.core);
        screen.on_wake(&mut ui.core);
        assert_eq!(screen.edit("TxtServerName"), "My unfinished name ");
        assert_eq!(screen.edit("TxtServerAdminPasswordCRAP"), "private phrase");
        assert_eq!(screen.view.selected(players), Some(17));
        assert_eq!(ui.core.prefs.get(HOST_COLORSET_PREF), Some("second"));
        assert!(
            ui.drain_actions()
                .iter()
                .any(|(_, action)| matches!(action, UiAction::RefreshHostColorsets))
        );
        screen.host(&mut ui.core);
        assert!(ui.drain_actions().iter().any(|(_, action)| matches!(action,
            UiAction::HostGame { map, server_name, admin_password, max_players:17, .. }
            if map == "slate" && server_name == "My unfinished name " && admin_password == "private phrase")));
        let reopened = NativeScreen::new(ScreenId::StartMission, &ui.core);
        assert_eq!(
            reopened
                .view
                .node(reopened.view.id(COLORSET_SUMMARY).unwrap())
                .state
                .text
                .as_deref(),
            Some("A creator's colors")
        );
    }

    #[test]
    fn missing_colorset_stays_visible_and_blocks_even_direct_launch_until_replaced() {
        let mut ui = colorset_fixture();
        ui.core.prefs.set(HOST_COLORSET_PREF, "missing-choice");
        let mut screen = NativeScreen::new(ScreenId::StartMission, &ui.core);
        let summary = screen.view.id(COLORSET_SUMMARY).unwrap();
        assert_eq!(
            screen.view.node(summary).state.text.as_deref(),
            Some("Unavailable: missing-choice")
        );
        assert!(
            !screen
                .view
                .node(screen.view.by_command("SM_StartMission();").unwrap())
                .state
                .active
        );
        screen.host(&mut ui.core);
        assert!(
            !ui.drain_actions()
                .iter()
                .any(|(_, action)| matches!(action, UiAction::HostGame { .. }))
        );
        assert_eq!(
            ui.core.prefs.get(HOST_COLORSET_PREF),
            Some("missing-choice")
        );
        ui.core.host_colorsets.clear();
        screen.on_update(&mut ui.core);
        assert_eq!(
            ui.core.prefs.get(HOST_COLORSET_PREF),
            Some("missing-choice")
        );
        ui.core.host_colorsets.push(HostColorset {
            id: String::new(),
            name: "Default".into(),
            divisions: vec![],
        });
        screen.on_update(&mut ui.core);
        choose_colorset(&mut screen, &mut ui.core, "");
        screen.host(&mut ui.core);
        assert!(
            ui.drain_actions()
                .iter()
                .any(|(_, action)| matches!(action, UiAction::HostGame { .. }))
        );
    }

    #[test]
    fn chooser_use_refreshes_start_game_before_save_ack_and_keeps_raw_draft() {
        use crate::input::{InputEvent, MouseButton};
        fn click(ui: &mut crate::ui::Ui, screen: ScreenId, control: &str) {
            let (x, y) = ui.control_center(screen, control).unwrap();
            ui.handle_input(InputEvent::MouseDown {
                button: MouseButton::Left,
                x,
                y,
            });
            ui.handle_input(InputEvent::MouseUp {
                button: MouseButton::Left,
                x,
                y,
            });
        }
        let mut ui = colorset_fixture();
        ui.core.prefs.set(HOST_COLORSET_PREF, "user:removed.txt");
        ui.core.prefs.set(SERVER_TYPE, "LAN");
        ui.core.prefs.set("$Pref::Server::Name", "");
        ui.core.push(ScreenId::StartMission);
        ui.update(0);
        ui.drain_actions(); // Neither a catalog nor a save acknowledgment is delivered.
        click(&mut ui, ScreenId::StartMission, "TxtServerName");
        for c in "A raw unfinished name ".chars() {
            ui.handle_input(InputEvent::Char(c));
        }
        let view = ui.screen(ScreenId::StartMission).unwrap().view();
        let raw = view.edit_text(view.id("TxtServerName").unwrap());
        assert_eq!(raw, "A raw unfinished name ");
        assert!(
            !view
                .node(view.by_command("SM_StartMission();").unwrap())
                .state
                .active
        );
        click(&mut ui, ScreenId::StartMission, COLORSET_BUTTON);
        assert_eq!(ui.top_id(), ScreenId::HostColorsets);
        click(&mut ui, ScreenId::HostColorsets, "HC_Choice1");
        click(&mut ui, ScreenId::HostColorsets, "HC_Use");
        assert_eq!(ui.top_id(), ScreenId::StartMission);
        assert_eq!(ui.core.prefs.get(HOST_COLORSET_PREF), Some("first"));
        ui.update(0);
        let view = ui.screen(ScreenId::StartMission).unwrap().view();
        assert_eq!(
            view.text_of(view.id(COLORSET_SUMMARY).unwrap()),
            "A creator's colors"
        );
        assert!(
            view.node(view.by_command("SM_StartMission();").unwrap())
                .state
                .active
        );
        assert_eq!(view.edit_text(view.id("TxtServerName").unwrap()), raw);
        click(&mut ui, ScreenId::StartMission, "SM_StartMission();");
        assert!(ui.drain_actions().iter().any(
            |(_, a)| matches!(a,UiAction::HostGame { server_name,.. } if server_name == &raw)
        ));
    }

    #[cfg(feature = "gpu")]
    #[test]
    #[ignore = "requires generated v20 UI content; bounded offscreen native capture"]
    fn authored_start_game_colorsets_fit_and_render() -> anyhow::Result<()> {
        let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let pack = crate::testing::content_pack(&bri_package::testing::pack_dir(
            &workspace.join("content"),
            "ui_pack",
        ));
        let out = workspace.join("artifacts/ui-native-host-colorsets");
        std::fs::create_dir_all(&out)?;
        let gpu = crate::gpu::Headless::new()?;
        let mut renderer = crate::gpu::UiRenderer::new(&gpu.device, &gpu.queue);
        for (physical, requested) in [
            ((400, 300), 1),
            ((1024, 768), 1),
            ((1024, 768), 2),
            ((1920, 1080), 1),
            ((1920, 1080), 2),
        ] {
            let mut ui = colorset_fixture();
            ui.core.pack = pack.clone();
            ui.core.host_colorsets[0].divisions = pack
                .data
                .data
                .brick_colorset
                .iter()
                .map(|division| PaintDivision {
                    name: division.name.clone(),
                    colors: division.colors.clone(),
                })
                .collect();
            ui.core.host_colorsets[1].name = "Builder's bright colors".into();
            ui.core.host_colorsets[1].divisions = vec![PaintDivision {
                name: "Example".into(),
                colors: vec![
                    [1.0, 0.0, 0.0, 1.0],
                    [0.0, 1.0, 0.0, 1.0],
                    [0.0, 0.0, 1.0, 0.5],
                ],
            }];
            ui.core.host_colorsets[2].name = "Transparent & pastel".into();
            let mut prefs = ui.core.prefs.clone();
            prefs.set(crate::ui::UI_SCALE, (requested * 100).to_string());
            let scale =
                crate::ui::preferred_scale(&prefs, (physical.0 as u32, physical.1 as u32)).unwrap();
            ui.core.logical = (
                (physical.0 as f32 / scale).floor() as i32,
                (physical.1 as f32 / scale).floor() as i32,
            );
            let canvas = Rect::new(0, 0, ui.core.logical.0, ui.core.logical.1);
            let mut screen = NativeScreen::new(ScreenId::StartMission, &ui.core);
            screen.layout(ui.core.logical.0, ui.core.logical.1, &mut ui.core);
            let button = screen.view.id(COLORSET_BUTTON).unwrap();
            let summary = screen.view.id(COLORSET_SUMMARY).unwrap();
            let window = screen
                .view
                .node(screen.view.node(button).parent.unwrap())
                .rect;
            assert_eq!(canvas.intersect(&window), Some(window));
            for added in [button, summary] {
                let rect = screen.view.node(added).rect;
                assert_eq!(window.intersect(&rect), Some(rect));
                for node in screen.view.walk() {
                    if node == button || node == summary || !screen.view.node(node).state.visible {
                        continue;
                    }
                    if matches!(
                        screen.view.node(node).ctrl.class.as_str(),
                        "GuiTextEditCtrl"
                            | "GuiPopUpMenuCtrl"
                            | "GuiBitmapButtonCtrl"
                            | "GuiButtonCtrl"
                            | "GuiRadioCtrl"
                    ) {
                        assert!(
                            screen.view.node(node).rect.intersect(&rect).is_none(),
                            "colorset control overlaps {:?}",
                            screen.view.node(node).ctrl
                        );
                    }
                }
            }
            for state in ["selected", "choices", "custom", "missing"] {
                let mut chooser = super::super::host_colorsets::HostColorsets::new(&ui.core);
                if state == "custom" {
                    chooser.on_event(
                        &ViewEvent {
                            node: chooser.view().id("HC_Choice1").unwrap(),
                            kind: EventKind::Changed,
                        },
                        &mut ui.core,
                    );
                } else if state == "missing" {
                    ui.core
                        .prefs
                        .set(HOST_COLORSET_PREF, "user:removed-colors.txt");
                    chooser = super::super::host_colorsets::HostColorsets::new(&ui.core);
                    screen.on_update(&mut ui.core);
                }
                let mut draw = DrawList::new(canvas);
                screen.draw(&pack, &mut draw, &ui.core);
                if state != "selected" {
                    let rect = chooser
                        .view()
                        .node(chooser.view().id("HC_Window").unwrap())
                        .rect;
                    assert_eq!(canvas.intersect(&rect), Some(rect));
                    for name in ["HC_List", "HC_Preview", "HC_Folder", "HC_Cancel", "HC_Use"] {
                        let action = chooser.view().node(chooser.view().id(name).unwrap()).rect;
                        assert_eq!(rect.intersect(&action), Some(action));
                    }
                    chooser.draw(&pack, &mut draw, &ui.core);
                }
                let pixels = gpu.render_rgba(
                    &mut renderer,
                    &pack,
                    &draw,
                    (physical.0 as u32, physical.1 as u32),
                    scale,
                    [0.15, 0.15, 0.18, 1.0],
                )?;
                assert!(renderer.missing_textures().next().is_none());
                image::save_buffer(
                    out.join(format!(
                        "StartGame-{state}-{}x{}-{requested}x.png",
                        physical.0, physical.1
                    )),
                    &pixels,
                    physical.0 as u32,
                    physical.1 as u32,
                    image::ColorType::Rgba8,
                )?;
            }
        }
        Ok(())
    }

    #[test]
    fn escape_workshop_row_has_native_gaps_and_window_fits_canvas() {
        use crate::api::Settings;
        use crate::binds::Platform;
        use crate::schema::UiPack;
        use crate::ui::{Ui, UiConfig};

        let button_at = |name: &str, y: i32| {
            let mut c = button(
                "BlockButtonProfile",
                Rect::new(7, y, 207, 36),
                "base/client/ui/button1",
                name,
                "",
            );
            c.name = Some(format!("EM_{name}"));
            c
        };
        let mut window = ctrl(
            "GuiWindowCtrl",
            "GuiWindowProfile",
            Rect::new(209, 29, 221, 421),
        );
        window.h_sizing = crate::schema::HSizing::Center;
        window.v_sizing = crate::schema::VSizing::Center;
        window.children = [
            button_at("Options", 33),
            button_at("PlayerList", 93),
            button_at("MiniGames", 133),
            button_at("AdminMenu", 173),
            button_at("SaveBricks", 233),
            button_at("LoadBricks", 273),
            button_at("Disconnect", 333),
            button_at("Quit", 373),
        ]
        .into();
        let mut root = ctrl("GuiControl", "GuiDefaultProfile", Rect::new(0, 0, 640, 480));
        root.children.push(window);
        let mut data = UiPack::default();
        data.layouts.insert("escapeMenu".into(), root);
        let mut ui = Ui::new(
            crate::testing::pack(data),
            UiConfig {
                size: (640, 480),
                scale: Some(1.0),
                platform: Platform::Windows,
            },
            Settings {
                binds: Some(vec![]),
                ..Default::default()
            },
        );
        let mut screen = NativeScreen::new(ScreenId::EscapeMenu, &ui.core);
        screen.layout(640, 480, &mut ui.core);

        let rect = |screen: &NativeScreen, name: &str| {
            let id = screen.view.id(name).unwrap();
            screen.view.node(id).rect
        };
        screen.reflow_escape_workshop(false);
        screen.layout(640, 480, &mut ui.core);
        let native_players = rect(&screen, "EM_PlayerList");
        let window = screen
            .view
            .walk()
            .find(|&n| screen.view.node(n).ctrl.class == "GuiWindowCtrl")
            .unwrap();
        let native_window = screen.view.node(window).rect;
        assert_eq!(native_players.y, 122);
        assert_eq!(native_window.h, 421);

        screen.reflow_escape_workshop(true);
        screen.layout(640, 480, &mut ui.core);
        let options = rect(&screen, "EM_Options");
        let workshop = rect(&screen, "EM_RuleWorkshop");
        let players = rect(&screen, "EM_PlayerList");
        let window_rect = screen.view.node(window).rect;
        let quit = rect(&screen, "EM_Quit");
        assert_eq!(workshop.h, 38);
        assert_eq!(workshop.y - options.bottom(), 6);
        assert_eq!(players.y - workshop.bottom(), 6);
        assert_eq!(window_rect.h, 447);
        assert!(window_rect.bottom() <= 480);
        assert_eq!(window_rect.bottom() - quit.bottom(), 12);
    }

    #[test]
    fn join_server_headers_sort_like_js_sort_list() {
        // Players defaults to descending; the same header flips it.
        let players = next_server_sort(None, "js_sortnumlist(4, 1);");
        assert_eq!(players, Some((4, false)));
        assert_eq!(
            next_server_sort(players, "js_sortnumlist(4, 1);"),
            Some((4, true))
        );
        assert_eq!(
            next_server_sort(players, "js_sortlist(10);"),
            Some((10, true))
        );
        let server = |name: &str, ping: Option<u32>| ServerInfo {
            address: name.into(),
            name: name.into(),
            password: false,
            dedicated: false,
            ping_ms: ping,
            players: 0,
            max_players: 8,
            bricks: 0,
            map: String::new(),
            favorite: false,
        };
        let (a, b) = (server("b", Some(30)), server("A", None));
        assert!(matches!(
            (server_sort_key(&a, 10), server_sort_key(&b, 10)),
            (SortKey::Text(x), SortKey::Text(y)) if x > y
        ));
        // A server that never answered sorts after every ping.
        assert!(matches!(
            (server_sort_key(&a, 3), server_sort_key(&b, 3)),
            (SortKey::Number(x), SortKey::Number(y)) if x < y
        ));
    }
}
