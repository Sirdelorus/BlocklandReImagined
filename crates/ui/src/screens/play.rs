//! Native runtime-built inventory HUD. Geometry/art follow createInvHud,
//! createPaintHud and createToolHud in the recovered v20 client scripts.
use super::*;
use crate::api::{ConnectionState, IconRef, PlantError};
use crate::geom::WHITE;
use crate::models::hud::{FX_ART, ScrollMode};
use bri_console::Clamp;

pub const SMALL_PLANT_ERRORS: &str = "$pref::Video::useSmallPlantErrors";

pub struct Play {
    view: View,
    center_print_min_height: i32,
}
impl Play {
    pub fn new(core: &Core) -> Self {
        let mut view = layout_view(core, "PlayGui");
        // These authored controls are old loading/inventory placeholders replaced
        // by script at runtime; the native HUD builds its own current controls.
        for name in ["HUD_Ghosting", "HudInvBox", "HUD_PaintNameBG"] {
            if let Some(n) = view.id(name) {
                view.set_visible(n, false);
            }
        }
        // Torque's ML text grows with its content; let multi-line prints use
        // their dialog's full height.
        for (dialog, text) in [
            ("centerPrintDlg", "CenterPrintText"),
            ("bottomPrintDlg", "BottomPrintText"),
        ] {
            if let (Some(d), Some(t)) = (view.id(dialog), view.id(text)) {
                let h = view.node(d).ctrl.extent[1] - view.node(t).ctrl.position[1];
                view.nodes[t].ctrl.extent[1] = h;
            }
        }
        let center_print_min_height = view
            .id("centerPrintDlg")
            .map_or(0, |n| view.node(n).ctrl.extent[1]);
        Self {
            view,
            center_print_min_height,
        }
    }
}
/// `newChatText`'s authored position in NewChatHud.
const CHAT_TOP_LEFT: (i32, i32) = (2, 20);
fn chat_profile(core: &Core) -> String {
    format!(
        "BlockChatTextSize{}Profile",
        super::options::chat_size(&core.prefs)
    )
}
fn chat_text(core: &Core) -> String {
    // `NewChatSO::addLine` wraps every line in `<spush>`/`<spop>` so one
    // line's styles never leak into the next (c:14972-14982). Uncoloured
    // text is BlockChatTextProfile's base colour, `fontColors[0]` = 255 0 64
    // (see `pack::alias_font_colors`).
    // A HUD layout claiming the chat region hides its passing lines; they
    // come back while typing or paging up.
    if core.hud_claimed(bri_content::hud::Region::Chat)
        && !core.chat_input_open
        && !core.chat.scrolled_up()
    {
        return String::new();
    }
    core.chat
        .visible(core.time_ms)
        .iter()
        .map(|l| format!("<spush>{}<spop>", l.text))
        .collect::<Vec<_>>()
        .join("\n")
}
/// `newChatText` spans the screen width and, like Torque's ML text, grows
/// to the height of its reflowed lines.
fn chat_rect(core: &Core, chat: &str) -> Rect {
    let (x, mut y) = CHAT_TOP_LEFT;
    y += voice_list_height(core);
    if core.loading_chat && core.loading_voice_conversation.is_some() {
        y += 18;
    }
    let w = (core.logical.0 - x).max(1);
    let h = View::ml_height(&core.pack, &chat_profile(core), chat, w);
    Rect::new(x, y, w, h)
}
/// `NewChatSO::displayLatest`/`update` and `toggleCursor` (c:5370-5392,
/// c:14906-14968, c:15121-15170): the tip shows while a shown chat line has
/// a link, except in single player, or while the cursor is toggled on, and
/// only with `$pref::HUD::showToolTips` and a positive chat line time.
pub fn mouse_tip(core: &Core) -> bool {
    if !core.prefs.bool_or("$pref::HUD::showToolTips", true)
        || core.prefs.i64_or("$Pref::Chat::LineTime", 6500) <= 0
    {
        return false;
    }
    let single = matches!(
        core.conn,
        ConnectionState::InGame {
            single_player: true,
            ..
        }
    );
    let links = !single && chat_text(core).contains("<a:");
    links || core.cursor_forced
}
/// The chat link under a logical point, for a click while the cursor is
/// toggled on (`ToggleCursor`, M).
pub fn chat_link_at(core: &Core, x: i32, y: i32) -> Option<String> {
    let chat = chat_text(core);
    let rect = chat_rect(core, &chat);
    View::ml_link_at(&core.pack, &chat_profile(core), &chat, rect, (x, y))
}
/// Bottom of the chat text, where `newMessageHud::updatePosition` puts the
/// typing box.
/// Where the mouse tip goes, when it shows. MouseToolTip (g:2083, 336x18
/// at x 2, BlockChatTextProfile) sits one tip height below the chat text.
/// v20 left it there while typing, where the input box (its font's height
/// plus 4) overlaps it at larger chat sizes; it goes under the box instead.
pub fn mouse_tip_rect(core: &Core) -> Option<Rect> {
    if !mouse_tip(core) {
        return None;
    }
    let gap = if core.chat_input_open {
        chat_box_height(core).max(18)
    } else {
        18
    };
    Some(Rect::new(2, chat_bottom(core) + gap, 336, 18))
}
/// newMessageHud's box height: its text field's font plus 4, as
/// `place_chat_box` sizes it.
pub fn chat_box_height(core: &Core) -> i32 {
    let size = super::options::chat_size(&core.prefs);
    View::profile_line_height(&core.pack, &format!("HUDChatTextEditSize{size}Profile")) + 4
}
pub fn chat_bottom(core: &Core) -> i32 {
    chat_rect(core, &chat_text(core)).bottom()
}
fn named_text(v: &mut View, style: &str, rect: Rect, label: &str) {
    v.add(v.root, text(style, rect, label));
}
fn art(v: &mut View, rect: Rect, name: &str, tint: Rgba) {
    let n = v.add(v.root, bitmap("HUDBitmapProfile", rect, name));
    v.state(n).tint = Some(tint);
}
fn icon(v: &mut View, rect: Rect, image: &IconRef, tint: Rgba) {
    match image {
        IconRef::Pack(id) => art(v, rect, id, tint),
        IconRef::External(id) => {
            let n = v.add(v.root, ctrl("GuiBitmapCtrl", "HUDBitmapProfile", rect));
            v.state(n).external_texture = Some(*id);
            v.state(n).tint = Some(tint);
        }
        IconRef::None => art(v, rect, "base/client/ui/brickicons/unknown", tint),
    }
}
fn fill(v: &mut View, rect: Rect, color: Rgba) {
    v.add(v.root, swatch(rect, color));
}
fn title_bar(v: &mut View, r: Rect, label: &str) {
    art(
        v,
        Rect::new(r.x, r.y, 10, 18),
        "base/client/ui/bluehudleftcorner",
        WHITE,
    );
    art(
        v,
        Rect::new(r.right() - 10, r.y, 10, 18),
        "base/client/ui/bluehudrightcorner",
        WHITE,
    );
    fill(v, Rect::new(r.x + 10, r.y, r.w - 20, 18), [0, 0, 128, 128]);
    named_text(v, "HUDBrickNameProfile", r, label);
}
fn markup(v: &mut View, r: Rect, label: &str, style: &str) -> NodeId {
    let mut c = text(style, r, label);
    c.class = "GuiMLTextCtrl".into();
    v.add(v.root, c)
}

