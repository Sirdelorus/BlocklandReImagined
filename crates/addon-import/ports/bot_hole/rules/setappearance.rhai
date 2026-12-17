// A port of V21's Bot_Hole `AIPlayer::setAppearance` wrench output for this
// game. When a blockhead-hole brick spawns a bot, its SetAppearance row (aimed
// at the bot) gives that bot one of V21's looks: kinds 0 to 5 are fixed statue
// appearances, and kind 6 decodes the body and colour strings the map author
// typed into the wrench. The parts come out as this game's avatar-pack names;
// a part index past the end of a slot's list is its first entry (V21 clamps an
// unknown piece to none), and a face or decal the pack does not have falls
// back to the pack default on its own.

// The twelve part slots in the order V21's `updatebodyparts` takes them. The
// body string opens with the wrench's leading flag word (always "1"), so the
// twelve part indices sit at words 1 to 12, word 13 is the face and word 14 the
// decal - the same offsets V21's own custom path reads its face and decal from.
// The accent is the exception: V21 counts it within its hat's own allowed list,
// not this global one.
fn part_slots() { ["hat", "accent", "pack", "secondpack", "chest", "hip", "lleg", "rleg", "larm", "rarm", "lhand", "rhand"] }

// A digit char's value.
fn digit(c) {
    let d = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'];
    for i in 0..d.len() { if d[i] == c { return i; } }
    return 0;
}

// V21 `mFloor` of a body-part index word: the whole number it holds, or 0 when
// it is not one (an empty or non-numeric word floors to nothing).
fn part_index(word) {
    if word == "" { return 0; }
    let neg = false;
    let start = 0;
    if word.starts_with("-") { neg = true; start = 1; }
    let v = 0;
    for c in word.sub_string(start).chars() {
        if c < '0' || c > '9' { return 0; }
        v = v * 10 + digit(c);
    }
    if neg { -v } else { v }
}

// V21 `mFloat` of a colour word, clamped to the pack's 0 to 1 range: a number,
// or 0 when it is not one.
fn color_of(word) {
    let neg = false;
    let start = 0;
    if word.starts_with("-") { neg = true; start = 1; }
    let w = word.sub_string(start);
    let dot = w.index_of(".");
    let whole_s = if dot < 0 { w } else { w.sub_string(0, dot) };
    let frac_s = if dot < 0 { "" } else { w.sub_string(dot + 1) };
    let n = 0.0;
    for c in whole_s.chars() {
        if c < '0' || c > '9' { return 0.0; }
        n = n * 10.0 + digit(c);
    }
    if frac_s != "" {
        // The first fraction digit is tenths, so the scale starts at ten.
        let scale = 10.0;
        for c in frac_s.chars() {
            if c < '0' || c > '9' { return 0.0; }
            n += digit(c) / scale;
            scale *= 10.0;
        }
    }
    let v = if neg { -n } else { n };
    if v < 0.0 { 0.0 } else if v > 1.0 { 1.0 } else { v }
}

// The colour triple at index i of a word list ("r g b"), or () when the list is
// too short to hold it (V21's `hGetFourDigits` reads three words per slot).
fn triple(ws, i) {
    let a = 3 * i;
    if a + 2 >= ws.len() { return (); }
    [color_of(ws[a]), color_of(ws[a + 1]), color_of(ws[a + 2])]
}

// A string's space-separated words, empties dropped.
fn words(s) {
    let out = [];
    for w in s.split(" ") { if w != "" { out.push(w); } }
    return out;
}

// V21 part index -> the pack's name for it (out of range is the first entry).
fn part_name(choices, slot, i) {
    if !(slot in choices) { return "none"; }
    let list = choices[slot];
    if i < 0 || i >= list.len() { list[0] } else { list[i] }
}

// V21's applyBodyParts resolves the accent index within its hat's own allowed
// list - getWord($accentsAllowed[$hat[%client.hat]], %client.accent) - not the
// global one: an index past that list's end, or a hat with no such list at all,
// leaves the accent hidden (none here). The pack spells those lists in
// lowercase, so match on the lowercased hat name.
fn resolve_accent(choices, hat_name, idx) {
    let key = `accents.${hat_name.to_lower()}`;
    let allowed = if key in choices { choices[key] } else { [] };
    if idx >= 0 && idx < allowed.len() { return allowed[idx]; }
    return "none";
}

// One of V21's fixed statue looks by kind (0 to 5): its part indices.
fn fixed_parts() { [
    #{ "accent": 1, "chest": 0, "hat": 0, "hip": 0, "larm": 0, "lhand": 0, "lleg": 0, "pack": 0, "rarm": 0, "rhand": 0, "rleg": 0, "secondpack": 0 },
    #{ "accent": 1, "chest": 0, "hat": 0, "hip": 0, "larm": 0, "lhand": 0, "lleg": 0, "pack": 0, "rarm": 0, "rhand": 0, "rleg": 0, "secondpack": 0 },
    #{ "accent": 0, "chest": 0, "hat": 6, "hip": 0, "larm": 0, "lhand": 0, "lleg": 0, "pack": 0, "rarm": 0, "rhand": 0, "rleg": 0, "secondpack": 0 },
    #{ "accent": 0, "chest": 0, "hat": 0, "hip": 0, "larm": 0, "lhand": 0, "lleg": 0, "pack": 0, "rarm": 0, "rhand": 0, "rleg": 0, "secondpack": 0 },
    #{ "accent": 0, "chest": 0, "hat": 6, "hip": 0, "larm": 0, "lhand": 0, "lleg": 0, "pack": 0, "rarm": 0, "rhand": 0, "rleg": 0, "secondpack": 0 },
    #{ "accent": 1, "chest": 0, "hat": 0, "hip": 0, "larm": 0, "lhand": 0, "lleg": 0, "pack": 0, "rarm": 0, "rhand": 0, "rleg": 0, "secondpack": 0 },
] }

