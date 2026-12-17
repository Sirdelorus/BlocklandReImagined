//! The virtualized far sun shadow: a world-anchored grid of cells, each
//! resident cell holding one page - a tile of the shadow map's far layer
//! packed by [`crate::shadow`]'s tile machinery. A receiver's page is a
//! pure function of its world position ([`far_cell_of`]), so coverage
//! cannot move with the eye or the sun; density is uniform because every
//! page fits its own cell. Two grids share the pool: static content pages
//! on the fine [`FAR_CELL`] grid, and the ground - whose terrain selection
//! runs out to the fog's end and would want hundreds of fine cells - on a
//! coarse [`FAR_CELL_COARSE`] grid with a reserved share of the pages, so
//! distant ground keeps casting shadows instead of piling up wants no
//! budget can page. See the progress document
//! `2026-12-06-shadow-virtual-far.md` for the research basis and limits.

use bri_console::Clamp;
use glam::{Mat4, Vec2, Vec3};

/// World units per fine grid cell edge (XZ plane): the static content's
/// tier.
pub const FAR_CELL: f32 = 128.0;
/// World units per coarse grid cell edge (XZ plane): the ground's tier.
/// Four times the fine cell, so one 256^2 page carries 512^2 of ground -
/// ~2.9 world units per texel at the diagonal square fit. Building-sized
/// casters keep above one texel there and read as soft, present shadows;
/// at the old 1024 (~5.8 u/texel) brick-sized casters on distant ground
/// fell below one texel and diluted to lit - and the whole-map box this
/// tier replaced was finer than that on small maps, so distant shadows
/// vanished against it. A terrain selection out to the fog's end still fits
/// a bounded want set (see [`FAR_GROUND_DISTANCE`]).
pub const FAR_CELL_COARSE: f32 = 512.0;
/// Static content closer than this to the eye goes on the fine tier; beyond
/// it, statics join the coarse tier. The sun cascades already cover the
/// near range (out to their last split, ~320 units at ShadowQuality BEST),
/// so fine pages only add value just past cascade reach; distant statics
/// take coarse pages - lower quality, but they never vanish.
pub const FAR_FINE_DISTANCE: f32 = 512.0;
/// Ground coverage radius for repeating (infinite) fields: the eye-following
/// tile selection only runs to the fog's end, so the coverage boundary rides
/// with the eye. Want coarse cells out to this radius instead, so the
/// boundary sits past visible distance and hides in fog. The radius is a
/// whole number of 512-unit cells, so the square is always 9x9 - 81 wants -
/// against the 48-page coarse budget (what the fine tier's quarter-cap
/// leaves): [`FarTiles::assign`] pages the nearest by centre distance, so
/// coverage rides as a ~2000-unit disc around the eye and the square's
/// corners (to ~2900 out diagonally) fall to the fallback. The disc's edge
/// sits at or past the fog's end on most stock maps (Bedroom's ends
/// ~1500-2000), so the boundary hides in it.
pub const FAR_GROUND_DISTANCE: f32 = 2048.0;
/// The grid levels: the fine tier (static content) and the coarse tier
/// (ground). A cell's level is part of its identity - the same `(x, z)` on
/// the two grids are different places.
pub const FAR_FINE: u8 = 0;
pub const FAR_COARSE: u8 = 1;
/// Most resident pages at once: the receiver's page table length (the
/// lookup index holds that many keys in 128 slots, at most half full).
/// 64 x 256^2 x 4 B matches a single 2048^2 far layer's memory
/// exactly. A tier's layer holds `(resolution / FAR_PAGE_TEXELS)^2` tiles,
/// and that count is the capacity actually used (16 at 1024): the far layer
/// never grows, so lower qualities simply page less.
pub const MAX_FAR_PAGES: usize = 64;
/// Texels across one page slice.
pub const FAR_PAGE_TEXELS: u32 = 256;
/// Pages redrawn per frame while content changes (a step of the latched
/// sun redraws all: mixing page matrices across neighbours would seam).
pub const FAR_REDRAW_BUDGET: usize = 8;
/// How far the live sun must move, in degrees, before the far grid's
/// latched sun steps to it ([`latch_far_sun`]). A day cycle turns the sun
/// every frame - [`crate::kept_shadows`] degrades to drawing directly for
/// the same reason - and a bit-exact version bump would redraw every
/// resident page every frame, emptying the cache exactly when it should
/// pay off. Latching bounds the far shadows' direction error to the step:
/// at the coarse tier's ~2.9 world units per texel it moves a shadow edge
/// under one texel for casters up to ~80 units tall, and a redraw-all
/// burst lands once per step instead of every frame (the default 300-second
/// day turns the sun ~1.2°/s, so a burst every ~1.7 s). The fine tier
/// (~0.7 units per texel) can show a tall caster's shadow edge stepping a
/// few texels at each burst; if that shows in play, lower the step - the
/// burst rate scales with it.
pub const FAR_SUN_LATCH_DEGREES: f32 = 2.0;
/// The fine tier's cap as a share of the pool: statics get at most a quarter
/// of the pages, so the ground tier keeps at least three quarters - the
/// ground's want set at 512-unit cells (a 9x9 square of 81 cells out to
/// [`FAR_GROUND_DISTANCE`]) pages its nearest cells only against a budget
/// that large (48 of 81 rides as a ~2000-unit disc, at or past the fog's
/// end on most stock maps; a half-share's 32 shrinks it to ~1600, inside
/// the visible ground wherever the fog runs long), and a ground cell
/// without a page drops every shadow on its 512-by-512 units of ground.
/// The cap's cost lands where the cascades already reach: statics within
/// `FAR_FINE_DISTANCE` (512 units) of the eye want fine pages, but the sun
/// cascades cover 0-320 units anyway, and the fine tier's nearest pages
/// stay sharp. Distant statics beyond `FAR_FINE_DISTANCE` take coarse
/// pages - lower quality, but they never vanish.
const FAR_FINE_CAP_SHARE: usize = 4;
/// A candidate must be strictly a class better, or this much closer, to
/// evict a resident cell - pages stay put while the eye merely wanders.
const FAR_EVICT_HYSTERESIS: f32 = 1.25;
/// Cells one extent may contribute before it is skipped: only pathological
/// (whole-virtual-world) extents could reach this.
pub(crate) const FAR_WANTED_CAP: usize = 16 * 1024;