/// Rebuilt in a bounded temporary view: no detached controls accumulate as
/// inventory, paint or chat changes. The authored PlayGui remains persistent.
/// `PlayGui_ShapeNameHud`: names centered above each anchor in the HUD's
/// `BlockChatTextProfile` font. `GuiShapeNameHud::drawName`
/// (blocklandv20.exe 0x527630) ignores the control's `textColor`: it draws
/// the name eight times one pixel around in [`name_outline`], then once in
/// the shape's name colour, all at the distance fade.
fn name_tags(pack: &Pack, dl: &mut DrawList, core: &Core) {
    let Some(font) = pack
        .data
        .styles
        .get("BlockChatTextProfile")
        .and_then(|s| s.font.as_deref())
        .and_then(|f| crate::text::Font::get(pack, f))
    else {
        return;
    };
    for tag in &core.name_tags {
        let alpha = (tag.opacity.clamped(0.0, 1.0) * 255.0) as u8;
        if alpha == 0 {
            continue;
        }
        let x = (tag.x - font.width(&tag.text) as f32 / 2.0).round();
        let y = (tag.y - font.line_height() as f32).round();
        // A talking player's name is bold: a second pass one pixel over,
        // the bitmap font having no weight of its own.
        let passes: &[f32] = if tag.bold { &[x, x + 1.0] } else { &[x] };
        for &px in passes {
            let [r, g, b] = crate::api::name_outline(tag.color);
            for dx in [-1.0, 0.0, 1.0].into_iter().filter(|_| tag.outline) {
                for dy in [-1.0, 0.0, 1.0] {
                    if dx != 0.0 || dy != 0.0 {
                        font.draw(dl, px + dx, y + dy, &tag.text, [r, g, b, alpha], &[]);
                    }
                }
            }
            let [r, g, b] = tag.color;
            font.draw(dl, px, y, &tag.text, [r, g, b, alpha], &[]);
        }
    }
}

/// The `hud.overlay` slot: panels enabled packages declared, drawn from
/// data (title, rows of label and value, key hints) in their own colours.
/// Sound captions, newest last, centred above the bottom print.
fn captions(pack: &Pack, dl: &mut DrawList, core: &Core) {
    if core.captions.is_empty() {
        return;
    }
    let Some(font) = pack
        .data
        .styles
        .get("BlockChatTextProfile")
        .and_then(|s| s.font.as_deref())
        .and_then(|f| crate::text::Font::get(pack, f))
    else {
        return;
    };
    let (w, h) = core.logical;
    let line = font.line_height().max(1) + 4;
    let mut y = h - 140 - core.captions.len() as i32 * line;
    for (text, _) in &core.captions {
        let tw = font.width(text) + 12;
        let x = (w - tw) / 2;
        dl.fill(Rect::new(x, y, tw, line), [0, 0, 0, 170]);
        font.draw(
            dl,
            (x + 6) as f32,
            (y + 2) as f32,
            text,
            [255, 255, 255, 255],
            &[],
        );
        y += line;
    }
}

fn package_panels(pack: &Pack, dl: &mut DrawList, core: &Core) {
    use crate::api::PanelAnchor;
    let Some(font) = pack
        .data
        .styles
        .get("BlockChatTextProfile")
        .and_then(|s| s.font.as_deref())
        .and_then(|f| crate::text::Font::get(pack, f))
    else {
        return;
    };
    let (w, h) = core.logical;
    let line = font.line_height().max(1);
    let pad = 6;
    let mut offsets = [0_i32; 4];
    // Below the net graph and performance overlay when they show.
    let top_right = crate::screens::perf::top_right_bottom(pack, core);
    for panel in &core.package_panels {
        let hints: String = panel
            .keys
            .iter()
            .map(|(k, label)| format!("[{}] {label}", k.to_ascii_uppercase()))
            .collect::<Vec<_>>()
            .join("   ");
        let row_width = panel
            .rows
            .iter()
            .map(|(l, v, _)| font.width(l) + font.width(v) + 24)
            .max()
            .unwrap_or(0);
        let pw = (font
            .width(&panel.title)
            .max(row_width)
            .max(font.width(&hints))
            + pad * 2)
            .max(140);
        let ph = line
            + 4
            + panel.rows.len() as i32 * line
            + if hints.is_empty() { 0 } else { line + 4 }
            + pad * 2;
        let slot = panel.anchor as usize;
        let (x, top) = match panel.anchor {
            PanelAnchor::TopLeft => (8, 8 + offsets[slot]),
            PanelAnchor::TopRight => (w - pw - 8, top_right + offsets[slot]),
            PanelAnchor::BottomLeft => (8, h - ph - 120 - offsets[slot]),
            PanelAnchor::BottomRight => (w - pw - 8, h - ph - 120 - offsets[slot]),
        };
        offsets[slot] += ph + 6;
        dl.fill(Rect::new(x, top, pw, ph), panel.background);
        dl.fill(Rect::new(x, top, pw, line + 4), panel.accent);
        dl.fill(Rect::new(x, top + ph - 2, pw, 2), panel.accent);
        let dark = [16, 16, 24, 255];
        font.draw(
            dl,
            (x + pad) as f32,
            (top + 2) as f32,
            &panel.title,
            dark,
            &[],
        );
        let mut y = top + line + 4 + pad;
        for (label, value, color) in &panel.rows {
            font.draw(dl, (x + pad) as f32, y as f32, label, panel.text, &[]);
            let vx = x + pw - pad - font.width(value);
            font.draw(dl, vx as f32, y as f32, value, *color, &[]);
            y += line;
        }
        if !hints.is_empty() {
            font.draw(
                dl,
                (x + pad) as f32,
                (y + 4) as f32,
                &hints,
                panel.accent,
                &[],
            );
        }
    }
}