// The fixed looks' colours by kind: each slot's [r g b a], straight from V21.
fn fixed_colors() { [
    #{ "accent": [0.99, 0.96, 0, 0.7], "hat": [1, 1, 1, 1], "head": [1, 0.878, 0.611, 1], "hip": [0.2, 0, 0.8, 1], "larm": [0.9, 0, 0, 1], "lhand": [1, 0.878, 0.611, 1], "lleg": [0.2, 0, 0.8, 1], "pack": [0.2, 0, 0.8, 1], "rarm": [0.9, 0, 0, 1], "rhand": [1, 0.878, 0.611, 1], "rleg": [0.2, 0, 0.8, 1], "secondpack": [0, 0.435, 0.831, 1], "torso": [1, 1, 1, 1] },
    #{ "accent": [0.99, 0.96, 0, 0.7], "hat": [1, 1, 1, 1], "head": [1, 0.878, 0.611, 1], "hip": [0.392, 0.196, 0, 1], "larm": [1, 0.878, 0.611, 1], "lhand": [1, 0.878, 0.611, 1], "lleg": [1, 0.878, 0.611, 1], "pack": [0.2, 0, 0.8, 1], "rarm": [1, 0.878, 0.611, 1], "rhand": [1, 0.878, 0.611, 1], "rleg": [1, 0.878, 0.611, 1], "secondpack": [0, 0.435, 0.831, 1], "torso": [1, 0.878, 0.611, 1] },
    #{ "accent": [0.92549, 0.513726, 0.678431, 1], "hat": [0, 0.141, 0.333, 1], "head": [1, 0.878, 0.611, 1], "hip": [0.2, 0.2, 0.2, 1], "larm": [0, 0.141, 0.333, 1], "lhand": [1, 0.878, 0.611, 1], "lleg": [0.2, 0.2, 0.2, 1], "pack": [0, 1, 1, 1], "rarm": [0, 0.141, 0.333, 1], "rhand": [1, 0.878, 0.611, 1], "rleg": [0.2, 0.2, 0.2, 1], "secondpack": [0, 0.435, 0.831, 1], "torso": [0, 0.141, 0.333, 1] },
    #{ "accent": [0.92549, 0.513726, 0.678431, 1], "hat": [0, 0.141, 0.333, 1], "head": [1, 0.878, 0.611, 1], "hip": [0.2, 0.2, 0.2, 1], "larm": [0.901, 0.341, 0.078, 1], "lhand": [1, 0.878, 0.611, 1], "lleg": [0.2, 0.2, 0.2, 1], "pack": [0, 1, 1, 1], "rarm": [0.901, 0.341, 0.078, 1], "rhand": [1, 0.878, 0.611, 1], "rleg": [0.2, 0.2, 0.2, 1], "secondpack": [0, 0.435, 0.831, 1], "torso": [0.901, 0.341, 0.078, 1] },
    #{ "accent": [0.92549, 0.513726, 0.678431, 1], "hat": [0.785, 0.654, 0.373, 1], "head": [1, 0.878, 0.611, 1], "hip": [0.2, 0.2, 0.2, 1], "larm": [0.9, 0, 0, 1], "lhand": [1, 0.878, 0.611, 1], "lleg": [0.2, 0.2, 0.2, 1], "pack": [0, 1, 1, 1], "rarm": [0.785, 0.654, 0.373, 1], "rhand": [1, 0.878, 0.611, 1], "rleg": [0.2, 0.2, 0.2, 1], "secondpack": [0, 0.435, 0.831, 1], "torso": [0.785, 0.654, 0.373, 1] },
    #{ "accent": [0.99, 0.96, 0, 0.7], "hat": [1, 1, 1, 1], "head": [0.626, 0.71, 0.453, 1], "hip": [0, 0.141, 0.333, 1], "larm": [0.593, 0, 0, 1], "lhand": [0.626, 0.71, 0.453, 1], "lleg": [0, 0.141, 0.333, 1], "pack": [0.2, 0, 0.8, 1], "rarm": [0.593, 0, 0, 1], "rhand": [0.626, 0.71, 0.453, 1], "rleg": [0, 0.141, 0.333, 1], "secondpack": [0, 0.435, 0.831, 1], "torso": [0.75, 0.75, 0.75, 1] },
] }

fn fixed_face() { ["smiley", "smileyRedBeard2", "smileyRedBeard2", "memeBlockMongler", "smileyBlonde", "asciiTerror"] }
fn fixed_decal() { ["AAA-None", "AAA-None", "Mod-Police", "Mod-Prisoner", "Mod-Suit", "AAA-None"] }

// Apply one of the fixed looks (kind 0 to 5) to a player or bot.
fn apply_fixed(p, kind) {
    let choices = avatar_choices();
    let idxs = fixed_parts()[kind];
    let look = #{};
    for slot in part_slots() {
        look[slot] = part_name(choices, slot, idxs[slot]);
    }
    look.face = fixed_face()[kind];
    look.decal = fixed_decal()[kind];
    set_avatar_parts(p, look);
    set_avatar_colors(p, fixed_colors()[kind]);
}