/// The far grid's sun: `live` once it has moved further than
/// [`FAR_SUN_LATCH_DEGREES`] from `latched`, `latched` while it stays
/// within the step. Either end degenerate (zero length) takes `live`, so
/// the first frame and a vanished sun follow rather than latch. The step
/// is what [`crate::shadow`]'s far-page redraw keys on: a step redraws
/// every resident page at once (neighbours must not mix suns), no step
/// redraws nothing.
pub fn latch_far_sun(latched: Vec3, live: Vec3) -> Vec3 {
    if latched.length_squared() < f32::EPSILON || live.length_squared() < f32::EPSILON {
        return live;
    }
    let cos = latched.dot(live) / (latched.length() * live.length());
    let angle = cos.clamped(-1.0, 1.0).acos();
    if angle > FAR_SUN_LATCH_DEGREES.to_radians() {
        live
    } else {
        latched
    }
}

/// The receiver's page-lookup index: an open-addressing hash over the
/// frame's drawn pages. The receiver's fragment used to scan the whole
/// page table linearly - up to 64 reads of 96-byte entries - while
/// v0.4.7's whole-map fit answered every far fragment with one O(1)
/// uniform lookup, and paging should not tax every distant fragment
/// with a scan. The index restores that class of cost:
/// [`far_index_slot`] maps a `(cell, level)` to a start slot, linear
/// probing walks at most [`FAR_INDEX_PROBE_CAP`] 16-byte entries, and
/// the full page record is read only on a match. 128 slots hold the
/// 64-page maximum at a load factor of at most one half.
pub const FAR_INDEX_SLOTS: usize = 128;
/// The `slot` value marking an unused index entry. A probe stops at the
/// first empty slot: with insertion by probing, a key can never sit
/// beyond an empty slot along its own walk.
pub const FAR_INDEX_EMPTY: u32 = u32::MAX;
/// The probe's bound per lookup. A miss ends at the first empty slot;
/// at 64 entries or fewer in 128 slots no hit comes near the cap -
/// it exists so a pathological table cannot spin the fragment shader.
pub const FAR_INDEX_PROBE_CAP: u32 = 8;

/// One index entry (mirrored by the WGSL `FarIndex` in the scene
/// variants, 16 bytes): the cell it answers and the table slot holding
/// that page's [`crate::shadow::FarPageEntry`]. `slot` is
/// [`FAR_INDEX_EMPTY`] while unused - the hand-written `Default` is the
/// empty entry a fresh index is built from, so an unused slot can never
/// read as an occupant (a derived `Default` would zero `slot`, and
/// table slot 0 is a real slot).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FarIndexEntry {
    pub cell: [i32; 2],
    pub level: u32,
    pub slot: u32,
}
impl Default for FarIndexEntry {
    fn default() -> Self {
        Self {
            cell: [0; 2],
            level: 0,
            slot: FAR_INDEX_EMPTY,
        }
    }
}
const _: () = assert!(std::mem::size_of::<FarIndexEntry>() == 16);

/// The start slot of cell `(x, z)` on `level`: unsigned wrapping
/// multiplies by fixed odd constants, xored, then masked to the table.
/// The WGSL side (`far_index_slot` in `sun_shadows.wgsl`) mirrors this
/// exactly - same constants, same unsigned arithmetic, same mask - and
/// `the_index_slot_is_pinned_against_the_shader_mirror` pins the
/// outputs so a one-sided edit fails a test.
pub fn far_index_slot(x: i32, z: i32, level: u32) -> u32 {
    let h = (x as u32).wrapping_mul(0x1f12_3bb5)
        ^ (z as u32).wrapping_mul(0x85eb_ca77)
        ^ (level ^ 0x9e37_79b9).wrapping_mul(0xc2b2_ae3d);
    h & (FAR_INDEX_SLOTS as u32 - 1)
}

/// Builds one frame's index from `(x, z, level, table slot)` keys. The
/// level is part of the key, so a fine cell and a coarse cell with the
/// same `(x, z)` hash apart and answer independently; the receiver's
/// shader probes fine before coarse, which is where the scan's fine-
/// first table order gave its preference. Insertion order only shapes
/// where colliding keys land along their probes, so building in table
/// order keeps the index deterministic: the same keys build the same
/// table.
pub fn far_index_build(pages: &[(i32, i32, u32, u32)]) -> Vec<FarIndexEntry> {
    debug_assert!(pages.len() <= FAR_INDEX_SLOTS);
    let mut index = vec![FarIndexEntry::default(); FAR_INDEX_SLOTS];
    for &(x, z, level, slot) in pages {
        let mut at = far_index_slot(x, z, level);
        while index[at as usize].slot != FAR_INDEX_EMPTY {
            at = (at + 1) % FAR_INDEX_SLOTS as u32;
        }
        index[at as usize] = FarIndexEntry {
            cell: [x, z],
            level,
            slot,
        };
    }
    index
}

/// The table slot of the drawn page answering cell `(x, z)` on `level`,
/// or `None` where nothing answers. Mirrors `far_index_probe` in
/// `sun_shadows.wgsl`: the same walk, cap and empty-slot end.
pub fn far_index_lookup(index: &[FarIndexEntry], x: i32, z: i32, level: u32) -> Option<u32> {
    let mut at = far_index_slot(x, z, level);
    for _ in 0..FAR_INDEX_PROBE_CAP {
        let entry = index[at as usize];
        if entry.slot == FAR_INDEX_EMPTY {
            return None;
        }
        if entry.cell == [x, z] && entry.level == level {
            return Some(entry.slot);
        }
        at = (at + 1) % FAR_INDEX_SLOTS as u32;
    }
    None
}

/// A cell of the world-anchored grid: XZ indices on one of the two levels.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct FarCell {
    pub x: i32,
    pub z: i32,
    pub level: u8,
}

impl FarCell {
    /// The cell `(x, z)` of the grid at `level`.
    pub const fn new(x: i32, z: i32, level: u8) -> Self {
        Self { x, z, level }
    }
    /// The cell's world edge.
    pub const fn size(self) -> f32 {
        if self.level == FAR_COARSE {
            FAR_CELL_COARSE
        } else {
            FAR_CELL
        }
    }
    /// The cell's minimum corner on the XZ plane.
    pub fn origin_xz(self) -> Vec2 {
        let edge = self.size();
        Vec2::new(self.x as f32 * edge, self.z as f32 * edge)
    }
    /// The cell's centre on the XZ plane.
    pub fn center_xz(self) -> Vec2 {
        self.origin_xz() + Vec2::splat(self.size() / 2.0)
    }
    /// Squared XZ distance from `eye` - the ranking key, smaller first.
    pub fn distance_sq(self, eye: Vec3) -> f32 {
        let d = self.center_xz() - Vec2::new(eye.x, eye.z);
        d.x * d.x + d.y * d.y
    }
}