/// The HUD regions Add-Ons claim (`bri_content::hud`): each region's box
/// on a screen 480 units tall, its items placed from the box's corner (or
/// from its layout's own frame, `placement`).
fn hud_regions(pack: &Pack, dl: &mut DrawList, core: &Core) {
    use bri_content::hud::{Align, Item};
    if core.hud_regions.is_empty() {
        return;
    }
    let (w, h) = core.logical;
    if w <= 0 || h <= 0 {
        return;
    }
    let font = pack
        .data
        .styles
        .get("BlockChatTextProfile")
        .and_then(|s| s.font.as_deref())
        .and_then(|f| crate::text::Font::get(pack, f));
    let byte = |v: f32| (v.clamped(0.0, 1.0) * 255.0).round() as u8;
    let rgba = |c: [f32; 4]| c.map(byte);
    for region in &core.hud_regions {
        let (unit, [ox, oy]) =
            bri_content::hud::placement(region.region, region.basis, w as f32, h as f32);
        let px = |x: f32, y: f32| ((ox + x) * unit, (oy + y) * unit);
        let filter = if region.pixelated {
            crate::draw::Filter::Nearest
        } else {
            crate::draw::Filter::Linear
        };
        let draw = |dl: &mut DrawList, item: &Item| match item {
            Item::Image {
                texture,
                uv,
                rect,
                tint,
                turn,
            } => {
                let (x, y) = px(rect[0], rect[1]);
                dl.image_turned(
                    crate::pack::TexKey::External(*texture),
                    [uv[0], uv[1], uv[2] - uv[0], uv[3] - uv[1]],
                    [x, y, rect[2] * unit, rect[3] * unit],
                    *turn,
                    rgba(*tint),
                    filter,
                );
            }
            Item::Fill { rect, color } => {
                let (x, y) = px(rect[0], rect[1]);
                let (x1, y1) = px(rect[0] + rect[2], rect[1] + rect[3]);
                let (x, y) = (x.round() as i32, y.round() as i32);
                dl.fill(
                    Rect::new(x, y, x1.round() as i32 - x, y1.round() as i32 - y),
                    rgba(*color),
                );
            }
            Item::Text {
                at,
                text,
                color,
                align,
            } => {
                let Some(font) = font.as_ref() else {
                    return;
                };
                let (x, y) = px(at[0], at[1]);
                let tw = font.width(text) as f32;
                let x = match align {
                    Align::Left => x,
                    Align::Center => x - tw / 2.0,
                    Align::Right => x - tw,
                };
                font.draw(dl, x.round(), y.round(), text, rgba(*color), &[]);
            }
            Item::ClipBegin { .. } | Item::ClipEnd => {}
            Item::Line { at, align, spans } => {
                use bri_content::hud::Span;
                let Some(font) = font.as_ref() else {
                    return;
                };
                let gap = 2.0 * unit;
                let span_width = |span: &Span| match span {
                    Span::Text { text, .. } => font.width(text) as f32,
                    Span::Image { size, .. } => size[0] * unit,
                };
                let tw = spans.iter().map(span_width).sum::<f32>()
                    + gap * spans.len().saturating_sub(1) as f32;
                let (x, y) = px(at[0], at[1]);
                let mut x = match align {
                    Align::Left => x,
                    Align::Center => x - tw / 2.0,
                    Align::Right => x - tw,
                };
                let bottom = y + font.line_height() as f32;
                for span in spans {
                    match span {
                        Span::Text { text, color } => {
                            font.draw(dl, x.round(), y.round(), text, rgba(*color), &[]);
                        }
                        Span::Image {
                            texture,
                            size,
                            tint,
                        } => dl.image(
                            crate::pack::TexKey::External(*texture),
                            [0.0, 0.0, 1.0, 1.0],
                            [x, bottom - size[1] * unit, size[0] * unit, size[1] * unit],
                            rgba(*tint),
                            filter,
                        ),
                    }
                    x += span_width(span) + gap;
                }
            }
        };
        let mut next = 0;
        while next < region.items.len() {
            if let Item::ClipBegin { rect, round } = &region.items[next] {
                let end = region.items[next..]
                    .iter()
                    .position(|i| matches!(i, Item::ClipEnd))
                    .map_or(region.items.len(), |at| next + at);
                let inner = &region.items[next + 1..end];
                let (x0, y0) = px(rect[0], rect[1]);
                let (x1, y1) = px(rect[0] + rect[2], rect[1] + rect[3]);
                for slice in clip_slices([x0, y0, x1, y1], *round) {
                    if dl.push_clip(slice) {
                        for item in inner {
                            draw(dl, item);
                        }
                        dl.pop_clip();
                    }
                }
                next = end + 1;
                continue;
            }
            draw(dl, &region.items[next]);
            next += 1;
        }
    }
}

/// Rows of a box that cut off at its edge (`round`: at the circle in it), in
/// pixels: a draw is repeated once through each, as the one clip the
/// renderer has is a rectangle.
fn clip_slices([x0, y0, x1, y1]: [f32; 4], round: bool) -> Vec<Rect> {
    let (left, top) = (x0.round() as i32, y0.round() as i32);
    let (right, bottom) = (x1.round() as i32, y1.round() as i32);
    if !round {
        return vec![Rect::new(left, top, right - left, bottom - top)];
    }
    let (cx, cy) = ((left + right) as f32 / 2.0, (top + bottom) as f32 / 2.0);
    let radius = ((right - left).min(bottom - top)) as f32 / 2.0;
    (top..bottom)
        .step_by(ROUND_CLIP_ROW as usize)
        .filter_map(|y| {
            let rows = ROUND_CLIP_ROW.min(bottom - y);
            let dy = (y as f32 + rows as f32 / 2.0 - cy).abs();
            let chord = (radius * radius - dy * dy).max(0.0).sqrt();
            let (a, b) = ((cx - chord).round() as i32, (cx + chord).round() as i32);
            (b > a).then(|| Rect::new(a, y, b - a, rows))
        })
        .collect()
}
/// Pixel rows of a round clip: finer is a smoother circle and more draws.
const ROUND_CLIP_ROW: i32 = 2;

fn paint_panel_height(core: &Core) -> i32 {
    let rows = core
        .hud
        .paint_rows
        .iter()
        .copied()
        .max()
        .unwrap_or(9)
        .max(9) as i32;
    rows * 17 + 1 + 18
}

