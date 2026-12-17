// Treasure Chest — the classic findable-chest Add-On (Eric Hartman) as
// host rules. The engine's stock chest bricks are the content; these rules
// take every click on them, as the original Add-On's OnActivate override
// did, and keep the found counts the way its registry did: a chest counts
// once per brick for whoever opens it, and a chest that is removed leaves
// every connected player's found list, so a new map starts fresh.

fn c3() { "\uE003" }
fn c0() { "\uE000" }
fn c6() { "\uE006" }

fn closed_kind() { "v20/brick/bricktreasurechestdata" }
fn open_kind() { "v20/brick/bricktreasurechestopendata" }

// Every standing chest, open or closed, lowest id first. The original's
// registry walked chests in plant order; ids are the stable stand-in, and
// a chest appears exactly once whatever state it is in.
fn standing_chests() {
    let closed = bricks(closed_kind());
    let open = bricks(open_kind());
    let out = [];
    let i = 0;
    let j = 0;
    while i < closed.len() && j < open.len() {
        if closed[i].id <= open[j].id {
            out.push(closed[i]);
            i += 1;
        } else {
            out.push(open[j]);
            j += 1;
        }
    }
    while i < closed.len() {
        out.push(closed[i]);
        i += 1;
    }
    while j < open.len() {
        out.push(open[j]);
        j += 1;
    }
    out
}

fn total_chests() { bricks(closed_kind()).len() + bricks(open_kind()).len() }

fn found_of(p) {
    let found = get_player(p, "found");
    if found == () { [] } else { found }
}

// A click on a chest brick: both kinds are taken (true), as the original's
// OnActivate override took every chest brick's click. The engine never
// asks for a bot's; a real player always has a view.
fn on_brick_activate(p, id, info) {
    let me = player(p);
    if me == () {
        return false;
    }
    if info.brick.kind == open_kind() {
        // An open chest swallows the click: no print, no rows, no sound.
        return true;
    }
    let found = found_of(p);
    let total = total_chests();
    for f in found {
        if f == id {
            // Found before: the print only — no open, no count, no reward
            // row, as the original's else branch did.
            bottom_print(
                p,
                `${c3()}You already opened this treasure chest (${found.len()} / ${total} found)`,
                2.0
            );
            return true;
        }
    }
    // A first find: open for two seconds, count it, then tell the finder.
    found.push(id);
    set_player(p, "found", found);
    let closing = get("closing");
    if closing == () {
        closing = #{};
    }
    closing[`${id}`] = tick() + 240;
    set("closing", closing);
    set_brick_definition(id, open_kind());
    // The win star the original's emote played at the finder's eye.
    let look = [me.lx, me.ly, me.lz];
    let len = (look[0] * look[0] + look[1] * look[1] + look[2] * look[2]).sqrt();
    let dir =
        if len < 0.0001 { [0.0, 0.0, 1.0] } else { [look[0] / len, look[1] / len, look[2] / len] };
    effect_at("WinStarExplosion", [me.ex, me.ey, me.ez], dir, me.scale);
    let text = if found.len() >= total && total == 1 {
        `${c3()}You have found the treasure chest!`
    } else if found.len() >= total {
        // The server hears the finder, as the engine's native victory did;
        // the original's own spam guard was dead code (a case typo), and
        // the port follows the native.
        broadcast(
            `${c3()}${me.name}${c0()} found all ${c6()}${total}${c0()} treasure chests!`
        );
        `${c3()}You have found all ${total} treasure chests!`
    } else {
        `${c3()}You have found ${found.len()} / ${total} treasure chests!`
    };
    bottom_print(p, text, 2.0);
    // The brick's own onActivate rows — the reward sound the engine added
    // when it was planted — run as theirs, as Parent::OnActivate did.
    fire_brick_input(id, "onActivate", p);
    true
}

// A chest the rules opened closes again two seconds up, with the plant
// sound the engine's own close cue plays. A chest that is gone — or no
// longer open — leaves the schedule.
fn on_tick() {
    let closing = get("closing");
    if closing == () {
        return;
    }
    let now = tick();
    let due = [];
    for key in closing.keys() {
        if now >= closing[key] {
            due.push(key);
        }
    }
    if due.is_empty() {
        return;
    }
    for key in due {
        closing.remove(key);
        let b = brick(parse_int(key));
        if b == () || b.kind != open_kind() {
            continue;
        }
        set_brick_definition(b.id, closed_kind());
        sound_at("v20/sound/brickplant", b.x, b.y, b.z);
    }
    set("closing", closing);
}

// A removed chest leaves every connected player's found list and the
// close schedule, as the original's unRegisterTreasureChest did. The
// rules' own closed-to-open swap hears a removed+planted pair for the same
// brick; that brick is still standing, so only a true removal prunes.
fn on_brick(event, id, by, info) {
    if event != "removed" {
        return;
    }
    if brick(id) != () {
        return;
    }
    let key = `${id}`;
    let closing = get("closing");
    if closing != () && key in closing {
        closing.remove(key);
        set("closing", closing);
    }
    for p in players() {
        let found = get_player(p.id, "found");
        if found == () {
            continue;
        }
        let kept = [];
        let dropped = false;
        for f in found {
            if f == id {
                dropped = true;
            } else {
                kept.push(f);
            }
        }
        if dropped {
            set_player(p.id, "found", kept);
        }
    }
}

// /treasurestatus: how many chests this player has found, even dead.
fn cmd_treasurestatus(p) {
    let found = found_of(p).len();
    let total = total_chests();
    let text = if total == 1 {
        if found >= 1 {
            `${c3()}You already found the treasure chest`
        } else {
            `${c3()}You haven't found the treasure chest yet`
        }
    } else if found >= total {
        `${c3()}You have found all ${total} treasure chests!`
    } else {
        `${c3()}You have found ${found} of ${total} treasure chests!`
    };
    bottom_print(p, text, 2.0);
}

// /nextchest [n]: an admin's tour of the standing chests; the number sets
// where the tour starts. The cursor walks the chests and wraps, as the
// original's did.
fn cmd_nextchest(p, arg) {
    let chests = standing_chests();
    let total = chests.len();
    if total == 0 {
        // The original also fell through to an internal error line here;
        // the tour simply ends.
        tell(p, "There aren't any treasure chests");
        return;
    }
    let me = player(p);
    let cursor = get_player(p, "cursor");
    if cursor == () {
        cursor = 0;
    }
    if arg != "" {
        try {
            let n = parse_float(arg).floor();
            cursor = if n < 0.0 { 0 } else { n.to_int() };
        } catch {
            cursor = 0;
        }
    }
    if cursor >= total {
        cursor = 0;
    }
    let b = chests[cursor];
    set_player(p, "cursor", cursor + 1);
    bottom_print(p, `Chest ${cursor} / ${total}`, 3.0);
    if me.alive {
        // The original set the control object to the chest's transform;
        // the engine moves only the living, so a dead admin only reads.
        teleport(p, b.x, b.y, b.z, -b.turns * 1.5707963267948966);
    }
}