/// The cell a world position falls in on `level`. Pure: the same position is
/// always the same cell, wherever the eye is.
pub fn far_cell_of(xz: Vec2, level: u8) -> FarCell {
    let edge = if level == FAR_COARSE {
        FAR_CELL_COARSE
    } else {
        FAR_CELL
    };
    FarCell {
        x: (xz.x / edge).floor() as i32,
        z: (xz.y / edge).floor() as i32,
        level,
    }
}

/// The inclusive cell range a world AABB can occupy on `level`, `None` for
/// empty or inverted extents.
pub fn far_cell_range(bounds: (Vec3, Vec3), level: u8) -> Option<(FarCell, FarCell)> {
    let (lo, hi) = bounds;
    let first = far_cell_of(Vec2::new(lo.x, lo.z), level);
    let last = far_cell_of(Vec2::new(hi.x, hi.z), level);
    (first.x <= last.x && first.z <= last.z).then_some((first, last))
}

/// A cell some source wants a page for. Priority 0 is shadow-casting static
/// content (buildings and the map's own scenes); 1 is ground-only content
/// (terrain) - duplicates keep the lower priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FarWant {
    pub cell: FarCell,
    pub priority: u8,
}

/// Adds every cell `bounds` covers on `level` to `wanted` at `priority`,
/// skipping the extent when it would contribute more than the cap (only
/// pathological extents could).
pub fn want_extents(wanted: &mut Vec<FarWant>, bounds: (Vec3, Vec3), level: u8, priority: u8) {
    let Some((first, last)) = far_cell_range(bounds, level) else {
        return;
    };
    let width = last.x - first.x + 1;
    let depth = last.z - first.z + 1;
    if width.saturating_mul(depth) > FAR_WANTED_CAP as i32 {
        return;
    }
    for x in first.x..=last.x {
        for z in first.z..=last.z {
            wanted.push(FarWant {
                cell: FarCell::new(x, z, level),
                priority,
            });
        }
    }
}

/// One page slot's bookkeeping: the cell it holds (if any), the content
/// version its geometry was last drawn with, and the matrix and texel size
/// that draw used - a page still answering lookups between content changes
/// must be sampled with the matrix its depth was rendered under, not a
/// re-fit. The sun version is global: a sun change redraws every page at
/// once (see [`FarTiles::due`]).
#[derive(Clone, Copy)]
struct FarSlot {
    cell: Option<FarCell>,
    content: Option<u64>,
    drawn: Option<(Mat4, f32)>,
}