fn hud(core: &Core) -> View {
    let (w, h) = core.logical;
    let m = &core.hud;
    let mut v = View::new(&ctrl(
        "GuiControl",
        "GuiDefaultProfile",
        Rect::new(0, 0, w, h),
    ));
    if core.damage_flash > 0.0 {
        fill(
            &mut v,
            Rect::new(0, 0, w, h),
            [255, 0, 0, (core.damage_flash * 255.0) as u8],
        );
    }
    if core.whiteout > 0.0 {
        fill(
            &mut v,
            Rect::new(0, 0, w, h),
            [255, 255, 255, (core.whiteout * 255.0) as u8],
        );
    }
    for (color, left, all) in &core.flashes {
        let byte = |v: f32| (v.clamped(0.0, 1.0) * 255.0).round() as u8;
        let fade = (left / all.max(0.001)).clamped(0.0, 1.0);
        fill(
            &mut v,
            Rect::new(0, 0, w, h),
            [
                byte(color[0]),
                byte(color[1]),
                byte(color[2]),
                byte(color[3] * fade),
            ],
        );
    }
    if let Some((light, dark, sum)) = core.overlays.first().map(|(o, _)| {
        (
            o.light,
            o.dark,
            core.overlays
                .iter()
                .map(|(o, ran)| o.value(*ran))
                .sum::<f32>(),
        )
    }) && let Some(rgba) = bri_content::screen_overlay::colour(sum, light, dark)
    {
        fill(&mut v, Rect::new(0, 0, w, h), rgba);
    }
    if let Some((cue, ran)) = &core.screen_image {
        // The board holds through its seconds, then fades out over CLEAR_FADE.
        let fade =
            1.0 - ((*ran - cue.seconds) / bri_content::screen_image::CLEAR_FADE).clamped(0.0, 1.0);
        if let Some(background) = cue.background {
            let mut rgba = background.map(|v| (v * 255.0).round() as u8);
            rgba[3] = (background[3] * fade * 255.0).round() as u8;
            fill(&mut v, Rect::new(0, 0, w, h), rgba);
        }
        let max_side = w.min(h) as f32 * cue.scale;
        let (fw, fh) = if cue.aspect >= 1.0 {
            (max_side, max_side / cue.aspect.max(0.1))
        } else {
            (max_side * cue.aspect, max_side)
        };
        // The frame tints out with the board; past its seconds it holds its
        // last frame through the fade.
        if let Some(key) = cue.frame_key_at(*ran) {
            art(
                &mut v,
                Rect::new(
                    (w - fw as i32) / 2,
                    (h - fh as i32) / 2,
                    fw as i32,
                    fh as i32,
                ),
                &key,
                [255, 255, 255, (fade * 255.0).round() as u8],
            );
        }
    }
    for tint in &core.underwater {
        let byte = |v: f32| (v.clamped(0.0, 1.0) * 255.0).round() as u8;
        fill(
            &mut v,
            Rect::new(0, 0, w, h),
            [byte(tint[0]), byte(tint[1]), byte(tint[2]), byte(tint[3])],
        );
    }
    if m.boxes_visible && !core.hud_claimed(bri_content::hud::Region::Building) {
        let cell = (w / 10).clamp(1, 64);
        let width = cell * 10;
        let (x, y) = ((w - width) / 2, h - cell + m.brick_slide.offset);
        fill(&mut v, Rect::new(x, y, width, cell), [0, 0, 0, 64]);
        let mut color = m
            .paint
            .iter()
            .flat_map(|d| d.colors.iter())
            .nth(m.spray_index as usize)
            .copied()
            .unwrap_or([1.0; 4]);
        color[3] = color[3].clamped(0.1, 1.0);
        let tint = if m.prefs.recolor_brick_icons {
            rgba(color)
        } else {
            WHITE
        };
        for (i, b) in m.bricks.iter().take(10).enumerate() {
            let r = Rect::new(x + i as i32 * cell, y, cell, cell);
            if m.brick_active && m.cur_brick == Some(i) {
                art(
                    &mut v,
                    r,
                    "base/client/ui/brickicons/brickiconactive",
                    WHITE,
                );
            }
            fill(
                &mut v,
                Rect::new(r.x + 2, r.y + 4, cell - 4, cell - 8),
                [0, 0, 0, 64],
            );
            if let Some(b) = b {
                icon(&mut v, r, &b.icon, tint);
            }
            if m.prefs.show_slot_numbers {
                named_text(
                    &mut v,
                    "HUDBrickNameProfile",
                    Rect::new(r.x, r.y + 2, 16, 18),
                    &((i + 1) % 10).to_string(),
                );
            }
        }
        title_bar(&mut v, Rect::new(x, y - 18, width, 18), &m.brick_name);
        if m.prefs.show_tooltips && m.mode != ScrollMode::Bricks {
            named_text(
                &mut v,
                "HUDRightTextProfile",
                Rect::new(x, y - 18, width, 18),
                &format!("Press {} for more bricks   ", core.key_name("openBSD")),
            );
            named_text(
                &mut v,
                "HUDLeftTextProfile",
                Rect::new(x, y - 18, width, 18),
                &format!("  Press {} to use bricks", core.key_name("useBricks")),
            );
        }
        // A `tools` claim shows what is carried its own way.
        if !core.hud_claimed(bri_content::hud::Region::Tools) {
            let ty = -m.tool_slide.offset;
            let tx = w - cell;
            for (i, t) in m.tools.iter().take(64).enumerate() {
                let r = Rect::new(tx, ty + i as i32 * cell, cell, cell);
                art(&mut v, r, "base/client/ui/itemicons/toolbg", WHITE);
                if m.tool_active && m.cur_tool == Some(i) {
                    art(&mut v, r, "base/client/ui/itemicons/itemactive", WHITE);
                }
                if let Some(t) = t {
                    icon(&mut v, r, &t.icon, t.tint.unwrap_or(WHITE));
                }
            }
            let label = Rect::new(tx, ty + m.tools.len().min(64) as i32 * cell, cell, 18);
            art(&mut v, label, "base/client/ui/itemicons/toollabelbg", WHITE);
            let tools_label = if m.mode == ScrollMode::Tools {
                m.tool_name.clone()
            } else if m.prefs.show_tooltips {
                format!("{} = tools", core.key_name("useTools"))
            } else {
                String::new()
            };
            named_text(&mut v, "HUDCenterTextProfile", label, &tools_label);
        }
        let px = -m.paint_slide.offset;
        let rows = m.paint_rows.iter().copied().max().unwrap_or(9).max(9) as i32;
        let py = h - paint_panel_height(core);
        let pw = m.paint_box_width();
        art(
            &mut v,
            Rect::new(px + pw - 14, py, 100, 100),
            "base/client/ui/paintlabelbg",
            WHITE,
        );
        art(
            &mut v,
            Rect::new(px + pw - 14, py + 100, 100, (rows * 17 + 1 - 100).max(0)),
            "base/client/ui/paintlabelbgloop",
            WHITE,
        );
        art(
            &mut v,
            Rect::new(px + pw - 14, py, 100, 100),
            "base/client/ui/paintlabel",
            WHITE,
        );
        for (col, division) in m.paint.iter().enumerate() {
            for (row, c) in division.colors.iter().enumerate() {
                fill(
                    &mut v,
                    Rect::new(px + col as i32 * 17 + 1, py + row as i32 * 17 + 1, 16, 16),
                    rgba(*c),
                );
            }
        }
        for (row, name) in FX_ART.iter().enumerate() {
            let r = Rect::new(
                px + m.paint.len() as i32 * 17 + 1,
                py + row as i32 * 17 + 1,
                16,
                16,
            );
            fill(&mut v, r, [64, 64, 64, 255]);
            if !name.is_empty() {
                art(&mut v, r, &format!("base/client/ui/{name}"), WHITE);
            }
        }
        if m.paint_active {
            art(
                &mut v,
                Rect::new(
                    px + m.paint_row as i32 * 17,
                    py + m.paint_swatch as i32 * 17,
                    18,
                    18,
                ),
                "base/client/ui/paintactive",
                WHITE,
            );
        }
        // HUD_PaintNameBG spans the swatch columns only, not the can label
        // (LoadPaint: `%w = %boxWidth`), so the hidden box takes it off screen.
        title_bar(&mut v, Rect::new(px, py - 18, pw, 18), &m.paint_name);
    }
    if core
        .plant_error
        .is_some_and(|(e, _)| e == PlantError::Forbidden)
    {
        named_text(
            &mut v,
            "HUDBrickNameProfile",
            Rect::new(0, h * 2 / 3, w, 30),
            "You do not have permission to build here.",
        );
    }
    // NewChatHud: original cached font + ML markup, with chat fade/page
    // rules from ChatModel, and the "VVV" indicator on its last line while
    // paged up (newChatHud_UpdateIndicatorPosition).
    // chatWhosTalkingText above it: " name name" (WhoTalkSO::Display).
    add_typing_names(&mut v, core);
    add_voice_names(&mut v, core);
    add_chat(&mut v, core);
    if let Some(r) = mouse_tip_rect(core) {
        let tip = format!(
            "\u{E006}TIP: Press {} to toggle mouse and click on links",
            core.key_name("toggleCursor")
        );
        markup(&mut v, r, &tip, "BlockChatTextProfile");
    }
    v.layout(w, h);
    v
}
fn add_typing_names(v: &mut View, core: &Core) {
    let w = core.logical.0;
    if !core.talking.is_empty() {
        let names: String = core.talking.iter().map(|n| format!(" {n}")).collect();
        named_text(v, "MM_LeftProfile", Rect::new(-1, 0, w - 10, 18), &names);
    }
}
fn voice_style(core: &Core) -> Option<bri_content::hud::SpeakerStyle> {
    if let Some(claim) = core
        .hud_regions
        .iter()
        .find(|r| r.region == bri_content::hud::Region::Voice)
    {
        return claim.speakers.clone().map(|mut style| {
            let (unit, [x, y]) = bri_content::hud::placement(
                claim.region,
                claim.basis,
                core.logical.0 as f32,
                core.logical.1 as f32,
            );
            style.rect = [
                (x + style.rect[0]) * unit,
                (y + style.rect[1]) * unit,
                style.rect[2] * unit,
                style.rect[3] * unit,
            ];
            style
        });
    }
    Some(bri_content::hud::SpeakerStyle {
        rect: [4.0, 18.0, (core.logical.0 - 8).max(24) as f32, 72.0],
        color: [0.7, 0.85, 1.0, 1.0],
        rows: 3,
    })
}
fn voice_list_height(core: &Core) -> i32 {
    if core.hud_claimed(bri_content::hud::Region::Voice) || core.voice_speakers.is_empty() {
        return 0;
    }
    let Some(style) = voice_style(core) else {
        return 0;
    };
    voice_entries(core, &style)
        .last()
        .map_or(0, |e| e.rect.bottom() - style.rect[1] as i32)
}
struct VoiceEntry {
    label: String,
    rect: Rect,
    alpha: f32,
    microphone: bool,
}
fn voice_entries(core: &Core, style: &bri_content::hud::SpeakerStyle) -> Vec<VoiceEntry> {
    let count = core.voice_speakers.len().min(usize::from(style.rows));
    let labels = core
        .voice_speakers
        .iter()
        .take(count)
        .map(|speaker| {
            (
                if speaker.label.is_empty() {
                    speaker.name.clone()
                } else {
                    format!("{} · {}", speaker.name, speaker.label)
                },
                speaker.alpha,
                true,
            )
        })
        .chain((core.voice_speakers.len() > count).then(|| {
            (
                format!("+{} speaking", core.voice_speakers.len() - count),
                1.0,
                false,
            )
        }));
    let width = (style.rect[2] as i32).max(1);
    let (mut x, mut y) = (0, 0);
    let mut entries = Vec::new();
    for (label, alpha, microphone) in labels {
        let entry_width = (View::profile_text_width(&core.pack, "MM_LeftProfile", &label)
            + if microphone { 19 } else { 0 })
        .clamp(1, width);
        if x > 0 && x + entry_width > width {
            x = 0;
            y += 18;
        }
        if y + 18 > style.rect[3] as i32 {
            break;
        }
        entries.push(VoiceEntry {
            label,
            alpha,
            microphone,
            rect: Rect::new(
                style.rect[0] as i32 + x,
                style.rect[1] as i32 + y,
                entry_width,
                18,
            ),
        });
        x += entry_width + 12;
    }
    entries
}
fn add_voice_names(v: &mut View, core: &Core) {
    let Some(style) = voice_style(core) else {
        return;
    };
    for entry in voice_entries(core, &style) {
        let rect = entry.rect;
        // Plain text never interprets player names as ML markup.
        if entry.microphone {
            icon(
                v,
                Rect::new(rect.x, rect.y + 1, 14, 14),
                &IconRef::External(crate::api::VOICE_ICON_MICROPHONE),
                [180, 218, 255, (255.0 * entry.alpha) as u8],
            );
        }
        let inset = if entry.microphone { 19 } else { 0 };
        let node = v.add(
            v.root,
            text(
                "MM_LeftProfile",
                Rect::new(rect.x + inset, rect.y, (rect.w - inset).max(1), rect.h),
                &entry.label,
            ),
        );
        v.state(node).text_color = Some(style.color.map(|c| (c * 255.0) as u8));
        if let Some(tint) = &mut v.state(node).text_color {
            tint[3] = (f32::from(tint[3]) * entry.alpha) as u8;
        }
    }
}
/// NewChatHud's text, and the "VVV" indicator on its last line while
/// paged up (newChatHud_UpdateIndicatorPosition).
fn add_chat(v: &mut View, core: &Core) -> Rect {
    let chat = chat_text(core);
    let rect = chat_rect(core, &chat);
    markup(v, rect, &chat, &chat_profile(core));
    if core.chat.scrolled_up() {
        named_text(
            v,
            "MM_LeftProfile",
            Rect::new(4, rect.bottom() - 18, 27, 18),
            "VVV",
        );
    }
    rect
}
/// NewChatHud over LoadingGui: a player the host has accepted reads chat
/// while they download Add-Ons and load the map.
fn loading_chat_view(core: &Core) -> View {
    let (w, h) = core.logical;
    let mut v = View::new(&ctrl(
        "GuiControl",
        "GuiDefaultProfile",
        Rect::new(0, 0, w, h),
    ));
    add_typing_names(&mut v, core);
    add_voice_names(&mut v, core);
    if let Some(title) = &core.loading_voice_conversation {
        named_text(
            &mut v,
            "MM_LeftProfile",
            Rect::new(2, 20 + voice_list_height(core), (w - 4).max(1), 18),
            &format!("Voice: {title}"),
        );
    }
    add_chat(&mut v, core);
    v.layout(w, h);
    v
}
pub fn loading_chat(pack: &Pack, dl: &mut DrawList, core: &Core) {
    loading_chat_view(core).draw(pack, dl);
    voice_indicator(dl, core.logical, core.voice);
}
impl Play {
    fn fit_center_print(&mut self, core: &Core) {
        let (Some(dialog), Some(text)) = (
            self.view.id("centerPrintDlg"),
            self.view.id("CenterPrintText"),
        ) else {
            return;
        };
        let node = self.view.node(text);
        let need = View::ml_height(
            &core.pack,
            &node.ctrl.style,
            &self.view.text_of(text),
            node.rect.w,
        );
        let top = node.ctrl.position[1];
        let height = self.center_print_min_height.max(top + need);
        let old = self.view.node(dialog).rect;
        let parent_y = self
            .view
            .node(dialog)
            .parent
            .map_or(0, |p| self.view.node(p).rect.y);
        // Grow the clipping parent as well as its ML child. Keep the existing
        // center when possible and move long prints inside the logical canvas.
        let y = (old.y + (old.h - height) / 2).clamp(0, (core.logical.1 - height).max(0));
        self.view.nodes[dialog].ctrl.position[1] = y - parent_y;
        self.view.nodes[dialog].ctrl.extent[1] = height;
        self.view.nodes[text].ctrl.extent[1] = height - top;
        self.view.relayout();
    }