// Decode V21's Custom (kind 6) body and colour strings onto a player or bot.
fn apply_custom(p, body, colorA, colorB) {
    let choices = avatar_choices();
    let bw = words(body);
    let aw = words(colorA);
    let bws = words(colorB);

    // Word 0 is the wrench's leading flag; words 1 to 12 are the part indices,
    // 13 the face and 14 the decal (V21 reads its face and decal from those same
    // offsets, which is what pins the part words behind the flag).
    let slots = part_slots();
    let look = #{};
    for i in 0..slots.len() {
        if slots[i] == "accent" { continue; } // resolved against its hat below
        let word = if i + 1 < bw.len() { bw[i + 1] } else { "" };
        look[slots[i]] = part_name(choices, slots[i], part_index(word));
    }
    // V21 counted the accent within its hat's own allowed list: a bot whose
    // word names an accent its hat cannot wear wears none.
    let ai = if 2 < bw.len() { bw[2] } else { "" };
    look["accent"] = resolve_accent(choices, look["hat"], part_index(ai));
    if 13 < bw.len() { look.face = bw[13]; }
    if 14 < bw.len() { look.decal = bw[14]; }
    set_avatar_parts(p, look);
    // The colour strings' layout, as V21's `servercmdupdatebodycolors` takes
    // them: A holds head, hat, pack, secondpack, chest and hip in its first six
    // triples, with the accent at a hardcoded seventh (V21's "hack": the accent
    // piece comes last since it carries transparency); B holds both legs, both
    // arms and both hands. Rhai passes maps by value, so a helper that "adds"
    // an entry would only mutate its own copy - build the map here instead.
    let colors = #{};
    let t = triple(aw, 0);
    if t != () { colors["head"] = t; }
    t = triple(aw, 1);
    if t != () { colors["hat"] = t; }
    t = triple(aw, 2);
    if t != () { colors["pack"] = t; }
    t = triple(aw, 3);
    if t != () { colors["secondpack"] = t; }
    t = triple(aw, 4);
    if t != () { colors["torso"] = t; }
    t = triple(aw, 5);
    if t != () { colors["hip"] = t; }
    t = triple(aw, 6);
    if t != () { colors["accent"] = t; }
    t = triple(bws, 0);
    if t != () { colors["lleg"] = t; }
    t = triple(bws, 1);
    if t != () { colors["rleg"] = t; }
    t = triple(bws, 2);
    if t != () { colors["larm"] = t; }
    t = triple(bws, 3);
    if t != () { colors["rarm"] = t; }
    t = triple(bws, 4);
    if t != () { colors["lhand"] = t; }
    t = triple(bws, 5);
    if t != () { colors["rhand"] = t; }
    if colors.len() > 0 { set_avatar_colors(p, colors); }
}

// V21's item datablock name (as the saves spell it) -> this game's image id
// for what that weapon carries in hand.
fn weapon_image(item) {
    let n = item.to_lower();
    if n == "sworditem" { return "v20.image.swordimage"; }
    if n == "gunitem" { return "v20.image.gunimage"; }
    if n == "wanditem" { return "v20.image.wandimage"; }
    if n == "wrenchitem" { return "v20.image.wrenchimage"; }
    if n == "spearitem" { return "v20.image.spearimage"; }
    if n == "bowitem" { return "v20.image.bowimage"; }
    if n == "rocketlauncheritem" { return "v20.image.rocketlauncherimage"; }
    if n == "akimbogunitem" { return "v20.image.akimbogunimage"; }
    return "";
}

// V21's `hShoot`: which of the held weapons actually fires a shot - and its
// cadence: how many ticks sit between one shot and the next while the bot stays
// engaged. The shot itself is whatever the bot holds - this game's weapon
// runtime runs the image's own Fire state (its animation, sound and projectile),
// as V21's setImageTrigger gave it. V21 scheduled four shots per 3 s window,
// but its engage chunk re-ran whenever the bot re-locked its target (alert
// calls, package paths), each time scheduling a fresh burst that only partly
// cancelled the last - in play the volleys overlapped and Karl fired roughly
// every third of a second, tuned in play to land a touch faster: this is the
// engaged rate, 36 ticks = 300 ms between shots. The spear keeps its special
// case: one charge-throw per full 3 s window.
// A melee tool or an empty hand carries no fire state - those clear the shoot
// state.
fn weapon_shot(item) {
    let n = item.to_lower();
    if n == "gunitem" { return 36; }
    if n == "bowitem" { return 36; }
    if n == "rocketlauncheritem" { return 36; }
    if n == "akimbogunitem" { return 36; }
    // V21's special case: the spear is a charge-throw weapon - one throw per
    // full tick window (3 s).
    if n == "spearitem" { return 360; }
    return ();
}