/// Which pages hold which cells, and which of them owe a redraw.
pub struct FarTiles {
    slots: Vec<FarSlot>,
    capacity: usize,
    sun: u64,
    // Many chunks share a cell. The set only depends on their footprints,
    // not on the camera or the content revisions checked by due().
    requests: Vec<FarWant>,
    unique: Vec<FarWant>,
    ranked_at: Option<Vec2>,
}
impl Default for FarTiles {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            capacity: MAX_FAR_PAGES,
            sun: 0,
            requests: Vec::new(),
            unique: Vec::new(),
            ranked_at: None,
        }
    }
}
impl FarTiles {
    fn blank() -> FarSlot {
        FarSlot {
            cell: None,
            content: None,
            drawn: None,
        }
    }
    /// Forgets every assignment (a new map): all pages free, nothing drawn.
    pub fn reset(&mut self) {
        self.slots.clear();
        self.sun = 0;
        self.ranked_at = None;
        self.requests.clear();
        self.unique.clear();
    }
    /// The tier's page count: the far layer holds `(resolution /
    /// FAR_PAGE_TEXELS)^2` tiles and never grows, so a lower quality simply
    /// pages less. Changing it (a quality switch) forgets every assignment -
    /// the tiles moved - and redraws everything at the new capacity.
    pub fn set_capacity(&mut self, capacity: usize) {
        let capacity = capacity.clamp(1, MAX_FAR_PAGES);
        if self.capacity != capacity {
            self.capacity = capacity;
            self.reset();
        }
    }
    fn ensure(&mut self) {
        if self.slots.len() != self.capacity {
            self.slots = vec![FarTiles::blank(); self.capacity];
        }
    }
    /// The cell a slot holds, if any.
    pub fn slot_cell(&self, slot: usize) -> Option<FarCell> {
        self.slots.get(slot).and_then(|s| s.cell)
    }
    /// Every resident (slot, cell), in slot order.
    pub fn resident(&self) -> impl Iterator<Item = (usize, FarCell)> + '_ {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(slot, s)| s.cell.map(|cell| (slot, cell)))
    }
    /// Whether `cell` holds a page right now.
    pub fn is_resident(&self, cell: FarCell) -> bool {
        self.slots.iter().any(|s| s.cell == Some(cell))
    }
    /// The residents of one tier as (slot, priority, distance, cell), in
    /// slot order. The deduplicated requests stay sorted by cell.
    fn held(&self, level: u8, eye: Vec3) -> Vec<(usize, u8, f32, FarCell)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(slot, s)| {
                let cell = s.cell?;
                if cell.level != level {
                    return None;
                }
                let at = self.unique.binary_search_by_key(&cell, |w| w.cell).ok()?;
                Some((slot, self.unique[at].priority, cell.distance_sq(eye), cell))
            })
            .collect()
    }
    /// Settles one tier's held set against its wants: swap in better cells -
    /// a candidate wins only when strictly a class better, or the same class
    /// and [`FAR_EVICT_HYSTERESIS`] times closer, so a swapped-out cell
    /// cannot beat its own replacement next frame - and, over the tier's
    /// budget with nothing better to swap in, evict the worst resident. Each
    /// swap strictly improves the held set and each eviction shrinks it, so
    /// this converges within one call.
    fn settle(
        &mut self,
        held: &mut Vec<(usize, u8, f32, FarCell)>,
        rank: &[(u8, f32, FarCell)],
        budget: usize,
    ) {
        loop {
            if held.is_empty() || held.len() < budget {
                break;
            }
            let worst_at = held.iter().enumerate().fold(0, |worst, (at, candidate)| {
                if (candidate.1, candidate.2) > (held[worst].1, held[worst].2) {
                    at
                } else {
                    worst
                }
            });
            let (worst_slot, worst_priority, worst_distance, _) = held[worst_at];
            // The rest of the sorted list cannot win once this prefix ends.
            let candidate = rank
                .iter()
                .take_while(|&&(p, d, _)| {
                    p < worst_priority
                        || (p == worst_priority && d < worst_distance / FAR_EVICT_HYSTERESIS)
                })
                .find(|&&(_, _, c)| !held.iter().any(|(_, _, _, kept)| *kept == c));
            if let Some(&(priority, distance, cell)) = candidate {
                self.slots[worst_slot] = FarSlot {
                    cell: Some(cell),
                    content: None,
                    drawn: None,
                };
                held[worst_at] = (worst_slot, priority, distance, cell);
                continue;
            }
            if held.len() > budget {
                let (slot, _, _, _) = held.remove(worst_at);
                self.slots[slot] = FarTiles::blank();
                continue;
            }
            break;
        }
    }
    /// Assigns pages to `wanted`, tier by tier. Coarse (ground) tier first,
    /// up to its budget; it can borrow fine-occupied pages when under budget.
    /// Fine tier second, capped at a share of the pool
    /// ([`FAR_FINE_CAP_SHARE`]), fills what remains. Ranked by priority then
    /// distance from the eye, with hysteresis: a resident leaves only when
    /// it is no longer wanted, over its tier's budget, or a candidate is
    /// strictly a class better, or the same class and
    /// [`FAR_EVICT_HYSTERESIS`] times closer. Cells whose wanted set is
    /// unchanged stay put however the eye wanders inside it.
    pub fn assign(&mut self, eye: Vec3, wanted: &[FarWant]) {
        self.ensure();
        let xz = Vec2::new(eye.x, eye.z);
        if wanted != self.requests {
            self.requests.clear();
            self.requests.extend_from_slice(wanted);
            self.unique.clear();
            self.unique.extend_from_slice(wanted);
            self.unique.sort_unstable_by_key(|w| (w.cell, w.priority));
            self.unique.dedup_by_key(|w| w.cell);
            // Moving the eye alone cannot make a request disappear.
            for slot in &mut self.slots {
                if slot
                    .cell
                    .is_some_and(|c| self.unique.binary_search_by_key(&c, |w| w.cell).is_err())
                {
                    *slot = FarTiles::blank();
                }
            }
        } else if self.ranked_at == Some(xz) {
            return;
        }
        self.ranked_at = Some(xz);
        // Rank each tier's wants: deduplicated per cell, keeping the lowest
        // priority, in deterministic class-then-distance-then-cell order.
        let mut ranks: [Vec<(u8, f32, FarCell)>; 2] = [Vec::new(), Vec::new()];
        for want in &self.unique {
            ranks[want.cell.level as usize].push((
                want.priority,
                want.cell.distance_sq(eye),
                want.cell,
            ));
        }
        for rank in &mut ranks {
            rank.sort_unstable_by(|a, b| {
                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2))
            });
        }
        let coarse_rank = &ranks[FAR_COARSE as usize];
        let fine_rank = &ranks[FAR_FINE as usize];
        // Fine tier is capped at a quarter of the pool; coarse takes everything fine
        // doesn't use. Statics only: fine takes the whole pool (ground has
        // no wants).
        let fine_cap = if coarse_rank.is_empty() {
            self.capacity
        } else {
            self.capacity / FAR_FINE_CAP_SHARE
        };
        let coarse_budget = self.capacity - fine_rank.len().min(fine_cap);
        // Coarse first: fill free slots, borrowing from the fine tier's
        // farthest resident when under budget. The ground never starves.
        let mut coarse_held = self.held(FAR_COARSE, eye);
        for &(priority, distance, cell) in coarse_rank {
            if coarse_held.len() >= coarse_budget {
                break;
            }
            if coarse_held.iter().any(|(_, _, _, kept)| *kept == cell) {
                continue;
            }
            let slot = match self.slots.iter().position(|s| s.cell.is_none()) {
                Some(slot) => slot,
                None => {
                    if coarse_held.len() >= coarse_budget {
                        break;
                    }
                    let Some(victim) = self
                        .held(FAR_FINE, eye)
                        .into_iter()
                        .max_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)))
                        .map(|(slot, _, _, _)| slot)
                    else {
                        break;
                    };
                    victim
                }
            };
            self.slots[slot] = FarSlot {
                cell: Some(cell),
                content: None,
                drawn: None,
            };
            coarse_held.push((slot, priority, distance, cell));
        }
        self.settle(&mut coarse_held, coarse_rank, coarse_budget);
        // Fine second: fill what remains, capped at fine_cap.
        let mut fine_held = self.held(FAR_FINE, eye);
        let fine_budget = fine_cap.min(self.capacity.saturating_sub(coarse_held.len()));
        for &(priority, distance, cell) in fine_rank {
            if fine_held.len() >= fine_budget {
                break;
            }
            if fine_held.iter().any(|(_, _, _, kept)| *kept == cell) {
                continue;
            }
            let Some(slot) = self.slots.iter().position(|s| s.cell.is_none()) else {
                break;
            };
            self.slots[slot] = FarSlot {
                cell: Some(cell),
                content: None,
                drawn: None,
            };
            fine_held.push((slot, priority, distance, cell));
        }
        self.settle(&mut fine_held, fine_rank, fine_budget);
    }
    /// Records the matrix and texel size a page was drawn with: until the
    /// next redraw its lookups must sample under exactly these, whatever
    /// the cell's content (and so its re-fit) has moved to since.
    pub fn mark_drawn(&mut self, slot: usize, drawn: (Mat4, f32)) {
        if let Some(s) = self.slots.get_mut(slot) {
            s.drawn = Some(drawn);
        }
    }
    /// Every slot holding a drawn page, as (slot, cell, matrix, texel) in
    /// slot order - the receiver's lookup table for this frame. Slots
    /// assigned but not yet redrawn (over the budget, or newly swapped in)
    /// are absent: their texels answer nothing until they draw.
    pub fn drawn(&self) -> impl Iterator<Item = (usize, FarCell, Mat4, f32)> + '_ {
        self.slots.iter().enumerate().filter_map(|(slot, s)| {
            let (cell, drawn) = (s.cell?, s.drawn?);
            Some((slot, cell, drawn.0, drawn.1))
        })
    }
    /// The resident slots owing a redraw this frame: every one of them when
    /// the latched sun stepped - all matrices change with it, and pages drawn
    /// under different suns would seam where they meet - or, for content changes,
    /// at most `budget` of them whose per-cell version lags `cell_version`,
    /// nearest first. Slots leave marked drawn at the version they returned
    /// with, so a page mid-queue still answers lookups for its old cell
    /// until its redraw lands.
    pub fn due(
        &mut self,
        eye: Vec3,
        sun: u64,
        cell_version: impl Fn(FarCell) -> u64,
        budget: usize,
    ) -> Vec<(usize, FarCell)> {
        self.ensure();
        let sun_moved = sun != self.sun;
        self.sun = sun;
        let mut pending: Vec<(f32, usize, FarCell)> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(slot, s)| {
                let cell = s.cell?;
                let stale = sun_moved || s.content != Some(cell_version(cell));
                stale.then_some((cell.distance_sq(eye), slot, cell))
            })
            .collect();
        pending.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let take = if sun_moved {
            pending.len()
        } else {
            pending.len().min(budget)
        };
        for &(_, slot, cell) in &pending[..take] {
            self.slots[slot].content = Some(cell_version(cell));
        }
        pending[..take]
            .iter()
            .map(|&(_, slot, cell)| (slot, cell))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(cell: FarCell, priority: u8) -> FarWant {
        FarWant { cell, priority }
    }
    fn fine(x: i32, z: i32) -> FarCell {
        FarCell::new(x, z, FAR_FINE)
    }
    fn coarse(x: i32, z: i32) -> FarCell {
        FarCell::new(x, z, FAR_COARSE)
    }

    #[test]
    fn the_cell_of_a_position_is_pure_and_floors_negatives() {
        assert_eq!(far_cell_of(Vec2::new(0.0, 0.0), FAR_FINE), fine(0, 0));
        assert_eq!(far_cell_of(Vec2::new(-1.0, -1.0), FAR_FINE), fine(-1, -1));
        assert_eq!(far_cell_of(Vec2::new(127.9, 128.0), FAR_FINE), fine(0, 1));
        assert_eq!(far_cell_of(Vec2::new(256.0, 300.0), FAR_FINE), fine(2, 2));
        assert_eq!(
            far_cell_of(Vec2::new(511.9, 512.0), FAR_COARSE),
            coarse(0, 1)
        );
        assert_eq!(
            far_cell_of(Vec2::new(-1.0, -1.0), FAR_COARSE),
            coarse(-1, -1)
        );
        assert_eq!(
            far_cell_of(Vec2::new(2048.0, 300.0), FAR_COARSE),
            coarse(4, 0)
        );
        // The same coordinates on the two grids are different places.
        assert_ne!(fine(3, 4), coarse(3, 4));
    }

    #[test]
    fn extents_map_to_their_cell_ranges_and_pathological_ones_are_skipped() {
        let mut wanted = Vec::new();
        want_extents(
            &mut wanted,
            (Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, 5.0, 1.0)),
            FAR_FINE,
            0,
        );
        assert_eq!(wanted.len(), 4);
        assert!(
            wanted
                .iter()
                .all(|w| w.priority == 0 && w.cell.level == FAR_FINE)
        );
        want_extents(
            &mut wanted,
            (Vec3::new(300.0, 0.0, 0.0), Vec3::new(100.0, 0.0, 0.0)),
            FAR_FINE,
            1,
        );
        assert_eq!(wanted.len(), 4);
        // A selection-sized slab (3072 units across) is a 7x7 grid of coarse
        // cells, not the hundreds of fine ones the same slab would want.
        want_extents(
            &mut wanted,
            (
                Vec3::new(-2048.0, 0.0, -2048.0),
                Vec3::new(1024.0, 0.0, 1024.0),
            ),
            FAR_COARSE,
            1,
        );
        assert_eq!(wanted.len(), 4 + 49);
        // Pathological extents add nothing: the count stands.
        want_extents(
            &mut wanted,
            (Vec3::ZERO, Vec3::new(1e9, 0.0, 1e9)),
            FAR_FINE,
            1,
        );
        assert_eq!(wanted.len(), 4 + 49);
    }

    #[test]
    fn bedroom_scale_content_fits_the_budget_whole() {
        // Buildings: 30 fine cells; terrain: the 4x4 coarse cells its
        // selection covers. Fine tier is capped at 16 pages, so only the 16
        // nearest building cells keep fine pages; the rest fall to coarse.
        // Ground keeps all 16 coarse cells - Bedroom's ground casts everywhere.
        let mut tiles = FarTiles::default();
        let mut wanted = Vec::new();
        for x in 0..6 {
            for z in 0..5 {
                wanted.push(want(fine(x, z), 0));
            }
        }
        for x in -2..2 {
            for z in -2..2 {
                wanted.push(want(coarse(x, z), 1));
            }
        }
        tiles.assign(Vec3::new(300.0, 0.0, 300.0), &wanted);
        for x in -2..2 {
            for z in -2..2 {
                assert!(tiles.is_resident(coarse(x, z)), "ground cell lost its page");
            }
        }
        // Fine cap is a quarter of the pool (16 pages); the 16 nearest
        // building cells keep fine pages, plus all 16 ground cells.
        assert_eq!(tiles.resident().count(), 32);
        assert_eq!(
            tiles
                .resident()
                .filter(|(_, c)| c.level == FAR_COARSE)
                .count(),
            16
        );
    }

    #[test]
    fn the_ground_reservation_survives_a_city_of_statics() {
        // 200 building cells against 100 ground cells: the fine tier is
        // capped at a quarter of the pool (16 pages), the ground keeps 48 -
        // neither starves the other.
        let mut tiles = FarTiles::default();
        let mut wanted = Vec::new();
        for i in 0..200 {
            wanted.push(want(fine(i % 20, i / 20), 0));
        }
        for i in 0..100 {
            wanted.push(want(coarse(i % 10, i / 10), 1));
        }
        tiles.assign(Vec3::new(64.0, 0.0, 64.0), &wanted);
        assert_eq!(tiles.resident().count(), MAX_FAR_PAGES);
        assert_eq!(
            tiles
                .resident()
                .filter(|(_, c)| c.level == FAR_COARSE)
                .count(),
            48
        );
        assert_eq!(
            tiles
                .resident()
                .filter(|(_, c)| c.level == FAR_FINE)
                .count(),
            16
        );
    }

    #[test]
    fn the_ground_borrows_from_the_fine_tier_when_statics_fill_the_pool() {
        // Frame one: statics only, no coarse wants, fine takes the whole
        // pool (60 building cells).
        // Frame two: the terrain selection arrives wanting 8 coarse cells -
        // fine cap is a quarter of the pool (16 pages), fine keeps 16 near
        // pages, ground takes 8: ground outranks a distant build.
        let mut tiles = FarTiles::default();
        let mut wanted: Vec<FarWant> = (0..60).map(|i| want(fine(i % 10, i / 10), 0)).collect();
        tiles.assign(Vec3::new(64.0, 0.0, 64.0), &wanted);
        assert_eq!(tiles.resident().count(), 60);
        for i in 0..8 {
            wanted.push(want(coarse(i % 4, i / 4), 1));
        }
        tiles.assign(Vec3::new(64.0, 0.0, 64.0), &wanted);
        assert_eq!(
            tiles
                .resident()
                .filter(|(_, c)| c.level == FAR_COARSE)
                .count(),
            8
        );
        assert_eq!(
            tiles
                .resident()
                .filter(|(_, c)| c.level == FAR_FINE)
                .count(),
            16
        );
        assert_eq!(tiles.resident().count(), 24);
        // The borrowers were the fine tier's farthest: the cell nearest the
        // eye keeps its page.
        assert!(tiles.is_resident(fine(0, 0)));
    }

    #[test]
    fn the_ground_spends_the_statics_idle_pages() {
        // 20 building cells against 60 ground cells: fine cap is a quarter
        // of the pool (16 pages), so the 16 nearest building cells take fine
        // pages; the ground takes the remaining 48.
        let mut tiles = FarTiles::default();
        let mut wanted = Vec::new();
        for i in 0..20 {
            wanted.push(want(fine(i, 0), 0));
        }
        for i in 0..60 {
            wanted.push(want(coarse(i % 8, i / 8), 1));
        }
        tiles.assign(Vec3::ZERO, &wanted);
        assert_eq!(tiles.resident().count(), MAX_FAR_PAGES);
        assert_eq!(
            tiles
                .resident()
                .filter(|(_, c)| c.level == FAR_COARSE)
                .count(),
            48
        );
        assert_eq!(
            tiles
                .resident()
                .filter(|(_, c)| c.level == FAR_FINE)
                .count(),
            16
        );
        // The statics ask their slack back: 60 building cells now, fine cap
        // is a quarter of the pool (16 pages), so fine takes 16 and ground
        // keeps 48.
        for i in 0..40 {
            wanted.push(want(fine(i, 1), 0));
        }
        tiles.assign(Vec3::ZERO, &wanted);
        assert_eq!(
            tiles
                .resident()
                .filter(|(_, c)| c.level == FAR_COARSE)
                .count(),
            48
        );
        assert_eq!(
            tiles
                .resident()
                .filter(|(_, c)| c.level == FAR_FINE)
                .count(),
            16
        );
    }

    #[test]
    fn a_map_without_terrain_leaves_the_fine_tier_the_whole_pool() {
        // Statics only: the reservation is empty, so all 64 pages can hold
        // building cells - the fine tier behaves exactly as it did before
        // the ground tier existed.
        let wanted: Vec<FarWant> = (0..64).map(|i| want(fine(i % 8, i / 8), 0)).collect();
        let mut tiles = FarTiles::default();
        tiles.assign(Vec3::ZERO, &wanted);
        assert_eq!(tiles.resident().count(), MAX_FAR_PAGES);
        assert!(tiles.resident().all(|(_, c)| c.level == FAR_FINE));
    }

    #[test]
    fn the_two_tiers_share_coordinates_without_colliding() {
        // A fine and a coarse cell with the same indices hold pages at once:
        // the level is part of a cell's identity.
        let mut tiles = FarTiles::default();
        tiles.assign(Vec3::ZERO, &[want(fine(3, 4), 0), want(coarse(3, 4), 1)]);
        assert!(tiles.is_resident(fine(3, 4)));
        assert!(tiles.is_resident(coarse(3, 4)));
        assert_eq!(tiles.resident().count(), 2);
    }

    #[test]
    fn duplicate_requests_keep_the_best_priority_even_with_a_stationary_eye() {
        let mut tiles = FarTiles::default();
        tiles.set_capacity(1);
        let near = fine(0, 0);
        let far = fine(6, 0);
        let mut wanted = [want(far, 2), want(near, 1), want(far, 0)];
        tiles.assign(Vec3::ZERO, &wanted);
        assert_eq!(tiles.slot_cell(0), Some(far));
        wanted[2].priority = 2;
        tiles.assign(Vec3::ZERO, &wanted);
        assert_eq!(tiles.slot_cell(0), Some(near));
        tiles.reset();
        tiles.assign(Vec3::ZERO, &wanted);
        assert_eq!(tiles.slot_cell(0), Some(near));
    }

    #[test]
    fn hysteresis_keeps_pages_while_the_eye_wanders() {
        let wanted: Vec<FarWant> = (0..100).map(|i| want(fine(i % 10, i / 10), 0)).collect();
        let mut tiles = FarTiles::default();
        tiles.assign(Vec3::new(64.0, 0.0, 64.0), &wanted);
        let before: Vec<FarCell> = tiles.resident().map(|(_, c)| c).collect();
        tiles.assign(Vec3::new(70.0, 0.0, 70.0), &wanted);
        let after: Vec<FarCell> = tiles.resident().map(|(_, c)| c).collect();
        assert_eq!(before, after);
        tiles.assign(Vec3::new(70.0, 0.0, 70.0), &wanted);
        assert_eq!(after, tiles.resident().map(|(_, c)| c).collect::<Vec<_>>());
    }

    #[test]
    fn a_far_jump_settles_and_stays_settled() {
        let wanted: Vec<FarWant> = (0..100).map(|i| want(fine(i % 10, i / 10), 0)).collect();
        let mut tiles = FarTiles::default();
        tiles.assign(Vec3::new(64.0, 0.0, 64.0), &wanted);
        let near_eye = Vec3::new(1200.0, 0.0, 1200.0);
        tiles.assign(near_eye, &wanted);
        let settled: Vec<FarCell> = tiles.resident().map(|(_, c)| c).collect();
        tiles.assign(near_eye, &wanted);
        assert_eq!(
            settled,
            tiles.resident().map(|(_, c)| c).collect::<Vec<_>>()
        );
        // The jump pulled the cell nearest the new eye in, and it stays.
        assert!(settled.contains(&fine(9, 9)));
        // Settled means the hysteresis fixed point: no unassigned cell beats
        // the worst resident by the eviction margin, so re-assigning is a
        // no-op (asserted above) and pages stop churning.
        let worst = settled
            .iter()
            .map(|c| c.distance_sq(near_eye))
            .fold(f32::MIN, f32::max);
        let mut best_free = f32::MAX;
        for i in 0..10 {
            for j in 0..10 {
                let cell = fine(i, j);
                if !settled.contains(&cell) {
                    best_free = best_free.min(cell.distance_sq(near_eye));
                }
            }
        }
        assert!(best_free >= worst / FAR_EVICT_HYSTERESIS);
    }

    #[test]
    fn content_changes_redraw_within_budget_nearest_first() {
        let mut tiles = FarTiles::default();
        let wanted = vec![
            want(fine(0, 0), 1),
            want(fine(4, 0), 1),
            want(fine(0, 4), 1),
            want(fine(3, 3), 1),
        ];
        tiles.assign(Vec3::ZERO, &wanted);
        // The first draw baselines the sun version: everything at once.
        let first = tiles.due(Vec3::ZERO, 1, |_| 7, 2);
        assert_eq!(first.len(), 4);
        // A content change then redraws at most the budget, nearest first.
        let second = tiles.due(Vec3::ZERO, 1, |_| 8, 2);
        assert_eq!(second.len(), 2);
        assert!(second.contains(&(0, fine(0, 0))));
        assert!(second.contains(&(1, fine(0, 4))));
        // The two pages left at version 7 take the next budgeted round.
        assert_eq!(tiles.due(Vec3::ZERO, 1, |_| 8, 2).len(), 2);
        assert!(tiles.due(Vec3::ZERO, 1, |_| 8, 2).is_empty());
        assert_eq!(tiles.due(Vec3::ZERO, 1, |_| 9, 4).len(), 4);
    }

    #[test]
    fn per_cell_versions_redraw_only_changed_cells() {
        let mut tiles = FarTiles::default();
        let wanted = vec![want(fine(0, 0), 1), want(fine(1, 0), 1)];
        tiles.assign(Vec3::ZERO, &wanted);
        tiles.due(Vec3::ZERO, 1, |_| 5, 2);
        let due = tiles.due(Vec3::ZERO, 1, |c| if c == fine(1, 0) { 6 } else { 5 }, 2);
        // The origin cell is nearest the eye, so it holds slot 0.
        assert_eq!(due, vec![(1, fine(1, 0))]);
    }

    #[test]
    fn a_sun_change_redraws_every_page_at_once() {
        let wanted: Vec<FarWant> = (0..20).map(|i| want(fine(i, 0), 1)).collect();
        let mut tiles = FarTiles::default();
        tiles.assign(Vec3::ZERO, &wanted);
        let first = tiles.due(Vec3::ZERO, 1, |_| 3, 1);
        assert_eq!(first.len(), 20);
        assert!(tiles.due(Vec3::ZERO, 1, |_| 3, 20).is_empty());
        assert_eq!(tiles.due(Vec3::ZERO, 2, |_| 3, 1).len(), 20);
    }

    #[test]
    fn unwanted_cells_are_evicted() {
        let mut tiles = FarTiles::default();
        let wanted = vec![want(fine(0, 0), 1), want(fine(1, 0), 1)];
        tiles.assign(Vec3::ZERO, &wanted);
        tiles.assign(Vec3::ZERO, &wanted[..1]);
        assert!(tiles.is_resident(fine(0, 0)));
        assert!(tiles.slot_cell(1).is_none());
        assert!(!tiles.is_resident(fine(1, 0)));
    }

    #[test]
    fn a_tier_capacity_pages_less_and_forgets_on_change() {
        // Statics only: no ground tier, so the whole (smaller) pool pages.
        let wanted: Vec<FarWant> = (0..40).map(|i| want(fine(i % 8, i / 8), 0)).collect();
        let mut tiles = FarTiles::default();
        // MEDIUM/LOW's layer: 4x4 tiles of 256 in 1024.
        tiles.set_capacity(16);
        tiles.assign(Vec3::ZERO, &wanted);
        assert_eq!(tiles.resident().count(), 16);
        assert!(tiles.slot_cell(16).is_none());
        // A quality switch moves every tile: assignments reset, and the
        // sun version drops to zero so the next `due` redraws everything.
        tiles.set_capacity(64);
        assert_eq!(tiles.resident().count(), 0);
        tiles.assign(Vec3::ZERO, &wanted);
        assert_eq!(tiles.due(Vec3::ZERO, 5, |_| 1, 1).len(), 40);
        // Same capacity again: nothing resets.
        tiles.set_capacity(64);
        assert_eq!(tiles.resident().count(), 40);
    }

    #[test]
    fn drawn_pages_answer_with_the_matrix_they_were_drawn_under() {
        let wanted = vec![want(fine(0, 0), 1), want(fine(1, 0), 1)];
        let mut tiles = FarTiles::default();
        tiles.assign(Vec3::ZERO, &wanted);
        // Assigned but not drawn: nothing to look up yet.
        assert_eq!(tiles.drawn().count(), 0);
        tiles.due(Vec3::ZERO, 1, |_| 5, 2);
        assert_eq!(tiles.drawn().count(), 0);
        let old = Mat4::from_scale(Vec3::splat(2.0));
        let slots: Vec<usize> = tiles.resident().map(|(slot, _)| slot).collect();
        for slot in slots {
            tiles.mark_drawn(slot, (old, 0.5));
        }
        // A content change re-fits the pages, but the ones over budget keep
        // answering under the matrix their depth was rendered with.
        let due = tiles.due(Vec3::ZERO, 1, |_| 6, 1);
        assert_eq!(due.len(), 1);
        let fresh = Mat4::from_scale(Vec3::splat(3.0));
        tiles.mark_drawn(due[0].0, (fresh, 0.25));
        let lookup: Vec<_> = tiles.drawn().collect();
        assert_eq!(lookup.len(), 2);
        for &(slot, cell, matrix, texel) in &lookup {
            // One page carries the fresh draw, the other the old one; both
            // are exactly what was rendered, never a re-fit.
            assert!(matrix == fresh || matrix == old);
            assert!(texel == 0.25 || texel == 0.5);
            assert!(slot < 2);
            assert!(cell == fine(0, 0) || cell == fine(1, 0));
        }
        // An eviction forgets the drawn page with its cell.
        tiles.assign(Vec3::ZERO, &wanted[..1]);
        assert_eq!(tiles.drawn().count(), 1);
    }

    #[test]
    fn the_far_sun_latches_within_its_step_and_follows_beyond_it() {
        let latched = Vec3::Y;
        // A drift under the step stays latched...
        let drift = |degrees: f32| (Vec3::Y + Vec3::X * degrees.to_radians().tan()).normalize();
        assert_eq!(latch_far_sun(latched, drift(0.5)), latched);
        assert_eq!(latch_far_sun(latched, drift(1.9)), latched);
        // ...past it the live sun wins, and the next step measures from
        // there: 0.9 further still holds, 2.5 in total steps.
        let stepped = drift(2.5);
        assert_eq!(latch_far_sun(latched, stepped), stepped);
        assert_eq!(latch_far_sun(stepped, drift(3.4)), stepped);
        assert_eq!(latch_far_sun(stepped, drift(5.0)), drift(5.0));
        // Either end degenerate follows the live sun: the first frame and a
        // vanished sun take it rather than latch.
        assert_eq!(latch_far_sun(Vec3::ZERO, latched), latched);
        assert_eq!(latch_far_sun(latched, Vec3::ZERO), Vec3::ZERO);
    }

    #[test]
    fn the_index_slot_is_pinned_against_the_shader_mirror() {
        // Pinned outputs of the current implementation: the WGSL
        // `far_index_slot` in sun_shadows.wgsl mirrors these constants
        // and arithmetic exactly, so a one-sided edit either changes
        // these values (fails here) or leaves the constant guard below
        // red. Both sides must agree or receivers read the wrong page.
        assert_eq!(far_index_slot(3, -7, 0), 53);
        assert_eq!(far_index_slot(-1, 0, 1), 19);
        assert_eq!(far_index_slot(0, 0, 0), 21);
        assert_eq!(far_index_slot(12345, -6789, 1), 56);
        assert_eq!(far_index_slot(-128, 512, 0), 21);
    }

    #[test]
    fn the_shader_mirror_keeps_the_index_constants() {
        // The WGSL side of the mirror, guarded by its literals: every
        // constant `far_index_slot` hashes with must appear in
        // sun_shadows.wgsl's probe, unchanged.
        let shader = include_str!("sun_shadows.wgsl");
        for constant in [
            "0x1f123bb5u",
            "0x85ebca77u",
            "0x9e3779b9u",
            "0xc2b2ae3du",
            "127u",
        ] {
            assert!(
                shader.contains(constant),
                "sun_shadows.wgsl lost the index constant {constant}"
            );
        }
    }

    #[test]
    fn the_index_answers_every_page_it_is_built_from() {
        let keys = [
            (0, 0, FAR_FINE as u32, 0u32),
            (1, 2, FAR_FINE as u32, 1u32),
            (0, 0, FAR_COARSE as u32, 2u32),
            (-3, 4, FAR_COARSE as u32, 3u32),
            (5, 5, FAR_FINE as u32, 4u32),
            (5, 5, FAR_COARSE as u32, 5u32),
        ];
        let index = far_index_build(&keys);
        assert_eq!(index.len(), FAR_INDEX_SLOTS);
        for &(x, z, level, slot) in &keys {
            assert_eq!(far_index_lookup(&index, x, z, level), Some(slot));
        }
        // Cells no page answers: the fallback stands in, as the scan's
        // not-found did.
        assert_eq!(far_index_lookup(&index, 5, 6, FAR_FINE as u32), None);
        assert_eq!(far_index_lookup(&index, -3, 4, FAR_FINE as u32), None);
    }

    #[test]
    fn the_index_probes_past_a_shared_start_slot() {
        // Two distinct cells whose hashes land on the same start slot:
        // linear probing must seat the second past the first, and both
        // lookups must still find their own page.
        assert_eq!(far_index_slot(0, 0, 0), far_index_slot(-128, 512, 0));
        let keys = [(0, 0, 0u32, 7u32), (-128, 512, 0, 9u32)];
        let index = far_index_build(&keys);
        assert_eq!(far_index_lookup(&index, 0, 0, 0), Some(7));
        assert_eq!(far_index_lookup(&index, -128, 512, 0), Some(9));
    }

    #[test]
    fn the_index_lookup_ends_at_an_empty_slot_and_at_its_cap() {
        // A probe ends at the first unused entry: a key can never sit
        // beyond an empty slot along its own walk, so the walk stops
        // there rather than spinning. Four mismatches, then the empty
        // slot the build left: the walk ends inside its cap.
        let mut index = vec![FarIndexEntry::default(); FAR_INDEX_SLOTS];
        let at = far_index_slot(777, 888, 0);
        for i in 0..4u32 {
            index[(at + i) as usize % FAR_INDEX_SLOTS] = FarIndexEntry {
                cell: [i as i32, -(i as i32)],
                level: 0,
                slot: i,
            };
        }
        assert_eq!(far_index_lookup(&index, 777, 888, 0), None);
        // With no empty slot inside the cap either, the walk ends at the
        // cap: the answer past it stays unreachable, and a pathological
        // table cannot spin the fragment shader.
        for i in 0..8u32 {
            index[(at + i) as usize % FAR_INDEX_SLOTS] = FarIndexEntry {
                cell: [i as i32, -(i as i32)],
                level: 0,
                slot: i,
            };
        }
        index[(at + 8) as usize % FAR_INDEX_SLOTS] = FarIndexEntry {
            cell: [777, 888],
            level: 0,
            slot: 42,
        };
        assert_eq!(far_index_lookup(&index, 777, 888, 0), None);
    }
}