    fn print(&mut self, dialog: &str, text: &str, message: Option<String>) {
        if let Some(n) = self.view.id(dialog) {
            self.view.set_visible(n, message.is_some());
        }
        if let (Some(n), Some(message)) = (self.view.id(text), message)
            && self.view.text_of(n) != message
        {
            self.view.set_text(n, message);
        }
    }
}
impl Screen for Play {
    fn id(&self) -> ScreenId {
        ScreenId::Play
    }
    fn view(&self) -> &View {
        &self.view
    }
    fn view_mut(&mut self) -> &mut View {
        &mut self.view
    }
    fn modal(&self) -> bool {
        false
    }
    fn cursor(&self) -> bool {
        false
    }
    fn on_wake(&mut self, core: &mut Core) {
        core.hud.reset_layout();
        self.on_update(core);
    }
    fn on_update(&mut self, core: &mut Core) {
        use bri_content::hud::Region;
        if let Some(n) = self.view.id("HUD_EnergyBar") {
            self.view.set_visible(
                n,
                core.energy.is_some() && !core.hud_claimed(Region::Energy),
            );
            self.view.set_num(n, core.energy.unwrap_or(0.0));
        }
        if let Some(n) = self.view.id("LagIcon") {
            self.view.set_visible(n, core.lagging);
        }
        // GuiCrossHairHud::onRender draws only while a first-person player or
        // vehicle is the control object; ToggleShapeNameHud (F5) hides it too.
        if let Some(n) = self.view.id("Crosshair") {
            self.view.set_visible(
                n,
                core.shape_names
                    && core.first_person
                    && !core.hide_crosshair
                    && !core.hud_claimed(Region::Crosshair),
            );
        }
        // clientCmdCenterPrint / clientCmdBottomPrint on the authored dialogs
        // (c:6921-6969): center prints get `<just:center>` and a trailing
        // newline, bottom prints are set as sent.
        // An Add-On claiming a print's region shows it its own way.
        let center = core
            .center_print
            .as_ref()
            .map(|(text, _)| text)
            .filter(|_| !core.hud_claimed(Region::CenterPrint));
        self.print(
            "centerPrintDlg",
            "CenterPrintText",
            center.map(|t| format!("<just:center>{t}\n")),
        );
        if center.is_some() {
            self.fit_center_print(core);
        }
        // An `ammo` claim hides only the ammo display.
        let ammo = core.bottom_print_ammo && core.hud_claimed(Region::Ammo);
        let bottom = core
            .bottom_print
            .as_ref()
            .filter(|_| !(core.hud_claimed(Region::BottomPrint) || ammo));
        self.print(
            "bottomPrintDlg",
            "BottomPrintText",
            bottom.map(|(t, ..)| t.clone()),
        );
        if let Some(n) = self.view.id("bottomPrintBar") {
            self.view
                .set_visible(n, bottom.is_some_and(|(_, _, hide)| !hide));
        }
        // handlePlantError: the small icons replace the large ones when
        // $pref::Video::useSmallPlantErrors is set.
        let small = core.prefs.bool_or(SMALL_PLANT_ERRORS, false);
        for (name, folder, shown) in [
            ("HUD_PlantError", "planterrors", !small),
            ("HUD_PlantErrorSmall", "planterrors_small", small),
        ] {
            let Some(n) = self.view.id(name) else {
                continue;
            };
            let error = core.plant_error.map(|(e, _)| e).filter(|_| shown);
            self.view
                .set_visible(n, error.is_some_and(|e| e != PlantError::Forbidden));
            if let Some(e) = error {
                let name = match e {
                    PlantError::Overlap => "overlap",
                    PlantError::Float => "float",
                    PlantError::Stuck => "stuck",
                    PlantError::Unstable => "unstable",
                    PlantError::Buried => "buried",
                    PlantError::Forbidden => "stuck",
                    PlantError::TooFar => "toofar",
                    PlantError::Limit => "limit",
                };
                self.view.state(n).bitmap =
                    Some(format!("base/client/ui/{folder}/planterror_{name}"));
            }
        }
        // toggleSuperShift: HUD_SuperShift.setVisible($SuperShift), kept on
        // the bottom edge from 1024 wide and above the inventory below it.
        // A mini-game that disables building hides the icon too - super shift
        // only moves bricks, so there is nothing to indicate out of a build.
        if let Some(n) = self.view.id("HUD_SuperShift") {
            self.view
                .set_visible(n, core.super_shift && !core.hud.building_disabled);
            let h = self.view.node(n).ctrl.extent[1];
            let (_, height) = core.logical;
            let y = if core.logical.0 >= 1024 {
                height - h
            } else {
                height - (87 + h)
            };
            // Authored bottom sizing keeps this absolute position.
            if self.view.node(n).rect.y != y {
                self.view.nodes[n].ctrl.position[1] = y;
                self.view.layout(core.logical.0, core.logical.1);
            }
        }
    }
    fn tick(&mut self, _dt: u64, core: &mut Core) {
        self.on_update(core);
    }
    fn draw(&self, pack: &Pack, dl: &mut DrawList, core: &Core) {
        let lens = scope_overlay(dl, core);
        screen_flash(dl, core);
        self.view.draw(pack, dl);
        // Through a scope, names show only in its lens.
        if core.shape_names && lens.is_none_or(|lens| dl.push_clip(lens)) {
            name_tags(pack, dl, core);
            if lens.is_some() {
                dl.pop_clip();
            }
        }
        // Add-On regions over the stock HUD's own controls, under the
        // inventory and chat, which stay the player's.
        hud_regions(pack, dl, core);
        hud(core).draw(pack, dl);
        package_panels(pack, dl, core);
        captions(pack, dl, core);
        // The palette reaches the lower left corner. Keep the microphone
        // above its actual footprint rather than covering a paint swatch.
        let lift = if (core.hud.mode == ScrollMode::Paint || !core.hud.prefs.hide_paint_box)
            && !core.hud.paint.is_empty()
        {
            paint_panel_height(core) + 18 // palette title bar
        } else {
            0
        };
        voice_indicator(dl, (core.logical.0, core.logical.1 - lift), core.voice);
    }
}