// V21's `AIPlayer::setWeapon` also set `%obj.hShoot = 1`: a ranged weapon in the
// hand arms the bot so its AI loop fires at whoever it aims at, and -1 or a
// melee tool clears that state. The image mount is unchanged; this only adds
// the shoot state V21's loop read.
fn set_armed(p, item) {
    let shot = weapon_shot(item);
    let a = get("armed");
    if a == () { a = #{}; }
    let k = `${p}`;
    if shot != () {
        // Ticks between shots while engaged: how its held weapon paces fire.
        a[k] = shot;
    } else {
        // Disarmed: rebuild without its key (this Rhai has no entry-delete).
        let keep = #{};
        for key in a.keys() { if key != k { keep[key] = a[key]; } }
        a = keep;
    }
    set("armed", a);
}

// V21's `AIPlayer::setWeapon`: the row's item becomes the image the bot holds
// in its hand; -1 (or nothing) puts whatever is held back. A ranged weapon also
// arms the bot to fire it, as V21's `%obj.hShoot` did.
fn apply_weapon(p, param) {
    let t = type_of(param);
    if t == "int" && param == -1 { unmount_image(p); set_armed(p, "-1"); return; }
    if t != "string" { return; }
    let n = param.to_lower();
    if n == "" || n == "-1" { unmount_image(p); set_armed(p, "-1"); return; }
    let image = weapon_image(param);
    if image != "" { mount_image(p, image); }
    set_armed(p, param);
}

// V21's getRandom: this game has no RNG of its own, so like the other
// Add-Ons' rules a draw is hashed from the world seed and the tick. Each
// call site passes its own cell (k) and the bot acted on, so one handler run
// gets several different draws and two bots in one tick get different ones.
fn rand_i(n, k, p) {
    if n <= 1 { return 0; }
    let h = hash3(seed(), tick() * 7919 + k, p + k * 104729, n);
    return (h * n).to_int();
}
fn rand_f(a, b, k, p) {
    if a >= b { return a; }
    let h = hash3(seed(), tick() * 7919 + k, p + k * 104729 + 5, 7);
    return a + h * (b - a);
}

// A push the minigame trust rules refuse from a player's Use press: the row
// that set it off runs with the pressing player as caller, who may not move
// another player inside a minigame. Queued here and carried out by on_tick,
// which has no caller (a package tick is server-side game logic, like the
// native wrench rows' own velocity ops). `hop` marks an upward push as V21's
// hJump: a movement-accepted hop whose flight plays the jump animation.
fn queue_push(p, x, y, z, hop) {
    let q = get("pushes");
    if q == () { q = #{}; }
    q[`${p}`] = [x, y, z, hop];
    set("pushes", q);
}

// V21's `AIPlayer::playGesture`: one of the hole-bot gestures by its wrench
// number. The numbers are createGestureList's order; 0 is Root.
fn play_gesture(p, g) {
    if g == 0 || g == 8 {
        // Root and headReset: back to the default thread (V21 also resets its
        // move and head triggers here).
        play_thread(p, 3, "root");
        return;
    }
    if g == 1 {
        // activateStuff: not in this port, and no track uses it.
        return;
    }
    if g >= 2 && g <= 6 {
        // V21's Ani_* wrench numbers start at 2 (activate2), so the first
        // two slots stay empty and seq[g] lines up with the number.
        let seq = ["", "", "activate2", "rotccw", "undo", "wrench", "talk"];
        play_thread(p, 3, seq[g]);
        return;
    }
    if g == 7 {
        // hRandomHeadTurn: a random head turn; this game has no head-angle
        // control, so the closest rig moves are a side or an up look.
        let seq = ["headside", "headup"][rand_i(2, 30, p)];
        play_thread(p, 3, seq);
        return;
    }
    if g == 9 {
        // attack: V21 fired its held image once with the weapon's own trigger - a
        // gun bot just shot (no swing thread). An unarmed bot does nothing visible
        // in V21 either, so it stays a no-op here.
        let a = get("armed");
        if a != () && `${p}` in a { gesture_shot(p); return; }
        return;
    }
    if g == 10 {
        // sit: V21's serverCmdSit; there are no seats here, so just the move.
        play_thread(p, 3, "sit");
        return;
    }
    if g == 11 {
        // setCrouching(1), and V21 leaves it crouched.
        set_crouched(p, true);
        return;
    }
    if g == 12 {
        // hJump(200): one standard hop - the engine's own jump speed, with
        // the jump animation like V21's movement-code hop.
        queue_push(p, 0.0, 12.0, 0.0, true);
        return;
    }
    if g == 13 {
        // hJet(2000): V21 jets for two seconds; a single stronger shove is
        // the closest one-shot this game has (no track uses it).
        queue_push(p, 0.0, 20.0, 0.0, false);
        return;
    }
    if g == 15 { emote(p, "v20.image.loveimage"); return; }
    if g == 16 { emote(p, "v20.image.hateimage"); return; }
    if g == 17 { emote(p, "v20.image.wtfimage"); return; }
    // 14 (alarm) and 18 (bricks): their V21 emote images are not in this
    // game's packs.
    if g == 19 { play_thread(p, 1, "armreadyright"); return; }
    if g == 20 { play_thread(p, 1, "armreadyboth"); return; }
    if g == 21 { play_thread(p, 1, "root"); return; }
}

// V21's colour pools for `AIPlayer::setRandomAppearance`, straight from the
// Add-On (the trans pool carries its own alphas).
fn skin_pool() {
    [[0.9, 0.9, 0], [0.392157, 0.196078, 0], [0.901961, 0.341176, 0.0784314], [1, 0.603922, 0.423529], [1, 0.878431, 0.611765], [0.956863, 0.878431, 0.784314], [0.672897, 0.327103, 0]]
}
fn bot_pool() {
    [[0.9, 0, 0], [0.9, 0.9, 0], [0.74902, 0.180392, 0.482353], [0.388235, 0, 0.117647], [0.133333, 0.270588, 0.270588], [0, 0.141176, 0.333333], [0.105882, 0.458824, 0.768627], [1, 1, 1], [0.0784314, 0.0784314, 0.0784314], [0.92549, 0.513726, 0.678431], [1, 0.603922, 0.423529], [0, 0.5, 0.25], [1, 0.878431, 0.611765], [0.956863, 0.878431, 0.784314], [0.784314, 0.921569, 0.490196], [0.541176, 0.698039, 0.552941], [0.560784, 0.929412, 0.960784], [0.698039, 0.662745, 0.905882], [0.878431, 0.560784, 0.956863], [0.2, 0, 0.8], [0.616822, 0.71028, 0.457944], [0.892523, 0.61215, 0.0794393], [0, 0, 0], [0.9, 0.9, 0.9], [0.75, 0.75, 0.75], [0.5, 0.5, 0.5], [0.2, 0.2, 0.2], [0.392157, 0.196078, 0], [0.901961, 0.341176, 0.0784314]]
}
fn trans_pool() {
    [[1, 1, 1, 0.25098], [0.667, 0, 0, 0.7], [1, 0.5, 0, 0.7], [0.99, 0.96, 0, 0.7], [0, 0.471, 0.196, 0.7], [0, 0.2, 0.64, 0.7], [0.596078, 0.160784, 0.392157, 0.698039], [0.55, 0.7, 1, 0.7], [0.85, 0.85, 0.85, 0.7], [0.1, 0.1, 0.1, 0.7]]
}
fn random_faces() {
    ["smiley", "asciiTerror", "smileyBlonde", "smileyCreepy", "smileyEvil1", "smileyEvil2", "smileyFemale1", "smileyOld", "smileyPirate1", "smileyPirate2", "smileyPirate3", "smileyRedBeard", "smileyRedBeard2"]
}
fn city_decals() {
    ["Mod-Army", "Mod-Police", "Mod-Suit", "Meme-Mongler", "Mod-DareDevil", "Mod-Pilot", "Mod-Prisoner", "AAA-None"]
}

// V21's `getRandomBotOffsetColor`: the colour darkened by a little random
// amount per channel, clamped to 0 to 1.
fn offset_color(c, p) {
    let out = [];
    for i in 0..3 {
        let v = c[i] - rand_f(0.0, 0.5, 40 + i, p);
        if v < 0.0 { v = 0.0; } else if v > 1.0 { v = 1.0; }
        out.push(v);
    }
    return out;
}

// V21's `getRandomBotPantsColor`: a random grey, or - one chance in four -
// the shirt darkened by a random amount.
fn pants_color(shirt, p) {
    if rand_i(4, 60, p) == 0 { return offset_color(shirt, p); }
    let v = rand_f(0.1, 1.0, 61, p);
    [v, v, v]
}

// V21's `AIPlayer::setRandomAppearance`: one of the hole-bot looks, random
// per call - City (0) or Space (1). Every part starts at its first entry,
// as V21 zeroes them out; a face or decal this pack lacks falls back to its
// own default, as SetAppearance's do.
fn apply_random(p, style) {
    let choices = avatar_choices();
    let skin = skin_pool()[rand_i(7, 0, p)];
    let shirt = bot_pool()[rand_i(29, 1, p)];
    let hatc = bot_pool()[rand_i(29, 2, p)];
    let packc = bot_pool()[rand_i(29, 3, p)];
    let accentc = bot_pool()[rand_i(29, 4, p)];
    let pants = pants_color(shirt, p);
    let shoes = pants;
    let hand = skin;
    let hat_i = 0;
    let pack_i = 0;
    let accent_i = 0;
    let decal = "AAA-None";
    let face = random_faces()[rand_i(13, 5, p)];
    if style == 0 {
        // City: a random decal and one of V21's four hats.
        decal = city_decals()[rand_i(8, 6, p)];
        hat_i = [4, 6, 7, 0][rand_i(4, 7, p)];
    } else {
        // Space: the NASA decals, pack and hat fixed by V21, and colours
        // derived from the shirt instead of drawn at random.
        decal = ["AAA-None", "Space-Nasa", "Space-New", "space-Old"][rand_i(4, 8, p)];
        pack_i = 6;
        hat_i = 1;
        hatc = offset_color(shirt, p);
        packc = hatc;
        hand = packc;
        pants = offset_color(shirt, p);
        shoes = pants;
        accent_i = 1;
        accentc = trans_pool()[rand_i(10, 9, p)];
    }
    let look = #{};
    for slot in part_slots() {
        look[slot] = part_name(choices, slot, 0);
    }
    look.hat = part_name(choices, "hat", hat_i);
    look.pack = part_name(choices, "pack", pack_i);
    // As in V21 the index counts within the drawn hat's own allowed list - a
    // space bot's helmet takes its visor from there.
    look.accent = resolve_accent(choices, look.hat, accent_i);
    look.face = face;
    look.decal = decal;
    set_avatar_parts(p, look);
    let colors = #{};
    colors["head"] = skin;
    colors["hat"] = hatc;
    colors["torso"] = shirt;
    colors["pack"] = packc;
    // V21's second-pack colour is fixed for every random bot.
    colors["secondpack"] = [0.0, 0.435, 0.831];
    colors["larm"] = shirt;
    colors["rarm"] = shirt;
    colors["lhand"] = hand;
    colors["rhand"] = hand;
    colors["hip"] = pants;
    colors["lleg"] = shoes;
    colors["rleg"] = shoes;
    colors["accent"] = accentc;
    set_avatar_colors(p, colors);
}

// ---- V21's interaction and movement events (GoTo / LookAt / reach) --------

// One of a space-separated name list at random, resolved to a brick by its
// name; () when none resolve. `k` is this call site's rand cell. V21's
// hReturnNamedBrick looked the word up as "_" @ word (map authors typed the
// name without its underscore), so try the plain form first and fall back to
// that one.
fn named_brick(names, k, p) {
    let ws = words(names);
    if ws.len() == 0 { return (); }
    let pick = ws[rand_i(ws.len(), k, p)];
    let b = brick_by_name(pick);
    if b == () { b = brick_by_name("_" + pick) }
    if b == () { return (); }
    return b;
}

// Distance from a point to a brick's bounding box (its nearest face), so a bot
// counts as "reached" when it stops at the edge of any-sized brick.
fn dist_to_brick(px, py, pz, b) {
    let lo = b.min;
    let hi = b.max;
    let dx = 0.0; if px < lo[0] { dx = lo[0] - px } else if px > hi[0] { dx = px - hi[0] }
    let dy = 0.0; if py < lo[1] { dy = lo[1] - py } else if py > hi[1] { dy = py - hi[1] }
    let dz = 0.0; if pz < lo[2] { dz = lo[2] - pz } else if pz > hi[2] { dz = pz - hi[2] }
    return (dx * dx + dy * dy + dz * dz).sqrt();
}

// The nearest living player to a bot, by body centre; () when there is none.
fn nearest_player(p) {
    let me = player(p);
    if me == () { return (); }
    let best = ();
    let bestd = 1e9;
    for pl in players() {
        if pl.health <= 0 { continue; }
        let dx = pl.cx - me.cx;
        let dy = pl.cy - me.cy;
        let dz = pl.cz - me.cz;
        let d2 = dx * dx + dy * dy + dz * dz;
        if d2 < bestd { bestd = d2; best = pl.id; }
    }
    return best;
}

// Store or clear a bot's shoot target - V21's aim object its loop fired at.
fn set_aim(p, target) {
    let m = get("aim");
    if m == () { m = #{}; }
    m[`${p}`] = target;
    set("aim", m);
}
fn clear_aim(p) {
    let k = `${p}`;
    let m = get("aim");
    // No entry-delete in this Rhai: rebuild without its key.
    if m != () && k in m {
        let keep = #{};
        for key in m.keys() { if key != k { keep[key] = m[key]; } }
        set("aim", keep);
    }
}

// V21's `AIPlayer::lookAtPlayer`: 0 Clear, 1 Activator (the player who set the
// row off), 2 Closest, 3 Reset. A hold toward a player keeps turning the bot to
// it, as V21's continuous aim did; like look_at_brick it holds the bot still,
// since hole bots were unpowered statues while they aimed. The target is also
// stored so an armed bot (V21's `hShoot`) fires at whoever it looks at.
fn look_at_player(p, mode, info) {
    if mode == 0 { set_bot_facing(p, ()); clear_aim(p); return; }
    if mode == 1 {
        let c = info.client;
        if c != () { rest_bot(p, true); set_bot_facing(p, `player:${c}`); set_aim(p, c); return; }
        // No activator (e.g. fired by onBotSpawn): fall back to the closest.
        let n = nearest_player(p);
        if n != () { rest_bot(p, true); set_bot_facing(p, `player:${n}`); set_aim(p, n); } else { set_bot_facing(p, ()); clear_aim(p); }
        return;
    }
    if mode == 2 {
        let n = nearest_player(p);
        if n != () { rest_bot(p, true); set_bot_facing(p, `player:${n}`); set_aim(p, n); } else { set_bot_facing(p, ()); clear_aim(p); }
        return;
    }
    // Reset: release the hold so it faces its own idle direction again.
    set_bot_facing(p, ());
    clear_aim(p);
}

// V21's `AIPlayer::lookAtBrick`: one of the named bricks at random, faced as a
// fixed point (V21's static aim location). Hole bots were unpowered statues
// while they aimed; hold this one still too so the facing sticks on a bot its
// map has not powered off.
fn look_at_brick(p, names) {
    let b = named_brick(names, 70, p);
    if b == () { return; }
    rest_bot(p, true);
    set_bot_facing(p, [b.x, b.y + 0.5, b.z]);
}

// V21's `AIPlayer::goToBrick`: wake the bot and walk it to one of the named
// bricks at random; when it gets there, on_tick fires onBotReachBrick at the
// brick it reached - V21 fired the event on %lastBrick, the path target itself
// (packages.cs), which is where maps like Harbor wire their send-back rows.
fn go_to_brick(p, names, brick_id) {
    let b = named_brick(names, 71, p);
    if b == () { return; }
    rest_bot(p, false);
    bot_intent(p, #{ guard: [b.x, b.y + 0.3, b.z], radius: 2 });
    let g = get("goto");
    if g == () { g = #{}; }
    g[`${p}`] = #{ brick: brick_id, target: b.id };
    set("goto", g);
}

// V21's `AIPlayer::setRunSpeed`: 0.2 to 1 of the bot's normal run speed.
fn set_run_speed(p, v) {
    if v < 0.2 { v = 0.2 } else if v > 1.0 { v = 1.0 };
    set_speed_scale(p, v);
}

// The distance between two points (an armed bot's shoot-range test).
fn dist3(ax, ay, az, bx, by, bz) {
    let dx = ax - bx;
    let dy = ay - by;
    let dz = az - bz;
    return (dx * dx + dy * dy + dz * dz).sqrt();
}

// A unit vector from one point to another: the direction a shot flies. When the
// two points coincide it fires straight up, so an armed bot never aims at zero.
fn aim_dir(ox, oy, oz, tx, ty, tz) {
    let dx = tx - ox;
    let dy = ty - oy;
    let dz = tz - oz;
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    if len <= 0.001 { return [0.0, 1.0, 0.0]; }
    return [dx / len, dy / len, dz / len];
}

// The target an armed bot shoots at: whoever it was aimed at (V21's aim object),
// or the closest living player when that aim is gone - V21 re-resolved its target
// every loop, so a dead or left activator never silenced the bot; it simply turned
// on whoever else was around. () only when there is truly nothing to shoot at.
fn shoot_target(bot) {
    let m = get("aim");
    if m != () && `${bot}` in m {
        let t = player(m[`${bot}`]);
        if t != () && t.alive { return t.id; }
    }
    let n = nearest_player(bot);
    if n != () { return n; }
    return ();
}

// V21's `setImageTrigger(0, 1)` on whatever a bot holds: send its image to its
// Fire state - this game's weapon runtime then runs that state's own animation,
// sound and projectile, as a player's shot does. A bot still inside that state
// would replay it if triggered again (the runtime enters the state afresh), so a
// fresh trigger waits out one full fire-to-ready cycle after its last - V21's
// Fire states refused new triggers while they played. True when it fired.
fn trigger_fire(p) {
    let now = tick();
    let v = get("volley");
    if v != () && `${p}` in v && now < v[`${p}`][0] { return false; }
    try { set_image_state(p, "fire"); } catch (err) { return false; }
    let m = get("volley");
    if m == () { m = #{}; }
    m[`${p}`] = [now + 30, 0];
    set("volley", m);
    return true;
}

// V21's attack gesture (`setImageTrigger(0,1)` on whatever is held): for a ranged
// weapon that is one extra shot toward whoever the bot aims at - no swing thread,
// as the gun's own trigger played in V21.
fn gesture_shot(p) {
    let a = get("armed");
    if a == () || `${p}` !in a { return; }
    let me = player(p);
    if me == () || !me.alive { return; }
    let t = shoot_target(p);
    if t == () { return; }
    let tp = player(t);
    if tp == () || !tp.alive { return; }
    if dist3(me.cx, me.cy + 0.6, me.cz, tp.cx, tp.cy + 0.3, tp.cz) > 60.0 { return; }
    trigger_fire(p);
}

// V21's hole-bot AI loop fired its held weapon at its aim target while
// `%obj.hShoot` was set: shot after shot at the weapon's own spacing, only while
// the target lived, stayed in range and stayed in sight. This is that loop for
// this game's armed bots. It runs on every
// package tick (no caller here, so the trust rules do not refuse the shots) and
// credits each shot to the bot itself, as V21 credited them - which lets a hole
// bot hurt whoever its map arms it against, inside a minigame with weapon damage.
fn shoot_armed() {
    let a = get("armed");
    if a == () || a.len() == 0 { return; }
    let now = tick();
    let keep = #{};
    // Per bot: [tick of its next allowed shot, unused - kept for trigger_fire].
    let volley = get("volley");
    if volley == () { volley = #{}; }
    // Bots whose facing this loop holds on a target (see below), so a disarmed
    // or gone one has its hold released.
    let track = get("track");
    if track == () { track = #{}; }
    for key in a.keys() {
        let bot = parse_int(key);
        let me = player(bot);
        if me == () || !me.alive { continue; }   // gone or dead: drop its arm state
        let shot = a[key];
        let t = shoot_target(bot);
        if t == () { keep[key] = shot; continue; }
        let tp = player(t);
        if tp == () || !tp.alive { keep[key] = shot; continue; }
        // Cadence: while its target lives, stays in reach and stays in sight the
        // bot keeps firing at its weapon's own spacing (V21's engaged rate - see
        // weapon_shot). A bot with no entry yet fires at once.
        let v = if key in volley { volley[key] } else { [now, 0] };
        if now < v[0] { keep[key] = shot; continue; }
        // Range and line of sight gate every shot: out of reach or behind a
        // brick the bot holds fire until one clears. The ray blocks on bricks
        // alone - V21's mask was bricks and interiors, so players, bots and
        // movers never held its shots - and the bot itself is ignored.
        if dist3(me.cx, me.cy, me.cz, tp.cx, tp.cy, tp.cz) > 60.0 { keep[key] = shot; continue; }
        let dir = aim_dir(me.cx, me.cy + 0.6, me.cz, tp.cx, tp.cy + 0.3, tp.cz);
        let d = dist3(me.cx, me.cy + 0.6, me.cz, tp.cx, tp.cy + 0.3, tp.cz);
        if d > 0.1 && d < 1999.0 {
            try {
                let hit = raycast([me.cx, me.cy + 0.6, me.cz], dir, d, bot);
                if hit != () && hit.kind == "brick" { keep[key] = shot; continue; }
            } catch (err) {
                // A refused ray (a spent budget, an edge case) is not worth holding
                // the weapon for: fire as before.
            }
        }
        // V21 aimed before every shot (`hShootAim`): hold the bot's facing on its
        // target so shots fly at it, not wherever the walk last turned it. The
        // engine re-resolves the object each tick and tracks a moving one; the
        // hold is released below when the bot stops being armed.
        set_bot_facing(bot, `player:${t}`);
        track[key] = 1;
        // V21's setImageTrigger(0, 1): its held image's own Fire state - animation,
        // sound and projectile all from the pack.
        if !trigger_fire(bot) { keep[key] = shot; continue; }
        v[0] = now + shot;
        volley[key] = v;
        keep[key] = shot;
    }
    set("armed", keep);
    set("volley", volley);
    // Release the facing hold of bots no longer armed (disarmed, dead or gone),
    // so a once-armed statue stops staring at whoever it last shot at. A bot
    // that is gone entirely is skipped: the engine refuses ops on ids it no
    // longer knows, and there is no hold left to release anyway.
    let tk = #{};
    for key in track.keys() {
        if key in keep {
            tk[key] = 1;
        } else {
            let b = parse_int(key);
            if player(b) != () { set_bot_facing(b, ()); }
        }
    }
    if tk.len() != track.len() { set("track", tk); }
    // Drop aim/cadence entries for bots that are gone, so a long session does not
    // keep keys for respawns that took new numbers. A live bot keeps its entry; the
    // map is only rewritten when something was actually dropped.
    let am = get("aim");
    if am != () && am.len() > 0 {
        let ak = #{};
        for key in am.keys() { if player(parse_int(key)) != () { ak[key] = am[key]; } }
        if ak.len() < am.len() { set("aim", ak); }
    }
    let vs2 = get("volley");
    if vs2 != () && vs2.len() > 0 {
        let vk = #{};
        for key in vs2.keys() { if player(parse_int(key)) != () { vk[key] = vs2[key]; } }
        if vk.len() < vs2.len() { set("volley", vk); }
    }
}

// Each tick: carry out queued gesture pushes (no caller here, so the trust rules do
// not refuse them), settle any GoToBrick that has arrived at its brick (firing the
// hole's onBotReachBrick rows once), then let armed bots fire.
fn on_tick() {
    let q = get("pushes");
    if q != () && q.len() > 0 {
        for key in q.keys() {
            if player(parse_int(key)) != () {
                let v = q[key];
                if v.len() > 3 {
                    push(`player:${key}`, v[0], v[1], v[2], (), v[3]);
                } else {
                    push(`player:${key}`, v[0], v[1], v[2], ());
                }
            }
        }
        set("pushes", #{});
    }
    let g = get("goto");
    if g != () && g.len() > 0 {
        let keep = #{};
        for key in g.keys() {
            let e = g[key];
            let b = player(parse_int(key));
            if b == () { continue; }
            let t = brick(e.target);
            if t == () { continue; }
            if dist_to_brick(b.cx, b.cy, b.cz, t) < 2.0 {
                // V21 fired on the reached brick (%lastBrick), not the one
                // whose GoToBrick row sent it here.
                fire_brick_input(e.target, "onBotReachBrick");
                continue;
            }
            keep[key] = e;
        }
        set("goto", keep);
    }
    shoot_armed();
}

fn on_brick_output(output, target, params, info) {
    if player(target) == () { return; }
    if output == "SetAppearance" {
        let kind = params[0]; // the List choice arrives as its number
        if kind >= 0 && kind <= 5 {
            apply_fixed(target, kind);
        } else {
            let body = if params.len() > 1 { params[1] } else { "" };
            let ca = if params.len() > 2 { params[2] } else { "" };
            let cb = if params.len() > 3 { params[3] } else { "" };
            apply_custom(target, body, ca, cb);
        }
        // V21's hole bots are silent statues; keep their name tags hidden too.
        set_nametag_visible(target, false);
    } else if output == "SetWeapon" {
        let item = if params.len() > 0 { params[0] } else { -1 };
        apply_weapon(target, item);
    } else if output == "PlayGesture" {
        let g = if params.len() > 0 { params[0] } else { 0 };
        play_gesture(target, g);
    } else if output == "SetIdleBehavior" {
        // V21's idle flavor (random anims, emotes, looks or chatter while the
        // bot idles): this game's bots have no such per-bot state - their own
        // AI decides what an idle bot does - so the row is accepted and left
        // to that.
    } else if output == "SetRandomAppearance" {
        let style = if params.len() > 0 { params[0] } else { 0 };
        apply_random(target, style);
        // Like SetAppearance's bots: hole bots keep their name tags hidden.
        set_nametag_visible(target, false);
    } else if output == "LookAtPlayer" {
        let mode = if params.len() > 0 { params[0] } else { 0 };
        look_at_player(target, mode, info);
    } else if output == "LookAtBrick" {
        let names = if params.len() > 0 { params[0] } else { "" };
        look_at_brick(target, names);
    } else if output == "GoToBrick" {
        let names = if params.len() > 0 { params[0] } else { "" };
        go_to_brick(target, names, info.brick);
    } else if output == "SetRunSpeed" {
        let v = if params.len() > 0 { params[0] } else { 1.0 };
        set_run_speed(target, v);
    } else if output == "SetActivateDirection" {
        // V21's activation facing (Both/Front/Back). Stored for completeness; the
        // engine's onBotActivated reach test already covers Both and Front, and no
        // current map sets Back.
        let d = if params.len() > 0 { params[0] } else { 0 };
        let a = get("actdir");
        if a == () { a = #{}; }
        a[`${info.brick}`] = d;
        set("actdir", a);
    }
    // SetBotTeam (V21's hole-bot team list), setBotType and DropItem are
    // accepted but left as no-ops: hole bots here have no V21 team/type/drop
    // equivalents, and setBotType's rows aim at named bricks, which the guard
    // above already skips. They stay declared so the maps' rows validate.
    // End in a bare return: this handler must answer with nothing. Every
    // engine op above leaks its INT result into Rhai, so the last expression
    // would otherwise be that INT - read as an answer made of none of this
    // Add-On's brick inputs, which rejects the whole call and discards the
    // avatar ops it pushed.
    return;
}