/// The microphone's colour while nothing is heard or sent.
const VOICE_DIM: crate::geom::Rgba = [90, 90, 90, 255];
/// How visible the no-entry sign is while the microphone is disabled.
const VOICE_BLOCKED_ALPHA: u8 = 128;
/// The indicator's size and its distance from the screen's lower left corner,
/// in logical pixels.
const VOICE_ICON: f32 = 36.0;
const VOICE_MARGIN: f32 = 12.0;

/// What the voice indicator looks like: the microphone's tint and the
/// no-entry sign's opacity.
///
/// A microphone that is open (Voice Activity Detection, or Push-to-Talk with
/// its key held) is white while a voice is heard and dim otherwise. One that
/// is disabled (Push-to-Talk with the key up, Disabled, or no microphone) is dim
/// with the no-entry sign over it at half opacity.
pub fn voice_look(v: crate::api::VoiceIndicator) -> (crate::geom::Rgba, u8) {
    use crate::api::VoiceMode;

    let open = !v.server_muted
        && v.microphone
        && match v.mode {
            VoiceMode::PushToTalk => v.key_held,
            VoiceMode::VoiceActivity => true,
            VoiceMode::Disabled => false,
        };

    if !open {
        return (VOICE_DIM, VOICE_BLOCKED_ALPHA);
    }

    let tint = if v.active {
        [255, 255, 255, 191] // 25% transparent
    } else {
        [160, 160, 160, 191] // Dimmed and 25% transparent
    };

    (tint, 0)
}

/// The voice indicator in the lower left corner, over the HUD.
fn voice_indicator(
    dl: &mut DrawList,
    logical: (i32, i32),
    indicator: Option<crate::api::VoiceIndicator>,
) {
    let Some(indicator) = indicator else {
        return;
    };
    // Disabled means neither symbol is drawn; unlike Push-to-Talk with its
    // key up, this is not an active HUD state at all.
    if indicator.mode == crate::api::VoiceMode::Disabled {
        return;
    }
    let (w, h) = logical;
    if w <= 0 || h <= 0 {
        return;
    }
    let (tint, blocked) = voice_look(indicator);
    let dst = [
        VOICE_MARGIN,
        h as f32 - VOICE_MARGIN - VOICE_ICON,
        VOICE_ICON,
        VOICE_ICON,
    ];
    dl.image(
        crate::pack::TexKey::External(crate::api::VOICE_ICON_MICROPHONE),
        [0.0, 0.0, 1.0, 1.0],
        dst,
        tint,
        crate::draw::Filter::Linear,
    );
    if blocked != 0 {
        // The no-entry artwork occupies the whole source square, while the
        // microphone has transparent side padding. Draw the sign smaller and
        // centered in the same cell so its visible diameter aligns with the
        // microphone's visual footprint rather than its transparent canvas.
        const NO_ENTRY_ICON: f32 = 26.0;
        let inset = (VOICE_ICON - NO_ENTRY_ICON) * 0.5;
        let sign = [dst[0] + inset, dst[1] + inset, NO_ENTRY_ICON, NO_ENTRY_ICON];
        dl.image(
            crate::pack::TexKey::External(crate::api::VOICE_ICON_NO_ENTRY),
            [0.0, 0.0, 1.0, 1.0],
            sign,
            [255, 255, 255, blocked],
            crate::draw::Filter::Linear,
        );
    }
}

#[cfg(test)]
mod voice_indicator_tests {
    use super::*;
    use crate::api::{VOICE_ICON_MICROPHONE, VOICE_ICON_NO_ENTRY, VoiceIndicator, VoiceMode};

    fn state(mode: VoiceMode, key_held: bool, active: bool, microphone: bool) -> VoiceIndicator {
        VoiceIndicator {
            mode,
            key_held,
            active,
            microphone,
            server_muted: false,
        }
    }

    #[test]
    fn voice_activity_shows_the_voice_and_never_the_sign() {
        let m = VoiceMode::VoiceActivity;
        // Open and heard: white at 25% transparency.
        assert_eq!(
            voice_look(state(m, false, true, true)),
            ([255, 255, 255, 191], 0)
        );
        // Open but silent: dimmed and translucent.
        assert_eq!(
            voice_look(state(m, false, false, true)),
            ([160, 160, 160, 191], 0)
        );
        // The key means nothing in this mode.
        assert_eq!(
            voice_look(state(m, true, false, true)),
            ([160, 160, 160, 191], 0)
        );
    }

    #[test]
    fn push_to_talk_is_disabled_until_the_key_is_held() {
        let m = VoiceMode::PushToTalk;
        // Key up: dim, with the sign at half opacity, voice or not.
        for active in [false, true] {
            assert_eq!(
                voice_look(state(m, false, active, true)),
                (VOICE_DIM, VOICE_BLOCKED_ALPHA)
            );
        }
        // Key down: the sign vanishes and the icon follows the voice.
        assert_eq!(
            voice_look(state(m, true, true, true)),
            ([255, 255, 255, 191], 0)
        );
        assert_eq!(
            voice_look(state(m, true, false, true)),
            ([160, 160, 160, 191], 0)
        );
    }

    #[test]
    fn disabled_and_missing_microphones_hide_or_block_the_indicator() {
        assert_eq!(
            voice_look(state(VoiceMode::Disabled, true, true, true)),
            (VOICE_DIM, VOICE_BLOCKED_ALPHA)
        );
        let mut dl = DrawList::new(Rect::new(0, 0, 800, 600));
        voice_indicator(
            &mut dl,
            (800, 600),
            Some(state(VoiceMode::Disabled, true, true, true)),
        );
        assert!(dl.cmds.is_empty(), "Disabled hides both icons");
        assert_eq!(
            voice_look(state(VoiceMode::VoiceActivity, false, true, false)),
            (VOICE_DIM, VOICE_BLOCKED_ALPHA)
        );
    }

    #[test]
    fn the_indicator_centers_the_sign_over_the_microphone_in_the_corner() {
        let mut dl = DrawList::new(Rect::new(0, 0, 800, 600));
        voice_indicator(&mut dl, (800, 600), None);
        assert!(dl.cmds.is_empty(), "nothing without a voice chat");
        let held = state(VoiceMode::PushToTalk, false, false, true);
        voice_indicator(&mut dl, (800, 600), Some(held));
        let images: Vec<_> = dl
            .cmds
            .iter()
            .filter_map(|c| match c {
                crate::draw::DrawCmd::Image { tex, dst, tint, .. } => Some((tex, *dst, *tint)),
                _ => None,
            })
            .collect();
        // The sign is half transparent; a fully transparent one is not drawn.
        assert_eq!(images.len(), 2);
        assert_eq!(
            images[0].0,
            &crate::pack::TexKey::External(VOICE_ICON_MICROPHONE)
        );
        assert_eq!(
            images[1].0,
            &crate::pack::TexKey::External(VOICE_ICON_NO_ENTRY)
        );
        assert_eq!(images[1].2, [255, 255, 255, VOICE_BLOCKED_ALPHA]);
        assert_eq!(images[0].1, [12.0, 552.0, 36.0, 36.0]);
        let mut dl = DrawList::new(Rect::new(0, 0, 800, 600));
        voice_indicator(
            &mut dl,
            (800, 600),
            Some(state(VoiceMode::PushToTalk, true, true, true)),
        );
        assert_eq!(dl.cmds.len(), 1, "key held: no sign");
    }
}

/// A gun's flash picture added to the screen's light (`ScreenFlash`): sized
/// by the screen's width over 640 and placed from the screen's middle.
fn screen_flash(dl: &mut DrawList, core: &Core) {
    let Some(flash) = core.screen_flash else {
        return;
    };
    let (w, h) = (core.logical.0 as f32, core.logical.1 as f32);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let grow = w / FLASH_REFERENCE_WIDTH;
    let size = [flash.size[0] * grow, flash.size[1] * grow];
    let middle = [w / 2.0 + flash.center[0] * w, h / 2.0 + flash.center[1] * h];
    let flip = |on: bool, from: f32, span: f32| {
        if on {
            (from + span, -span)
        } else {
            (from, span)
        }
    };
    let (x, sx) = flip(flash.flip[0], 0.0, 1.0);
    let (y, sy) = flip(flash.flip[1], 0.0, 1.0);
    dl.image_blended(
        crate::pack::TexKey::External(flash.key),
        [x, y, sx, sy],
        [
            middle[0] - size[0] / 2.0,
            middle[1] - size[1] / 2.0,
            size[0],
            size[1],
        ],
        0.0,
        [255; 4],
        crate::draw::Filter::Linear,
        true,
    );
}
/// The screen width a flash's pixel size is given for.
const FLASH_REFERENCE_WIDTH: f32 = 640.0;
/// A scope's picture over the whole screen while aiming (`Zoom::overlay`),
/// beneath the HUD: fitted to the screen's height and centred, with the
/// screen either side of it black. Returns the picture's rectangle.
fn scope_overlay(dl: &mut DrawList, core: &Core) -> Option<Rect> {
    let (key, aspect) = core.scope_overlay?;
    let (w, h) = core.logical;
    if w <= 0 || h <= 0 {
        return None;
    }
    let stretch = core.scope_fit == crate::api::ScopeFit::Stretch;
    let side = if stretch { w as f32 } else { h as f32 * aspect };
    let x = if stretch {
        0.0
    } else {
        (w as f32 - side) / 2.0
    };
    let lens = Rect::new(x.floor() as i32, 0, side.ceil() as i32, h);
    if core.scope_fit == crate::api::ScopeFit::HeightBlack {
        let black = [0, 0, 0, 255];
        dl.fill(Rect::new(0, 0, lens.x.max(0), h), black);
        dl.fill(
            Rect::new(lens.right(), 0, (w - lens.right()).max(0), h),
            black,
        );
    }
    dl.image(
        crate::pack::TexKey::External(key),
        [0.0, 0.0, 1.0, 1.0],
        [x, 0.0, side, h as f32],
        [255; 4],
        crate::draw::Filter::Linear,
    );
    Some(lens)
}

#[cfg(test)]
mod round_clip_tests {
    use super::*;

    #[test]
    fn a_round_clip_is_rows_narrowing_toward_the_top_and_bottom() {
        let rows = clip_slices([0.0, 0.0, 100.0, 100.0], true);
        assert_eq!(rows.len(), 50);
        let widest = rows.iter().map(|r| r.w).max().unwrap();
        assert!((98..=100).contains(&widest), "{widest}");
        assert!(
            rows[0].w < 30 && rows[49].w < 30,
            "{} {}",
            rows[0].w,
            rows[49].w
        );
        assert!(
            rows.iter()
                .all(|r| r.x >= 0 && r.x + r.w <= 100 && r.h == 2)
        );
        // The middle rows sit centred.
        assert_eq!((rows[25].x * 2 + rows[25].w), 100);
        // A square clip is the one box.
        assert_eq!(
            clip_slices([10.0, 20.0, 60.0, 90.0], false),
            [Rect::new(10, 20, 50, 70)]
        );
    }
}

#[cfg(test)]
mod voice_speaker_tests {
    use super::*;
    use crate::{
        api::{Settings, VoiceSpeaker},
        binds::Platform,
        schema::UiPack,
        ui::{Ui, UiConfig},
    };
    use std::rc::Rc;
    #[test]
    fn loading_conversation_and_horizontal_speakers_leave_chat_clear() {
        let mut ui = Ui::new(
            Rc::new(Pack::from_parts(UiPack::default(), Default::default())),
            UiConfig {
                size: (640, 480),
                scale: Some(1.),
                platform: Platform::Windows,
            },
            Settings::default(),
        );
        ui.apply(crate::api::UiUpdate::LoadingChat(true));
        ui.apply(crate::api::UiUpdate::LoadingVoiceConversation(Some(
            "Room <color:ff0000>".into(),
        )));
        ui.core.voice_speakers = vec![
            VoiceSpeaker {
                name: "One".into(),
                label: String::new(),
                alpha: 1.,
            },
            VoiceSpeaker {
                name: "Two".into(),
                label: String::new(),
                alpha: 1.,
            },
        ];
        let view = loading_chat_view(&ui.core);
        let caption = view
            .nodes
            .iter()
            .find(|n| n.ctrl.text.as_deref() == Some("Voice: Room <color:ff0000>"))
            .unwrap();
        assert_ne!(
            caption.ctrl.class, "GuiMLTextCtrl",
            "conversation titles are plain text"
        );
        let entries = voice_entries(&ui.core, &voice_style(&ui.core).unwrap());
        assert_eq!(entries[0].rect.y, entries[1].rect.y);
        assert!(entries[0].rect.x < entries[1].rect.x);
        assert!(
            entries
                .iter()
                .all(|e| e.rect.bottom() <= caption.ctrl.position[1])
        );
        assert!(chat_rect(&ui.core, "chat").y >= caption.ctrl.position[1] + caption.ctrl.extent[1]);
    }
    #[test]
    fn voice_names_are_bounded_plain_text_and_can_be_hidden_by_a_hud_claim() {
        let mut ui = Ui::new(
            Rc::new(Pack::from_parts(UiPack::default(), Default::default())),
            UiConfig {
                size: (640, 480),
                scale: Some(1.0),
                platform: Platform::Windows,
            },
            Settings::default(),
        );
        ui.core.voice_speakers = (0..5)
            .map(|i| VoiceSpeaker {
                name: format!("<color:ff0000>Player{i}"),
                label: if i == 0 {
                    "Radio 1".into()
                } else {
                    String::new()
                },
                alpha: 0.5,
            })
            .collect();
        let mut v = View::new(&ctrl(
            "GuiControl",
            "GuiDefaultProfile",
            Rect::new(0, 0, 640, 480),
        ));
        add_voice_names(&mut v, &ui.core);
        let labels: Vec<_> = v
            .nodes
            .iter()
            .filter_map(|n| n.ctrl.text.as_deref())
            .collect();
        assert!(labels.iter().any(|t| t.contains("Player0 · Radio 1")));
        assert!(labels.contains(&"+2 speaking"));
        assert!(!labels.iter().any(|t| t.contains("Player3")));
        assert_eq!(voice_list_height(&ui.core), 18);
        let names: Vec<_> = v
            .nodes
            .iter()
            .filter(|n| n.ctrl.text.as_ref().is_some_and(|t| t.contains("Player")))
            .collect();
        assert_eq!(names[0].ctrl.position[1], names[1].ctrl.position[1]);
        assert!(names[0].ctrl.position[0] < names[1].ctrl.position[0]);
        assert!(
            v.nodes
                .iter()
                .any(|n| n.state.text_color.is_some_and(|c| c[3] == 127))
        );
        ui.core.hud_regions.push(crate::api::HudRegionDraw {
            region: bri_content::hud::Region::Voice,
            pixelated: false,
            items: vec![],
            basis: None,
            name_tags: None,
            speakers: None,
        });
        assert!(voice_style(&ui.core).is_none());
        assert_eq!(voice_list_height(&ui.core), 0);
    }
}
