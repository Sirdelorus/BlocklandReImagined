//! Server-side bots placed by vehicle spawn bricks.
//!
//! v20 makes an `AIPlayer` for a player-type choice on a Vehicle Spawn brick
//! and gives it no brain. Bots that walk, find their way and fight are this
//! engine's mechanism; the kinds that exist, their names and how they play
//! come from Add-Ons (`bot_kind`). Without such an Add-On there are none.
//!
//! A bot is an ordinary session player without a connection: it has a body,
//! inventory, health, minigame membership and replicated pose, so every
//! gameplay rule applies to it unchanged and it costs no traffic of its own.
//! Its brain produces one movement input per tick: it strolls near its brick,
//! walks paths the walk grid (`crate::nav`) finds, turns its aim at a limited
//! rate, fires after a reaction delay with a little error, keeps the distance
//! its weapon wants, turns on whoever hurts it and searches where it last saw
//! an enemy. Bots follow the minigame of their spawn brick's owner and are
//! harmless outside minigames.
//!
//! Add-On rules add bots too (`add_bot`, Slayer's Preferred Player Count):
//! those belong to a mini-game rather than a brick. They spawn where the
//! game's members do, roam from wherever they are rather than a brick, fight
//! whoever the game lets them hurt, rest while the rules hold them still
//! and leave with their game.
//!
//! Portals (linked bricks) are part of the world a bot knows: it sees and
//! aims through an opening at what stands beyond its partner, its paths
//! lead through openings where that is the way (`crate::nav`), and it
//! follows an enemy it watched go in. Its leash to its brick stretches the
//! way it walked, through openings included.
use super::*;
use crate::bot_kind::{BotKind, Moves};
use crate::nav::{Body, Found, Ground, Mode, Nav, Search, Waypoint};
use behaviour::{Behaviour, Situation};
use bri_console::Clamp;
use bri_content::passage::{Way, carried_yaw};
use bri_package_runtime::ops::{BotIntent, FacingTarget, ObjectRef};
use bri_weapons::ActorId;

mod ability;
mod act;
mod arming;
mod breach;
pub use breach::BreachWork;
mod behaviour;
pub(crate) mod cadence;
mod charged_control;
mod controls;
pub(super) use charged_control::FireAdmission;
mod claims;
mod combat_objectives;
mod contest;
mod cooldown;
mod explore;
mod extras;
mod fire;
mod harm;
mod navigation;
use fire::{Hand, Shot};
#[path = "bots/combat.rs"]
mod hand_combat;
mod hearing;
mod intents;
mod interactions;
mod lifecycle;
mod looks;
mod objectives;
mod package_objectives;
mod perception;
mod reports;
mod work_objectives;
pub use perception::BotNotice;
pub(super) use perception::Stimulus;
pub(super) use reports::Report;
mod physical_objectives;
mod planning;
mod search_memory;
mod shove;
mod sight;
mod sightlines;
mod spots;
pub(super) use sightlines::{Subject as SightSubject, Urgency as SightUrgency};
mod surprise;
pub use surprise::{BotCandidate, BotDecision, BotDrive, BotSurpriseView};
mod tactics;
mod tuning;
pub use tuning::{BotReload, BotTuning};
mod team;
mod why;
pub use team::BotTeamView;

/// Read-only brain evidence for headless diagnostics and playtest logs. This
/// is derived state, never an input that assigns decisions to a bot.
#[derive(Clone, Debug)]
pub struct BotThought {
    pub bot: OwnerId,
    /// Actor reported by the most recent grounded motor contact, if any.
    /// This is diagnostic evidence and may need revalidation against live state.
    pub support_actor: Option<OwnerId>,
    /// Elapsed attempted-stuck interval and current trap score, diagnostic only.
    pub trap: Option<(u64, f32)>,
    /// It was refused sight rays lately (the tick's share was spent), so
    /// an enemy may have gone unseen for that, not for being hidden.
    pub sight_starved: bool,
    /// A hit lately that named no attacker it could act on, and why.
    pub unnoticed_hit: Option<&'static str>,
    /// Its route could not reach the goal and ends this far short: across (level) and above (the goal over the route's end, below
    /// zero when under it).
    pub route_short: Option<[f32; 2]>,
    /// Where that route ends, when it falls short.
    pub route_end: Option<[f32; 3]>,
    pub behaviour: &'static str,
    /// The leg of its route it is on: walk, swim, jet or drive (none: no
    /// route).
    pub leg: &'static str,
    pub visible: Option<OwnerId>,
    pub remembered: Option<BotEvidence>,
    pub task: Option<BotTask>,
    pub goal: Option<[f32; 3]>,
    pub next: Option<[f32; 3]>,
    /// The actual next traversal, including its measured takeoff and duration.
    pub next_mode: Option<Mode>,
    /// Required jump and crouch at the next point, in that order.
    pub next_actions: Option<[bool; 2]>,
    pub path_steps: usize,
    pub searching: bool,
    /// Nodes retained by the current route search (host diagnostic only).
    pub search_nodes: usize,
    /// Evidence-based search progress; never an unseen actor position.
    pub search_phase: &'static str,
    pub objective: Option<BrickId>,
    pub objective_diagnostic: Option<&'static str>,
    /// Current derived plan evidence, never commands or authored rule state.
    pub objective_detail: Option<BotObjectiveDetail>,
    /// Actual searches and unchanged failed-search reuse, for headless diagnostics.
    pub objective_searches: u64,
    pub objective_reused: u64,
    /// The last glance or reaction and why (`perception`).
    pub noticed: Option<BotNotice>,
    /// Why it chose as it did (`surprise`): its drives and the last
    /// decision at each choice point, every term's contribution.
    pub surprise: BotSurpriseView,
    /// How teammates' intents moved its last choice (`team`).
    pub team: BotTeamView,
    /// What the act stage did (`act::Acted::line`).
    pub acted: String,
    /// The controls it pressed last tick (walk, look and buttons), before a
    /// seat converted them: what a watcher reads for jitter.
    pub input: MoveInput,
    pub driving: Option<BotDriving>,
    /// What the shot it planned this tick would do (`harm`): to its
    /// enemies, to its own side, and whether it would kill a teammate.
    pub planned: Option<BotPlannedHarm>,
    /// What the fire gate last said of a press of its trigger, and the
    /// tick: allowed as planned, refused and why, or a press no plan made
    /// (`hand_combat::validate_unplanned`).
    pub gate: Option<(u64, &'static str)>,
}
/// The actual driver adapter's last controls and stopping evidence. Unlike
/// BotThought::input these have already been converted from walking intent.
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct BotDriving {
    pub vehicle: u64,
    pub waypoint: Option<[f32; 3]>,
    pub throttle: f32,
    pub brake: bool,
    pub obstacle: bool,
    pub edge: bool,
    /// Edge braking is latched until rest or a verified crossing.
    pub edge_stop: bool,
    /// Why the declared crossing at the lip was admitted or refused
    /// (`can_land`); `None` while no crossing is in play. Diagnostic
    /// evidence for a stalled run-up at an edge.
    pub crossing: Option<&'static str>,
    pub waiting: bool,
    pub recovering: bool,
    pub idle_ticks: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BotPlannedHarm {
    pub enemy: f32,
    pub ally: f32,
    pub own: f32,
    /// What its push does to its target (`Harm::push`).
    pub push: f32,
    pub kills_ally: bool,
    /// The trade it makes for its side, by the rule the chooser and the
    /// fire gate use (`tactics::trade`); `None` when it would kill a
    /// teammate or the shooter.
    pub net: Option<f32>,
}
#[derive(Clone, Debug)]
pub struct BotObjectiveDetail {
    pub desired: String,
    pub action: String,
    pub provider: &'static str,
    pub phase: &'static str,
    /// Proposed action IDs; bounded by the planner's depth limit.
    pub route: Vec<String>,
}
#[derive(Clone, Copy, Debug)]
pub struct BotEvidence {
    pub subject: OwnerId,
    pub position: [f32; 3],
    pub observed: u64,
    pub expires: u64,
}
#[derive(Clone, Copy, Debug)]
pub enum BotTask {
    Seat {
        vehicle: u64,
        seat: u8,
        subject: OwnerId,
        deadline: u64,
    },
    Push {
        vehicle: u64,
        subject: OwnerId,
        deadline: u64,
    },
}
/// The most bots any server runs: the ceiling of the host's Max bots.
pub const MAX_BOTS: usize = bri_package_runtime::ops::MAX_BOTS;
const _: () = assert!(
    bri_admin::MOST_BOTS as usize == MAX_BOTS
        && bri_admin::DEFAULT_BOTS as usize == bri_package_runtime::ops::DEFAULT_BOTS
);
const TICK: f32 = 1.0 / 120.0;
/// Whole ticks in `seconds` (none for less than one, or a negative time).
fn ticks(seconds: f32) -> u64 {
    (seconds * 120.0) as u64
}
/// Ticks before a bot's failing step is told again.
const BOT_FAILURE_EVERY: u64 = 60 * 120;
/// Failed steps kept for [`Session::bot_step_failures`].
const FAILURES_KEPT: usize = 32;
/// Seconds a rules bot waits past its game's respawn time, as a seeded range.
const RULES_RESPAWN: (f32, f32) = (0.3, 1.5);
/// Seconds a brick bot waits past its respawn time, as a seeded range.
const BRICK_RESPAWN: (f32, f32) = (0.75, 1.75);
/// Ticks a hole bot (`isHoleBot`) waits after death before its brick calls
/// `spawnHoleBot`: V21's floor of one second inside a minigame...
const HOLE_RESPAWN_IN_GAME: u64 = bri_weapons::TICK_HZ as u64;
/// ...and five seconds out of any minigame.
const HOLE_RESPAWN_OUT_OF_GAME: u64 = 5 * HOLE_RESPAWN_IN_GAME;

/// How far off a weapon at full volume is heard as fighting to go and
/// look for (`Session::hear_fighting`)...
const FIGHT_HEARING: f32 = 128.0;
/// ...and within what share of its distance the spot is known.
const FIGHT_HEARD_ROUGHLY: f32 = 0.15;
/// Farthest from its start a path may lead, across.
const SEARCH_BOUND: f32 = 72.0;
/// Nodes a route to a place to stand (`Goal::Stand`) expands before it
/// settles for the closest it reached. Those places are a body's width
/// aside, a hop or a jet up from where it stands (`spots`), scored on that
/// one move. A ledge it cannot get onto from there (a tabletop it stands
/// under) made the search prove every other way up first: on Crazy
/// Collage Madness with 32 bots those searches spent the whole
/// `nav::MAX_EXPANSIONS` 54 times in 30 s, 44% of every node the bots
/// expanded. 90% of the places found at all are found within this.
const STAND_EXPANSIONS: u32 = 1500;
/// How far ahead a step looks for a portal it would go through.
const PORTAL_REACH: f32 = 0.8;
/// The pitch of a bot looking at what it handles (an emote, a tool).
const LOOK_DOWN: f32 = -0.3;
/// How long the grid avoids a place a bot got nowhere walking into.
const AVOID_TICKS: u64 = 120 * 30;
/// How close, past touching, another body counts as holding a stalled bot up.
const CLEARANCE_BODIES: f32 = 0.5;
/// Plans in a row that got stuck before a bot drops its goal.
const MAX_REPLANS: u32 = 3;
/// Ticks between two stall lines of one bot.
const STALL_TELL_TICKS: u64 = 120 * 10;
/// How far a stall line looks for a map mover, in units.
const STALL_DOOR_SIGHT: f32 = 8.0;
/// The mean seconds of one weave leg at an objective or in water.
const WEAVE_SECONDS: f32 = 0.75;
/// A goal that moves less than this keeps its route (`Brain::set_goal_near`).
const GOAL_SLACK: f32 = 0.2;
/// How far a bot that stood at the end of a route home that stops short of it
/// must be moved before it tries that route again.
const HOME_GIVEN_UP: f32 = 1.5;
/// An enemy that moves less than this from where a chase heads keeps its
/// route.
const CHASE_SLACK: f32 = 2.5;
/// While a chase's route is still being found, the enemy may move this
/// share of the way there before the search starts over.
const CHASE_SEARCH_SHARE: f32 = 0.25;
/// A ranged fighter strafes one way about this long before turning back.
/// It stands at a ledge or a wall until then, and turns away from an ally
/// at once. A melee fighter does not strafe: it closes to its band.
const STRAFE_SECONDS: f32 = 3.5;
/// How far a driver follows a fight from where it took the controls.
const DRIVE_CHASE_RADIUS: f32 = 96.0;
/// How often a strafe leg turns back rather than keeps on.
const TURN_BACK: f32 = 0.7;
/// Ticks between the aim error's seeded points; it eases between them.
const ERROR_TICKS: u64 = 48;
/// How much of the kind's aim error stays after a long track.
const ERROR_FLOOR: f32 = 1.0 / 3.0;
/// How far a bot's lead strays from the true intercept, as a fraction.
const LEAD_STRAY: f32 = 0.15;
/// Ticks between the lead's seeded points.
const LEAD_TICKS: u64 = 120;
/// Within this of where it began trying to get away, a bot has got
/// nowhere (`trapped`).
const PINNED: f32 = 2.0;
/// Seconds of trying and getting nowhere before it thinks of respawning
/// itself, and how many more before it is sure: its own unsticking (a
/// hop, plans again, a new goal) has had its turn by then.
const TRAPPED_AFTER: f32 = 10.0;
const TRAPPED_RAMP: f32 = 10.0;
/// Ticks without a try to get away after which it is not trapped.
const TRY_GAP: u64 = 120 * 10;
/// How sure it is that it is trapped, 0 to 1, from how long it has kept
/// trying to get away from one spot (`Brain::pinned`).
fn trapped(pinned: Option<(Vec3, u64, u64)>) -> f32 {
    pinned.map_or(0.0, |(_, since, last)| {
        ((last.saturating_sub(since) as f32 / 120.0 - TRAPPED_AFTER) / TRAPPED_RAMP).clamp(0.0, 1.0)
    })
}
/// Keep a trap interval only while the body has remained near its starting
/// position. Landed height changes and deliberate swimming or jetting count;
/// an airborne hop that returns to the same spot does not.
fn update_pinned(
    pinned: Option<(Vec3, u64, u64)>,
    feet: Vec3,
    tick: u64,
    tries: bool,
    height_progress: bool,
) -> Option<(Vec3, u64, u64)> {
    let retained = pinned.filter(|(at, _, last)| {
        trap_distance(feet, *at, height_progress) <= PINNED && tick.saturating_sub(*last) < TRY_GAP
    });
    if tries {
        let (at, since, _) = retained.unwrap_or((feet, tick, tick));
        Some((at, since, tick))
    } else {
        retained
    }
}
fn trap_distance(a: Vec3, b: Vec3, height_progress: bool) -> f32 {
    if height_progress {
        a.distance(b)
    } else {
        flat(a - b).length()
    }
}
/// A confined-area observation cannot outlive its geometry, actor occupancy,
/// or the bot moving outside the explored region.
fn valid_confinement(
    observation: Option<(Vec3, u64, u64)>,
    feet: Vec3,
    epoch: u64,
    other_near: bool,
) -> Option<(Vec3, u64, u64)> {
    observation.filter(|(at, _, observed_epoch)| {
        *observed_epoch == epoch && !other_near && at.distance(feet) <= 2.0 * PINNED
    })
}
/// How far either way a search sweeps its view (all round), and the
/// ticks between the points it looks to.
const SWEEP: f32 = std::f32::consts::PI;
const SWEEP_TICKS: u64 = 120;
/// Shortest hold before the throw: it holds its catch up a moment.
const LIFT_TICKS: u64 = 90;
/// A roof closer than this over its eyes is one a carried catch must clear.
const CARRY_HEADROOM: f32 = 8.0;
/// How far a carried catch keeps off the floor and the roof.
const CARRY_CLEARANCE: f32 = 0.3;
/// How long the throwing swing turns before it lets go.
const SWING_TICKS: u64 = 36;
/// After a throw, how long before it grabs again.
const REGRAB_TICKS: u64 = 120;
/// Open space for a throw: sky this far up, room this far all round.
const OPEN_SKY: f32 = 16.0;
const OPEN_ROOM: f32 = 6.0;
/// How far round it the sky must be open too: where its catch swings.
const OPEN_SWING: f32 = 3.0;
/// The animation thread a hit with the body plays its action on, the arms'
/// (`playThread(2, activate2)`).
const MELEE_THREAD: u8 = 2;
/// Emotes a kind may strike: those that are only a look.
const BOT_EMOTES: [&str; 4] = ["hug", "love", "hate", "confusion"];
/// Running and gunning, the farthest off its way (cosine) an enemy is shot
/// at: about 50 degrees, so a carrier keeps facing (and running) its way
/// home rather than turning side-on to trade shots.
const GUN_BEHIND_COS: f32 = 0.64;
/// The deepest drop a body whose jets break its fall walks off (its walk
/// grid's `Body::drop`), and the seconds of jetting it must hold for it.
const JET_DROP: f32 = 32.0;
const JET_DROP_SECONDS: f32 = 3.0;
/// Coming down slower than this, no fall is worth braking.
const BRAKE_FROM: f32 = 8.0;
/// Farther than this (flat) on foot from an objective's point, a vehicle
/// may be the way there.
/// How far off an objective must be before a bot's route to it leans its
/// own way (`Costs::veer`); nearer, every bot takes the straight way.
const VEER_FROM: f32 = 24.0;
const OBJECTIVE_DRIVE_FROM: f32 = 32.0;
/// Nearer than this (flat) to an objective's point that needs only its feet,
/// it looks at the point; farther, along its way.
const OBJECTIVE_LOOK_NEAR: f32 = 4.0;
/// The share of its pace a walker keeps while its facing comes round to the
/// way it walks: all of it within 45 degrees, falling to `TURN_PACE_LEAST`
/// facing the other way.
const TURN_PACE_LEAST: f32 = 0.3;
fn turn_pace(cos: f32) -> f32 {
    const FULL: f32 = std::f32::consts::FRAC_1_SQRT_2;
    if cos >= FULL {
        1.0
    } else {
        TURN_PACE_LEAST + (1.0 - TURN_PACE_LEAST) * ((cos + 1.0) / (FULL + 1.0)).clamp(0.0, 1.0)
    }
}
/// Over how many units past the edge of its stroll a brick bot's urge to
/// walk home grows to full.
const STRAY: f32 = 4.0;
/// What a bot's last behaviour choice saw ([`Brain::choice_was`]).
#[derive(Clone, Copy, Debug, Default)]
struct ChoiceWas {
    flee: bool,
    objective: bool,
    committed: bool,
    holding: bool,
    target: Option<OwnerId>,
}
/// How much of a swimmer the water covers for it to swim rather than walk.
const SWIM_COVERAGE: f32 = 0.5;

#[derive(Default)]
pub(super) struct Bots {
    /// Kinds the enabled Add-Ons provide.
    kinds: Vec<BotKind>,
    by_brick: BTreeMap<BrickId, OwnerId>,
    /// Bots a mini-game's rules added: by bot, the package and its game.
    by_rules: BTreeMap<OwnerId, (String, u64)>,
    brains: BTreeMap<OwnerId, Brain>,
    /// The walk grid, one per body size in use.
    navs: Vec<(Body, Nav)>,
    /// Who last hurt each bot, and when.
    hurt: BTreeMap<OwnerId, Knowledge>,
    /// The last hit on each bot that gave it nothing to go on, and why
    /// (the readout's "noticed nothing").
    unnoticed_hits: BTreeMap<OwnerId, (&'static str, u64)>,
    /// Warnings bots gave this tick (`BotKind::alerts_allies`), heard by
    /// their side once every bot has stepped.
    alerts: Vec<Alert>,
    /// What bots noticed this tick, told to the rules once every bot has
    /// stepped (`reports`).
    reports: reports::Reports,
    /// When each bot's failed step was last told (`step_bots`).
    failed_told: BTreeMap<OwnerId, u64>,
    /// When each bot's stall was last told (`tell_stall`).
    stall_told: BTreeMap<OwnerId, u64>,
    /// When each bot's dead-end search was last told.
    dead_end_told: BTreeMap<OwnerId, u64>,
    /// A bot whose every step fails, for tests of that isolation.
    failing: Option<OwnerId>,
    /// Every failed step since the session began, told or not, and the
    /// first few as (bot, tick, error) ([`Session::bot_step_failures`]).
    failed_steps: u64,
    failures: Vec<(OwnerId, u64, String)>,
    /// Geometry observed once per tick; admission still reads live occupancy.
    objects: Vec<bri_vehicles::VehicleSnapshot>,
    claims: claims::Claims,
    interaction_budget: usize,
    objective_budget_tick: u64,
    objective_budget_used: bool,
    objective_cursor: Option<OwnerId>,
    objective_candidate: Option<OwnerId>,
    combat_budget: hand_combat::Budget,
    /// Blasts and sounds since bots last stepped (`perception`).
    stimuli: Vec<Stimulus>,
    /// Sounds players' weapons made since bots last stepped: who, where
    /// and how loud (`Session::hear_fighting`).
    noises: Vec<(OwnerId, Vec3, f32, bool)>,
    /// The tick's shared sight-ray budget (`sightlines`).
    sightlines: std::sync::Mutex<sightlines::Sightlines>,
    /// Who sides with whom, as answered this tick (`sight::bot_allies`):
    /// cleared every tick before the bots step, since every bot asks the
    /// same pairs thousands of times a tick.
    relations: std::sync::Mutex<rustc_hash::FxHashMap<(OwnerId, OwnerId), sight::Relation>>,
    /// Work counts for tests: relation asks, relations derived from the
    /// live state, and goof look-arounds (`surprise::LOOK_TICKS`).
    relation_asks: std::sync::atomic::AtomicU64,
    relation_answers: std::sync::atomic::AtomicU64,
    goof_looks: u64,
    breach_budget: u8,
    breach_work: breach::BreachWork,
    /// Live dials (`/botset`) and where overrides are kept.
    tuning: tuning::Tuning,
    /// CPU time spent in `step_bots` ([`crate::cpu_time`]), for the bot
    /// performance bar.
    pub(super) think_nanos: u64,
    /// Seats left since the session began, by why ([`interactions::Leave`]).
    leaves: BTreeMap<&'static str, u64>,
    /// Bots ignore allies' planned harm (no "get out of the way"), for
    /// tests that measure what heeding it is worth.
    deaf_to_allies: bool,
}
impl Bots {
    pub(super) fn invalidate_relations(&mut self) {
        self.relations.get_mut().unwrap().clear();
    }
}
/// A bot that saw an enemy, or was hurt, tells its side where.
struct Alert {
    from: OwnerId,
    /// Where the enemy was.
    knowledge: Knowledge,
    /// How far it is heard: the warner's sight.
    reach: f32,
}
/// Evidence keeps its subject and observation time when shared. No receiver
/// can extend it by relaying or look up an unseen subject's current transform.
#[derive(Clone, Copy, Debug)]
struct Knowledge {
    subject: OwnerId,
    at: Vec3,
    observed: u64,
    expires: u64,
}
struct Brain {
    /// The vehicle spawn brick that made it; `None` for a bot the rules
    /// added (`Bots::by_rules`).
    brick: Option<BrickId>,
    /// Shared, so reading it each tick copies nothing.
    kind: std::sync::Arc<BotKind>,
    /// Where it strolls around: its brick, or for a rules bot wherever it
    /// last stood idle.
    home: Vec3,
    /// `home` as seen from where it stands: carried with it through every
    /// opening it goes through, so how far it strayed is how far it walked.
    leash: Vec3,
    /// Spawner policy survives a change of creature kind (infection).
    return_home: bool,
    auto_respawn: bool,
    /// An authored encounter may direct idle movement toward eligible players.
    seek_players_when_idle: bool,
    idle_seek_active: bool,
    /// The last trip through a portal (`Session::crossings`) it took
    /// account of.
    crossed: u64,
    /// The rules hold its brain still (`rest_bot`).
    resting: bool,
    rules_locomotion: bool,
    /// A rule holds its facing too (`set_bot_facing`): what a held-still
    /// bot keeps turning toward; re-resolved each tick for a moving object.
    rules_facing: Option<FacingTarget>,
    /// A rules bot came back to life: where it stands next is its home.
    rehome: bool,
    sequence: u64,
    rng: u64,
    /// Where it is going and how.
    goal: Option<Goal>,
    plan: Vec<Waypoint>,
    /// The walk it was on when its goal moved: kept while the route to the
    /// new goal is searched, when it heads that way, so a goal that moves
    /// on (the next search spot, a chase's runner) never stops it dead.
    bridge: Option<Waypoint>,
    /// Routes and unfinished searches belong to the body that planned them.
    /// Boarding, changing control seats, dismounting or changing a body must
    /// not reuse a pedestrian jump/crawl route for a chassis (or the reverse).
    path_body: Option<Body>,
    driving: Option<BotDriving>,
    /// A collision-checked straight departure into the conservative drive grid.
    drive_departure: Option<Vec3>,
    /// Keep one side while walking around a moving chassis. A changing
    /// grid waypoint must not reverse that local detour every tick.
    vehicle_detour: Option<(u64, f32)>,
    search: Option<Search>,
    /// Geometry that supported the last negative routing decision.
    blocked_region: Option<(Vec3, Vec3)>,
    /// The goal's plan is walked (or none exists): no new search until the
    /// goal changes or the bot gets stuck.
    settled: bool,
    /// An empty/finished route is evidence about this pose. An impulse,
    /// moving support or fall can make a new approach possible without
    /// changing the goal or body.
    path_stop: Option<(Vec3, u64)>,
    partial_route: Option<PartialRoute>,
    breach: breach::State,
    /// Where the best route home ended short of home and the bot stood at its
    /// end: going home from there is no use until it has been moved
    /// (`HOME_GIVEN_UP`), so `Return` stands instead of searching again.
    home_given_up: Option<Vec3>,
    /// A chase point whose best route ends beyond its reach (`reach`):
    /// Once its reachable partial route is executed, avoid searching the same
    /// unreachable destination again while it stays there.
    out_of_reach: Option<Vec3>,
    /// How far across and up it hurts from where it stands.
    reach: (f32, f32),
    /// Where the enemy it chases stands (their feet, not their eyes).
    chase_feet: Option<Vec3>,
    segment_anchor: Vec3,
    next_wander: u64,
    /// The walk leg's net progress (`route::Progress`): the one judge of
    /// whether it is stuck.
    progress: crate::route::Progress,
    replans: u32,
    /// What the act stage did last tick (`act::Acted`), for the readout.
    acted: act::Acted,
    /// The controls it pressed last tick, before a seat converts them
    /// (`BotThought::input`).
    pressed: MoveInput,
    /// The way it faced as it began sweeping the spot it searches.
    sweep_from: Option<f32>,
    /// Where it has been trying to get away from, since when, and when it
    /// last tried (`trapped`).
    pinned: Option<(Vec3, u64, u64)>,
    /// Exhausted local walk graph, tied to the collision revision and pose.
    confined: Option<(Vec3, u64, u64)>,
    /// Where this life began, and whether it began by respawning itself:
    /// trapped again there, a respawn would only bring it back (`trapped`).
    life: Option<(Vec3, bool)>,
    /// Current aim, turned toward the wanted one at the kind's rate.
    yaw: f32,
    pitch: f32,
    target: Option<OwnerId>,
    /// First opponent that could not be checked before the sight budget ran out.
    resume_scan: Option<OwnerId>,
    /// It found itself out of rounds and has not fired since
    /// (`Report::OutOfAmmo`).
    out_of_ammo: bool,
    /// Tick the current target was first seen.
    seen_since: u64,
    /// Its aim error now, radians (yaw, pitch): a seeded drift.
    error: (f32, f32),
    /// Where an enemy was last seen or heard, until when.
    memory: Option<Knowledge>,
    evidence_search: search_memory::State,
    evidence_context: Option<(bri_minigames::GameId, u64, Option<bri_minigames::TeamId>)>,
    fire_down: bool,
    /// The last tick it was on target while winding up a hand weapon: a
    /// held wind-up off target is kept for the kind's hold time from here
    /// ([`charged_control::keeps_wind_up`]).
    wind_up_on_target: u64,
    /// What it is doing ([`behaviour`]).
    behaviour: Behaviour,
    /// Tick it took up `behaviour`.
    behaviour_since: u64,
    /// What its last behaviour choice saw, to tell an interrupt.
    choice_was: ChoiceWas,
    /// The weapon it is going to pick up, with nothing to attack with
    /// (`arming`).
    arming: arming::Arming,
    /// The way a ranged fighter strafes (+1 right, -1 left), and the tick
    /// it turns back.
    strafe: (f32, u64),
    /// Its strafe leg turned the other way at once (an ally in the way, a
    /// hit): one such turn a leg, so fire every tick does not jitter it.
    strafe_parted: bool,
    objective: objectives::State,
    combat: hand_combat::State,
    native_combat_tick: Option<u64>,
    /// What the fire gate last said of a press of its trigger, and when.
    gate: Option<(u64, &'static str)>,
    /// The tick it last looked around for a player to goof at, and whom it
    /// found (`surprise::surprise_pause`): looked up again every
    /// [`surprise::LOOK_TICKS`], not every tick.
    surprise_player: (u64, Option<OwnerId>),
    /// The selected objective owns the ordinary hand trigger this tick.
    objective_tool: bool,
    /// Actual damage evidence can interrupt a noncombat goal. Merely seeing
    /// someone damageable does not make them more urgent than winning.
    objective_threat: Option<Knowledge>,
    /// The place it heads for to fight from (`spots`); none where it
    /// stands.
    spot: Option<spots::Anchor>,
    /// What a goof or an extra asks of its stroll (`Idle`), for the wander
    /// behaviour, the one owner of an idle bot's goal, to take up next tick.
    idle: Option<Idle>,
    /// The body its objective works, as of its last think: what an
    /// opponent it shoves off it contests (`contest::shove_worth`).
    contest_body: Option<u64>,
    /// Carrying what it holds to throw it.
    carry: Option<Carry>,
    /// No grabbing before this tick (just threw).
    next_grab: u64,
    /// No hit with its body before this tick (`BotKind::melee`).
    next_bite: u64,
    /// Its kind's emote is struck for this life.
    posed: bool,
    /// Ticks in a row a swimmer spent out of water in a mini-game.
    dry: u32,
    /// The kind its brick made, while a bite has turned it into another
    /// (`BotMelee::converts_below`); it comes back as this one.
    born: Option<std::sync::Arc<BotKind>>,
    next_interaction: u64,
    object_cursor: usize,
    push_contact: Option<(u64, u64)>,
    push_anchor: Option<(u64, Vec3)>,
    /// Headway of the chassis it drives: where it last got somewhere.
    vehicle_headway: crate::route::Headway<Vec3>,
    vehicle_since: Option<(u64, u64)>,
    /// The hull it rides: the damage it last saw on it and the last hit
    /// it saw it take (`bot_seated_input` gets out before the next).
    hull: Option<(u64, f32, f32)>,
    /// What the chassis it drives sweeps before it can stop, while that
    /// runs people over: published as its harm (`team`), taken each tick.
    sweep: Option<claims::Harmed>,
    /// Its chassis is braking to rest for a drop ahead (`bot_seated_input`).
    edge_stop: bool,
    /// Side committed to for the current overtake.
    traffic_pass: Option<interactions::Pass>,
    run_up: Option<interactions::RunUp>,
    /// The jet leg of its route it is flying, if any.
    jet_leg: Option<crate::route::JetLeg>,
    /// Where its feet last stood on something: where a walk it got nowhere
    /// on was from, though a stall's hop has it in the air.
    footing: Vec3,
    /// The leap of its route it is taking, if any.
    leap_leg: Option<crate::route::LeapLeg>,
    /// The tick the climb it is on began, for giving it up.
    climb_since: Option<u64>,
    /// The gear its driving is in (`route::gear`).
    drive_gear: crate::route::Gear,
    /// Where it took a mount's controls (the vehicle and its feet then):
    /// the anchor of a driver's leash.
    mount_anchor: Option<(u64, Vec3)>,
    /// The spawn brick's Team choice last put into effect, with the game
    /// it was applied in; a new life starts without one, so it is applied
    /// again.
    brick_team: Option<(bri_minigames::GameId, u32)>,
    /// The name this brick bot last asked for (before a number makes it
    /// unique).
    named: String,
    /// Builder-set name for this life; an empty event restores the derived name.
    name_override: Option<String>,
    /// Variation among its choices over time ([`surprise`]).
    surprise: surprise::Mind,
    /// Where a flanking chase aims, from the enemy (zero straight at them).
    chase_offset: Vec3,
    /// What teammates' intents did to its last choice ([`team`]).
    team: team::State,
    /// Glances and reaction delays (`perception`).
    perception: perception::State,
    /// The small extra options' memory ([`extras`]).
    extras: extras::State,
    /// Where it has been and what it knows of enemies, for exploring.
    explore: explore::Explore,
    /// What its rules want of it (`bot_intent`).
    intent: Option<intents::Held>,
    /// Its kind's ability and harm on touch (`ability`).
    ability: ability::State,
}
/// A bot holding something with a tool that holds (the Gravity Gun, or
/// any tool whose trigger reaches and holds: `reach`, `hold`) carries it
/// out into open space and flings it with a swing of its aim.
#[derive(Clone, Copy, Debug)]
struct Carry {
    /// Where it is open to throw from (`Session::bot_open_spot`).
    to: Spot,
    since: u64,
    /// When the throwing swing began.
    swing: Option<u64>,
}
/// Where a carry goes to throw: still looking (from this candidate on, as
/// the shared ray budget allows), or found: a place, or here (open here,
/// nowhere near, or no way there).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Looking(usize),
    Found(Option<Vec3>),
}
impl Spot {
    fn place(self) -> Option<Vec3> {
        match self {
            Spot::Found(at) => at,
            Spot::Looking(_) => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goal {
    Wander(Vec3),
    Chase(Vec3),
    Search(Vec3),
    /// Carrying what it holds to open space.
    Carry(Vec3),
    Interact(Vec3),
    Objective(Vec3),
    /// Where a weapon lies that it goes to pick up.
    Arm(Vec3),
    /// A place to fight from (`spots`).
    Stand(Vec3),
    /// Away from what it runs from (`intents`).
    Flee(Vec3),
    Home,
}
impl Goal {
    fn point(self, home: Vec3) -> Vec3 {
        match self {
            Self::Wander(p)
            | Self::Chase(p)
            | Self::Search(p)
            | Self::Carry(p)
            | Self::Interact(p)
            | Self::Objective(p)
            | Self::Arm(p)
            | Self::Stand(p)
            | Self::Flee(p) => p,
            Self::Home => home,
        }
    }
}
/// How far a bot follows an enemy from a spot: past `radius` from `at` it
/// lets the chase and what it remembers go.
#[derive(Clone, Copy, Debug)]
struct Leash {
    at: Vec3,
    radius: f32,
}
impl Leash {
    fn away(&self, feet: Vec3) -> f32 {
        flat(feet - self.at).length()
    }
    fn holds(&self, feet: Vec3) -> bool {
        self.away(feet) <= self.radius
    }
}
impl Brain {
    /// Delayed reports and reactions belong to the same life and game as
    /// direct observations. Do not let them repopulate a cleared memory.
    fn forget_evidence(&mut self) {
        self.objective_threat = None;
        self.memory = None;
        self.target = None;
        self.resume_scan = None;
        self.perception = perception::State::default();
        self.evidence_search.clear();
    }

    /// Whether it is kept near a spot: a bot from a brick strolls round
    /// its brick and goes back to it. A rules bot has no spot of its own:
    /// it plays the whole map, as a player does, strolls from wherever it
    /// is and follows gunfire it hears (`hear_fighting`).
    /// An intent from its rules (`bot_intent`) anchors it the same way.
    fn tethered(&self) -> bool {
        self.brick.is_some() && self.return_home
            || self.intent.as_ref().is_some_and(intents::Held::anchors)
    }
    /// A rules-authored anchor can bound pursuit. A spawn brick only
    /// supplies the idle home: crossing its radius must not erase a seen
    /// enemy or a still-valid observation. Sight, evidence expiry and
    /// reachable routes limit an ordinary chase instead.
    fn leash(&self, driving: bool) -> Leash {
        let (at, radius) = match (driving, self.mount_anchor) {
            _ if !self.intent.as_ref().is_some_and(intents::Held::anchors) => {
                (self.leash, f32::INFINITY)
            }
            (true, Some((_, at))) => (at, DRIVE_CHASE_RADIUS),
            (true, None) => (self.leash, DRIVE_CHASE_RADIUS),
            (false, _) => (self.leash, self.chase_radius()),
        };
        Leash { at, radius }
    }
    fn new(brick: Option<BrickId>, kind: BotKind, home: Vec3, bot: OwnerId, crossed: u64) -> Self {
        let return_home = kind.return_home;
        Self {
            brick,
            kind: std::sync::Arc::new(kind),
            home,
            leash: home,
            return_home,
            auto_respawn: true,
            seek_players_when_idle: false,
            idle_seek_active: false,
            crossed,
            resting: false,
            rules_locomotion: false,
            rules_facing: None,
            rehome: brick.is_none(),
            sequence: 0,
            rng: 0x2545_F491_4F6C_DD1D ^ bot.wrapping_mul(0x9E37_79B9),
            goal: None,
            plan: Vec::new(),
            bridge: None,
            path_body: None,
            driving: None,
            drive_departure: None,
            vehicle_detour: None,
            search: None,
            blocked_region: None,
            settled: false,
            path_stop: None,
            partial_route: None,
            breach: breach::State::default(),
            home_given_up: None,
            out_of_reach: None,
            reach: (3.0, 2.0),
            chase_feet: None,
            segment_anchor: home,
            next_wander: 0,
            progress: crate::route::Progress::default(),
            replans: 0,
            acted: Default::default(),
            pressed: MoveInput::default(),
            sweep_from: None,
            pinned: None,
            confined: None,
            life: None,
            yaw: 0.0,
            pitch: 0.0,
            target: None,
            resume_scan: None,
            out_of_ammo: false,
            seen_since: 0,
            error: (0.0, 0.0),
            memory: None,
            evidence_search: Default::default(),
            evidence_context: None,
            fire_down: false,
            wind_up_on_target: 0,
            behaviour: Behaviour::default(),
            behaviour_since: 0,
            choice_was: ChoiceWas::default(),
            arming: Default::default(),
            strafe: (1.0, 0),
            strafe_parted: false,
            objective: objectives::State::default(),
            combat: hand_combat::State::default(),
            native_combat_tick: None,
            surprise_player: (0, None),
            gate: None,
            objective_tool: false,
            objective_threat: None,
            spot: None,
            idle: None,
            contest_body: None,
            carry: None,
            next_grab: 0,
            next_bite: 0,
            posed: false,
            dry: 0,
            born: None,
            next_interaction: 0,
            object_cursor: 0,
            push_contact: None,
            push_anchor: None,
            vehicle_headway: Default::default(),
            vehicle_since: None,
            hull: None,
            sweep: None,
            edge_stop: false,
            traffic_pass: None,
            run_up: None,
            jet_leg: None,
            footing: home,
            leap_leg: None,
            climb_since: None,
            drive_gear: crate::route::Gear::Forward,
            mount_anchor: None,
            brick_team: None,
            named: String::new(),
            name_override: None,
            perception: Default::default(),
            surprise: surprise::Mind::new(bot),
            chase_offset: Vec3::ZERO,
            team: team::State::default(),
            extras: Default::default(),
            explore: Default::default(),
            intent: None,
            ability: Default::default(),
        }
    }
    fn random(&mut self) -> f32 {
        perception::draw(&mut self.rng)
    }
    /// The way it strafes or weaves this tick (+1 right, -1 left). Each leg
    /// lasts a seeded `mean` × [`leg`] seconds and then usually turns back,
    /// sometimes keeps on; it turns at once from a way that is not open
    /// (`open`), or when an ally stands that way and the other is open
    /// (`parted`). One pattern for the fight's strafe and every weave.
    fn strafe_leg(
        &mut self,
        tick: u64,
        mean: f32,
        open: &dyn Fn(f32) -> bool,
        parted: bool,
    ) -> f32 {
        let (mut side, mut until) = self.strafe;
        // One turn at once a leg: the next it makes when the leg is up.
        let parted = parted && !self.strafe_parted;
        if tick >= until || parted {
            self.strafe_parted = parted;
            // The first leg goes the other way when it can; later legs
            // sometimes keep on.
            let turn = if until == 0 {
                parted || open(-side) || !open(side)
            } else {
                parted || !open(side) || open(-side) && self.random() < TURN_BACK
            };
            if turn {
                side = -side;
            }
            let u = self.random();
            until = tick + ticks(leg(u, mean));
        }
        self.strafe = (side, until);
        side
    }
    /// A partial route is useful progress even when its endpoint cannot yet
    /// hurt the target. Do not cancel it merely because planning found that
    /// endpoint. Once it is exhausted, stop chasing an unreachable destination
    /// unless a currently visible elevated enemy warrants holding position.
    fn may_pursue(&self, at: Vec3) -> bool {
        (matches!(self.goal, Some(Goal::Chase(_) | Goal::Search(_)))
            && (self.search.is_some() || !self.plan.is_empty()))
            || self
                .out_of_reach
                .is_none_or(|p| p.distance(at) > CHASE_SLACK)
    }
    /// Head for `goal`, unless it already heads for the same kind of goal
    /// within `GOAL_SLACK` of it: a point that drifts a little (an item, an
    /// objective's stand) does not restart its route every tick.
    fn set_goal_near(&mut self, goal: Goal) {
        let same = self.goal.is_some_and(|now| {
            std::mem::discriminant(&now) == std::mem::discriminant(&goal)
                && now.point(Vec3::ZERO).distance(goal.point(Vec3::ZERO)) < GOAL_SLACK
        });
        if !same {
            self.set_goal(Some(goal));
        }
    }
    /// Losing or regaining sight changes the evidence, not the route's
    /// geometry. Keep unfinished work toward a nearby pursuit destination.
    /// In particular, noisy allied reports must not restart a large staircase
    /// search every time another warning arrives. Once routing finishes,
    /// ordinary arrival/replanning checks resolve the remaining displacement.
    fn set_pursuit_goal(&mut self, goal: Option<Goal>) {
        // Chassis corridors are advisory: their oriented hull/turn controller
        // must retain its existing retarget/replanning behavior. Reusing a
        // pedestrian frontier cannot also freeze those steering waypoints.
        let walking = self
            .path_body
            .as_ref()
            .is_none_or(|body| !body.conservative);
        if walking
            && (self.search.is_some() || !self.plan.is_empty())
            && let Some(Goal::Chase(old) | Goal::Search(old)) = self.goal
            && let Some(Goal::Chase(new) | Goal::Search(new)) = goal
            && old.distance(new) <= CHASE_SLACK
        {
            // The frontier still targets `old`; keep the reported goal honest
            // about that destination while updating the pursuit state.
            self.goal = goal.map(|g| match g {
                Goal::Chase(_) => Goal::Chase(old),
                _ => Goal::Search(old),
            });
            return;
        }
        self.set_goal(goal);
    }
    /// Search can remain committed to an old observation while navigation
    /// progresses, without making that observation fresh again.
    fn search_knowledge(&self, tick: u64) -> Option<Knowledge> {
        self.memory
            .filter(|k| tick < k.expires)
            .or_else(|| self.evidence_search.retained(tick))
    }
    /// The goal of going after an enemy: standing its ground in its band
    /// (`fight`), at the place it chose to fight from (`spots`), after the
    /// enemy in sight, or to where one was. Whether it stands.
    /// `reach`: how near its body counts as at a search point.
    fn pursue(
        &mut self,
        enemy: Option<Seen>,
        fight: bool,
        near: f32,
        feet: Vec3,
        reach: f32,
        tick: u64,
    ) -> bool {
        match (enemy, self.search_knowledge(tick)) {
            (Some(_), _) if fight => {
                self.set_goal(self.spot.map(|a| Goal::Stand(a.at)));
                true
            }
            (Some(seen), _) => {
                // The chase heads for where it really stands, and the path
                // finds the way there.
                let to = seen.real + self.chase_offset;
                // A goal is kept while the enemy stays near it, unless the
                // search to it came back empty well short of it: then the
                // goal follows the enemy wherever it now stands, so the bot
                // searches again rather than stand settled out of reach.
                // While its route there is still being found, a goal the
                // enemy has moved a little from is kept: starting the
                // search over for every step it takes, the bot would
                // stand there and never get a route.
                let routing = self.search.is_some() && self.plan.is_empty();
                let moved_on = match self.goal {
                    Some(Goal::Chase(p)) => {
                        let slack = if routing {
                            CHASE_SLACK.max(CHASE_SEARCH_SHARE * p.distance(feet))
                        } else {
                            CHASE_SLACK
                        };
                        p.distance(to) > slack
                            || self.settled
                                && self.plan.is_empty()
                                && flat(p - feet).length() > near
                                && self
                                    .out_of_reach
                                    .is_none_or(|at| at.distance(to) > CHASE_SLACK)
                    }
                    _ => true,
                };
                if moved_on {
                    if self.settled
                        && self
                            .out_of_reach
                            .is_some_and(|at| at.distance(to) > CHASE_SLACK)
                    {
                        self.settled = false;
                        self.path_stop = None;
                        self.out_of_reach = None;
                    }
                    self.set_pursuit_goal(Some(Goal::Chase(to)));
                }
                false
            }
            (None, Some(knowledge)) => {
                // Settled short of the spot (no route, or one that ends
                // short of it walked to its end) is as near as it gets: on
                // to the next spot, not standing there.
                let failed = matches!(self.goal, Some(Goal::Search(_)))
                    && self.settled
                    && self.plan.is_empty();
                // Route computation and actual traversal both precede
                // searching the destination. A long staircase must not spend
                // the local probe timeout before the bot reaches that floor.
                // The dated evidence expiry and physical stall recovery still
                // bound the pursuit.
                let walking = self
                    .path_body
                    .as_ref()
                    .is_none_or(|body| !body.conservative);
                if self.search.is_some() && self.plan.is_empty() || walking && !self.plan.is_empty()
                {
                    self.evidence_search.routing(tick);
                }
                let next = self
                    .evidence_search
                    .next(knowledge, feet, tick, failed, reach);
                self.set_pursuit_goal(next.map(Goal::Search));
                next.is_none()
            }
            (None, None) => false,
        }
    }
    /// The goal of strolling: somewhere near its brick, or for a rules bot
    /// (no brick to return to) near wherever it is (Slayer's bots,
    /// `hReturnToSpawn` off), now and then.
    fn wander(&mut self, feet: Vec3, tick: u64, swimming: bool) {
        if !matches!(self.goal, None | Some(Goal::Wander(_))) {
            // A fight or a carry is over.
            self.set_goal(None);
        }
        // A goof's or an extra's walk: up to a door, a mate, somewhere new;
        // or a stop for its moment.
        match self.idle.take() {
            Some(Idle::To(to)) => {
                if !matches!(self.goal, Some(Goal::Wander(at)) if at.distance(to) < 1.0) {
                    self.set_goal(Some(Goal::Wander(to)));
                }
            }
            Some(Idle::Stop) => self.set_goal(None),
            None => {}
        }
        if !self.tethered() {
            self.home = feet;
        }
        // A patrol walks its round: on to the next point once there.
        if let Some(point) = self.patrol_point(feet) {
            self.set_goal(Some(Goal::Wander(point)));
            if self.settled
                && self.path_stop.is_some_and(|(_, stopped)| {
                    tick.saturating_sub(stopped) >= bri_world::TICKS_PER_SECOND
                })
            {
                self.reset_navigation();
            }
            return;
        }
        if self.goal.is_none() && tick >= self.next_wander {
            let around = if self.tethered() { self.home } else { feet };
            let angle = self.random() * std::f32::consts::TAU;
            let radius = self.random() * self.stroll_radius();
            // A swimmer roams up and down too (the water bounds it).
            let rise = if swimming {
                (self.random() * 2.0 - 1.0) * self.kind.wander_radius * 0.5
            } else {
                0.0
            };
            let point = around + Vec3::new(angle.sin() * radius, rise, angle.cos() * radius);
            self.set_goal(Some(Goal::Wander(point)));
            self.next_wander = tick + 240 + (self.random() * 480.0) as u64;
        }
    }
}
/// A goof's or an extra's ask of an idle bot's stroll ([`Brain::wander`]).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Idle {
    /// Walk up to here.
    To(Vec3),
    /// Stop where it is.
    Stop,
}
/// What the held weapon wants: how far it reaches and how its shots fly.
#[derive(Clone, Copy, Debug)]
struct Weapon {
    melee: bool,
    /// Its trigger is held down on target rather than tapped (`BotUse`).
    hold: bool,
    /// It fires on letting go after holding (`Image::charges`): held down
    /// while it charges, let go once letting go fires.
    charge: bool,
    /// Closest it is used from, when its data says (`BotUse::near`).
    near: Option<f32>,
    reach: f32,
    speed: f32,
    /// Downward acceleration of its projectile, units per second squared.
    fall: f32,
    /// Its explosion's radius, kept clear of.
    splash: f32,
    /// How far each of its projectiles may turn off the aim, in radians
    /// (`Shot::spread`): a scattering weapon closes in to land them.
    spread: f32,
}
/// Half the width a scattering weapon's spread may cover where it fights:
/// a little over a body's height, so some of its shot lands on a target
/// that strafes and hops, and not every pellet (`fair_hit_rate`).
const SPREAD_BODY: f32 = 3.5;
/// The nearest a scattering weapon's band ends, however wide its spread.
const SPREAD_MIN_FAR: f32 = 3.0;
/// How far above the feet a splash weapon aims.
const FEET_AIM: f32 = 0.2;
/// The share of its reach a melee weapon swings from: inside it, so a
/// step back by the target does not leave the swing short.
const MELEE_BAND_SHARE: f32 = 0.8;
/// The farthest a melee weapon swings from however short it reaches: about
/// an arm's length, so a body never presses into its target to swing.
const MELEE_BAND_MIN: f32 = 1.2;
/// The share of its reach a ranged weapon fights from: inside it, so its
/// shots still land on a target backing off.
const RANGED_BAND_SHARE: f32 = 0.7;
/// The nearest and farthest a ranged weapon's band ends, whatever it
/// reaches: closer is a brawl, farther is past where a player picks a
/// target out to shoot at.
const RANGED_BAND_FAR: std::ops::RangeInclusive<f32> = 6.0..=40.0;
/// The share of its band's far end the near end may come out to, so a band
/// always has room to back into.
const RANGED_NEAR_SHARE: f32 = 0.75;
/// The least room between a ranged band's ends, wider for a single shot
/// than a scattering one (which needs to close in to land its spread).
const BAND_ROOM: f32 = 4.0;
const SPREAD_BAND_ROOM: f32 = 2.0;
/// The least standoff for any ranged weapon.
const MIN_STANDOFF: f32 = 5.0;
/// An attack that reaches less than this is a swing or a stab, fought up
/// close, whatever its image says.
const MELEE_REACH_LIMIT: f32 = 6.0;
/// How far a melee image reaches when neither its data nor a projectile
/// says.
const MELEE_DEFAULT_REACH: f32 = 3.0;
impl Weapon {
    /// The nearest a ranged weapon with this blast is fought from, when its
    /// data does not say: outside the blast on its target. Whether a shot
    /// from nearer, or one that goes off short, would hurt its holder is
    /// each shot's own judgement (`harm::shot_harm`).
    fn standoff(splash: f32) -> f32 {
        splash.max(MIN_STANDOFF)
    }
    /// Closest and farthest it likes to fight from.
    fn band(&self) -> (f32, f32) {
        if self.melee {
            (0.0, (self.reach * MELEE_BAND_SHARE).max(MELEE_BAND_MIN))
        } else {
            let mut far = (self.reach * RANGED_BAND_SHARE)
                .clamp(*RANGED_BAND_FAR.start(), *RANGED_BAND_FAR.end())
                .min(self.reach);
            // A scattering weapon lands its shot where its spread is still
            // about a body wide: farther, most of it flies past.
            if self.spread > 0.0 {
                far = far.min((SPREAD_BODY / self.spread.tan()).max(SPREAD_MIN_FAR));
            }
            let near = self
                .near
                .unwrap_or(Self::standoff(self.splash))
                .min(far * RANGED_NEAR_SHARE);
            let room = if self.spread > 0.0 {
                SPREAD_BAND_ROOM
            } else {
                BAND_ROOM
            };
            (near, far.max(near + room).min(self.reach))
        }
    }
}
impl Bots {
    pub(super) fn is_bot(&self, owner: OwnerId) -> bool {
        self.brains.contains_key(&owner)
    }
    /// The vehicle spawn brick that made this bot.
    pub(super) fn spawn_brick(&self, owner: OwnerId) -> Option<BrickId> {
        self.brains.get(&owner).and_then(|b| b.brick)
    }
    /// Where a brick's bot spawns: by its brick. A rules bot spawns where
    /// its game's members do.
    pub(super) fn home(&self, owner: OwnerId) -> Option<Vec3> {
        self.brains
            .get(&owner)
            .filter(|b| b.tethered())
            .map(|b| b.home)
    }
    /// A bot a mini-game's rules added, and the package that added it: it
    /// plays as a member, so the rules' player hooks hear of it.
    pub(super) fn rules_package(&self, owner: OwnerId) -> Option<&str> {
        self.by_rules.get(&owner).map(|(p, _)| p.as_str())
    }
    /// A bot a spawn brick made: it is the brick's, not a member's, and
    /// the rules' player hooks leave it out.
    pub(super) fn is_brick_bot(&self, owner: OwnerId) -> bool {
        self.is_bot(owner) && !self.by_rules.contains_key(&owner)
    }
    fn kind(&self, id: &str) -> Option<&BotKind> {
        self.kinds.iter().find(|k| k.id == id)
    }
    /// A bot was hurt: it turns on whoever did it.
    pub(super) fn note_hurt(&mut self, bot: OwnerId, source: Option<(OwnerId, Vec3)>, tick: u64) {
        if source.is_none() && self.brains.contains_key(&bot) {
            self.unnoticed_hits.insert(bot, ("hit by no one", tick));
        }
        if let Some(source) = source.filter(|(s, _)| *s != bot)
            && self.brains.contains_key(&bot)
        {
            self.hurt.insert(
                bot,
                Knowledge {
                    subject: source.0,
                    at: source.1,
                    observed: tick,
                    expires: tick.saturating_add(ticks(self.brains[&bot].kind.memory_seconds)),
                },
            );
        }
    }
}

fn yaw_to(delta: Vec3) -> f32 {
    delta.x.atan2(-delta.z)
}
/// Easing between seeded points pulls a drift toward zero: its spread is
/// sqrt(0.743) of one uniform draw's (the smoothstep's mean square). The
/// aim error is scaled back up to a uniform draw's spread, so `size` (the
/// kind's aim error, `perception`'s tracking lag) keeps its meaning.
const DRIFT_SPREAD: f32 = 1.08;
/// The aim error in radians (yaw, pitch) at `size`: a smooth seeded
/// drift within about it, so it never jumps and never settles.
fn aim_error(bot: OwnerId, tick: u64, size: f32) -> (f32, f32) {
    let salt = cadence::salt::AIM;
    let size = size * DRIFT_SPREAD;
    (
        cadence::drift(bot, salt, 0, tick, ERROR_TICKS) * size,
        cadence::drift(bot, salt, 1, tick, ERROR_TICKS) * size * 0.5,
    )
}

/// How much of the target's velocity a bot leads by: about all of it,
/// drifting a little under and over, seeded per bot.
pub(super) fn lead(bot: OwnerId, tick: u64) -> f32 {
    1.0 + LEAD_STRAY * cadence::drift(bot, cadence::salt::LEAD, 0, tick, LEAD_TICKS)
}

/// A strafe leg's length, in seconds, from a uniform draw `u`: `mean`
/// × 0.5 to 1.5, so legs keep their mean and vary by over a quarter.
fn leg(u: f32, mean: f32) -> f32 {
    mean * (0.5 + u.clamp(0.0, 1.0))
}

/// Ticks in one melee footwork cycle: in, back out, aside.
const FOOTWORK_TICKS: u64 = 110;
/// About how far a step back carries a melee fighter, in units.
const FOOTWORK_BACK: f32 = 0.6;

/// Where a melee fighter in its band steps this tick: in toward its target,
/// back out, a step aside, then a moment planted, each for a seeded share
/// of its own cycle, so no two bots step alike and none walks a circle.
/// Without `room` to give ground and stay in reach it plants instead of
/// stepping back, so its footwork never carries it out of its band (and
/// its fight into a chase and back).
fn footwork(bot: OwnerId, tick: u64, forward: Vec3, right: Vec3, room: bool) -> Vec3 {
    let salt = cadence::salt::FOOTWORK;
    let (k, f) = cadence::cycle(bot, salt, tick, FOOTWORK_TICKS);
    let lunge = cadence::spread(bot, salt, k, 0.15, 0.3);
    let back = lunge + cadence::spread(bot, salt, k ^ 1 << 32, 0.15, 0.25);
    let aside = back + cadence::spread(bot, salt, k ^ 3 << 32, 0.15, 0.25);
    if f < lunge {
        forward * 0.5
    } else if f < back {
        if room { -forward * 0.35 } else { Vec3::ZERO }
    } else if f < aside {
        let side = if cadence::spread(bot, salt, k ^ 2 << 32, 0.0, 1.0) < 0.5 {
            1.0
        } else {
            -1.0
        };
        right * side * 0.4
    } else {
        Vec3::ZERO
    }
}

/// How far below `at` the floor is, within a step up and a drop `body`
/// walks down: `None` where it would walk off into a fall.
fn floor_below(simulation: &crate::simulation::Simulation, at: Vec3, body: &Body) -> Option<f32> {
    super::admin_players::world_ray(
        simulation,
        at + Vec3::Y * 0.5,
        Vec3::NEG_Y,
        0.5 + body.step + body.drop,
    )
}
/// Whether a bot with `goal` standing at `feet` is at its work, where
/// getting nowhere is not a stall: at the body or brick it works, pressing
/// against it is the work. An item is armed by reaching it, so on the way
/// there (`routed`: a waypoint still ahead, such as a step up near as it
/// is across) getting nowhere is a stall.
fn at_work(goal: Option<Goal>, feet: Vec3, body: &Body, routed: bool, feet_only: bool) -> bool {
    match goal {
        Some(Goal::Objective(p)) => {
            flat(p - feet).length() < body.width + 1.0
                && (!feet_only || (p.y - feet.y).abs() <= body.height)
        }
        Some(Goal::Interact(p)) => flat(p - feet).length() < body.width + 1.0,
        Some(Goal::Arm(p)) => !routed && flat(p - feet).length() < body.width + 1.0,
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PartialRoute {
    Limited,
    Exhausted,
}

/// A long-distance partial route can get the body moving while it replans
/// from the nearer position. Short or backwards detours need the retained
/// frontier instead: repeatedly restarting them can never find the way round.
fn useful_partial_progress(
    feet: Vec3,
    target: Vec3,
    end: Option<Vec3>,
    width: f32,
    height: f32,
) -> bool {
    let threshold = width * 8.0;
    end.is_some_and(|end| {
        let before = flat(target - feet).length();
        let after = flat(target - end).length();
        // Reaching the right column on the wrong floor can mean a long
        // walk away from the stairs. Keep searching from the same frontier.
        if after <= crate::nav::ARRIVAL_RADIUS
            && (target.y - end.y).abs() > crate::nav::ARRIVAL_HEIGHT
        {
            return false;
        }
        (before >= threshold * 2.0 && after >= threshold && before - after >= threshold)
            // A whole body's rise toward another floor is real progress,
            // even when the target remains close in the horizontal plane.
            || (target.y - feet.y).abs() - (target.y - end.y).abs() >= height
    })
}

/// Minimum vertical rise that puts an observed point within a melee reach.
fn support_jump_rise(eye: Vec3, target: Vec3, reach: f32, apex: f32) -> Option<f32> {
    let d = target - eye;
    if !d.is_finite()
        || !reach.is_finite()
        || !apex.is_finite()
        || reach <= 0.0
        || apex <= 0.0
        || d.y <= 0.0
        || d.length() <= reach
    {
        return None;
    }
    let room = reach * reach - d.x * d.x - d.z * d.z;
    if room < 0.0 {
        return None;
    }
    let rise = d.y - room.sqrt();
    (rise > 0.0 && rise <= apex).then_some(rise)
}

/// Horizontal speed, units a second, under which the stall judge's jump is
/// a jump in place (over what its shins catch): faster, it carries the bot
/// on and is judged as a hop.
const STILL_HOP: f32 = 1.0;
/// Seconds a hop from level ground is in the air ([`crate::route::hop_flight`]).
fn hop_flight(tuning: &crate::player::PlayerTuning, jets: f32) -> f32 {
    crate::route::Motion::of(tuning).hop(jets, 0.0)
}
/// A hop keeps the way it was moving: whether it comes down on floor
/// (a bot hopping at a deck's edge went off it), after [`hop_flight`]
/// with `jets` seconds of jets.
fn hop_lands(
    simulation: &crate::simulation::Simulation,
    feet: Vec3,
    velocity: Vec3,
    tuning: &crate::player::PlayerTuning,
    jets: f32,
) -> bool {
    let drift = flat(velocity) * hop_flight(tuning, jets);
    super::admin_players::world_ray(simulation, feet + drift + Vec3::Y * 0.5, Vec3::NEG_Y, 1.5)
        .is_some()
}
fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}
fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}
/// Turn `from` toward `to` by at most `step` radians.
fn turn(from: f32, to: f32, step: f32) -> f32 {
    wrap(from + wrap(to - from).clamp(-step, step))
}

/// An enemy a bot sees, and by which way.
#[derive(Clone, Copy)]
struct Seen {
    owner: OwnerId,
    /// Its eye and feet as seen along the way (through an opening, where
    /// they would stand were the partner's side right behind it).
    eye: Vec3,
    feet: Vec3,
    /// Where a shot at it aims, as seen along the way
    /// ([`sightlines::aim_point`]).
    aim: Vec3,
    /// Where its feet really are.
    real: Vec3,
    way: Way,
}
/// What a bot has decided this tick, for [`Session::bot_act`] to carry out.
struct Act {
    input: MoveInput,
    wanted: Option<Waypoint>,
    behaviour: Behaviour,
    weapon: Option<Weapon>,
    bite: Option<crate::bot_kind::BotMelee>,
    native: hand_combat::Decision,
    native_choice: Option<hand_combat::Choice>,
    target: Option<Seen>,
    /// It means to attack now.
    fire: bool,
    grabbing: bool,
    gunning: bool,
    vehicle_weapon: bool,
    charged_ready: bool,
    mounted_charging: bool,
    objective: Option<objectives::View>,
    /// A goof's trigger (a spray can held, a tool clicked), which takes the
    /// trigger as an objective's tool does.
    goof_trigger: Option<bool>,
    breach: Option<breach::Action>,
    callout: Option<String>,
}
/// What one bot sees this tick.
struct Sight {
    target: Option<Seen>,
    resume: Option<OwnerId>,
}

impl Session {
    /// One brain tick per bot: see, choose a goal, find the way, aim and
    /// pull the trigger.
    pub(super) fn step_bots(&mut self) -> Result<()> {
        if self.bots.brains.is_empty() {
            if !self.bots.navs.is_empty() {
                self.bots.navs.clear();
                self.simulation.track_collision_changes(false);
            }
            return Ok(());
        }
        self.simulation.track_collision_changes(true);
        let changes = self.simulation.take_collision_changes();
        let tick = self.simulation.state().tick;
        let crowd = self.bots.brains.len();
        self.bots.breach_budget = 2;
        for (body, nav) in &mut self.bots.navs {
            nav.invalidate_all(&changes, body);
            nav.begin_tick_for(crowd);
            nav.set_now(tick);
        }
        self.observe_bot_objects();
        for brick in self.bot_bricks_pending() {
            self.reconcile_bot_brick(brick, None)?;
        }
        for bot in self.rules_bots_gone() {
            self.drop_bot(bot)?;
        }
        let tick = self.simulation.state().tick;
        if tick.is_multiple_of(30) {
            self.sync_bot_minigames()?;
        }
        // Relations are answered afresh each tick (`sight::bot_allies`).
        self.bots.invalidate_relations();
        self.bots.objective_candidate = objectives::next_turn(
            self.bots.objective_cursor,
            self.bots
                .brains
                .iter()
                .filter(|(bot, brain)| {
                    !brain.resting
                        && self.riding.driver_of(**bot).is_none()
                        && !self.riding.is_riding(**bot)
                        && brain.objective.ready(tick)
                        && brain.kind.weight("objective") > 0.0
                        && self.peers.get(bot).is_some_and(|p| p.combat.alive)
                })
                .map(|(bot, _)| *bot),
        );
        // Bots share the grid's sampling budget; start with a different one
        // each tick so none waits behind the others.
        let mut bots: Vec<OwnerId> = self.bots.brains.keys().copied().collect();
        if !bots.is_empty() {
            let len = bots.len();
            bots.rotate_left(tick as usize % len);
        }
        // One bot's failure is that bot's: it is told and the rest step.
        // Nothing a bot's step does can fail the whole session (its errors
        // are refused controls, commands or embodiment for that bot), so
        // none is passed up.
        for bot in bots {
            if let Err(error) = self.step_bot(bot, tick, &changes) {
                self.bot_step_failed(bot, tick, &error);
            }
        }
        self.bots
            .failed_told
            .retain(|b, _| self.bots.brains.contains_key(b));
        self.bots
            .stall_told
            .retain(|b, _| self.bots.brains.contains_key(b));
        self.bots
            .dead_end_told
            .retain(|b, _| self.bots.brains.contains_key(b));
        self.bots.stimuli.clear();
        self.hear_alerts(tick);
        self.tell_reports(tick);
        self.hear_fighting(tick);
        Ok(())
    }
    /// `bot` is no longer a bot: a rule's hook run inside this tick's
    /// turns (`on_damage` from a hit, `on_drop`, an activated brick's
    /// events) removed it, at once (`remove_bot`). Its turn, or the turn the
    /// tick still had for it, ends there; nothing it held is looked up again.
    fn bot_gone(&self, bot: OwnerId) -> bool {
        !self.bots.brains.contains_key(&bot)
    }
    /// Tell that `bot`'s step failed: to the log and the host's admins as
    /// an Add-On problem (`packages::note`, told at most once a minute per
    /// code), and at most once a minute per bot however often it fails.
    /// The bot stays; it steps again next tick.
    fn bot_step_failed(&mut self, bot: OwnerId, tick: u64, error: &anyhow::Error) {
        self.bots.failed_steps += 1;
        if self.bots.failures.len() < FAILURES_KEPT {
            self.bots.failures.push((bot, tick, format!("{error:#}")));
        }
        let due = self
            .bots
            .failed_told
            .get(&bot)
            .is_none_or(|at| tick >= at.saturating_add(BOT_FAILURE_EVERY));
        if !due {
            return;
        }
        self.bots.failed_told.insert(bot, tick);
        let kind = self
            .bots
            .brains
            .get(&bot)
            .map_or("?", |b| b.kind.id.as_str());
        let message = format!("bot {bot} ({kind}) could not think this tick: {error:#}");
        match self.packages.as_mut() {
            Some(host) => super::packages::note(
                host,
                bri_package_runtime::Diagnostic::warning("bot.step", message)
                    .at(format!("bots/{kind}")),
            ),
            None => bri_console::warn(&message),
        }
    }
    /// One console line when a bot's second walk window in a row has gone
    /// nowhere (the point it plans again): where it is, what it was after
    /// and the nearest map mover with its gap, so a stall at a door can be
    /// told from one at a wall. At most one line a bot every
    /// [`STALL_TELL_TICKS`].
    fn tell_stall(&mut self, bot: OwnerId, feet: Vec3, tick: u64) {
        if self
            .bots
            .stall_told
            .get(&bot)
            .is_some_and(|at| tick < at + STALL_TELL_TICKS)
        {
            return;
        }
        self.bots.stall_told.insert(bot, tick);
        let Some(brain) = self.bots.brains.get(&bot) else {
            return;
        };
        let door = match self.mover_gaps(bot, STALL_DOOR_SIGHT).first() {
            Some((gap, id)) => {
                let opens = self
                    .map_mover_params(id)
                    .is_some_and(|p| p.contains_key("bots_open"));
                format!(
                    "nearest map mover {id} {gap:.2} away{}",
                    if opens { " (bots_open)" } else { "" }
                )
            }
            None => format!("no map mover within {STALL_DOOR_SIGHT}"),
        };
        bri_console::warn(format!(
            "bot {bot} ({}) stalled at ({:.2}, {:.2}, {:.2}): goal {:?}, {} waypoints{}, replans {}, walk {}; {door}",
            brain.kind.id,
            feet.x,
            feet.y,
            feet.z,
            brain.goal,
            brain.plan.len(),
            if brain.partial_route.is_some() {
                " (partial route)"
            } else {
                ""
            },
            brain.replans,
            if brain.acted.held_back {
                "held back by a drop or blast"
            } else {
                "not held back"
            },
        ));
    }
    /// The current native route, borrowed for host diagnostics only.
    pub fn bot_route(&self, bot: OwnerId) -> Option<&[Waypoint]> {
        self.bots.brains.get(&bot).map(|b| b.plan.as_slice())
    }

    /// Work counts for tests: (relation asks, relations derived from the
    /// live state, goof look-arounds) since the session began.
    #[doc(hidden)]
    pub fn bot_work_counts(&self) -> (u64, u64, u64) {
        use std::sync::atomic::Ordering::Relaxed;
        (
            self.bots.relation_asks.load(Relaxed),
            self.bots.relation_answers.load(Relaxed),
            self.bots.goof_looks,
        )
    }
    /// Failed steps and their first bounded diagnostic records.
    pub fn bot_step_failures(&self) -> (u64, &[(OwnerId, u64, String)]) {
        (self.bots.failed_steps, &self.bots.failures)
    }
    /// Work counts of the route grids, for tests and probes: (floor
    /// samples, leap arcs swept, drop and jump edges swept, floor samples
    /// forgotten) since the session began, over every body size.
    pub fn nav_work_counts(&self) -> (u64, u64, u64, u64) {
        self.bots
            .navs
            .iter()
            .fold((0, 0, 0, 0), |(a, b, c, d), (_, nav)| {
                (
                    a + nav.sampled,
                    b + nav.swept,
                    c + nav.edged,
                    d + nav.forgotten,
                )
            })
    }
    /// Seats bots left since the session began, by why: `wrecked`,
    /// `overturned`, `undrivable`, `bail_out`, `stalled`, `walk_the_rest`,
    /// `got_off_to_fight`, `no_driver`, `other_way`, `gun_lost`,
    /// `nothing_to_do`.
    pub fn bot_seat_leaves(&self) -> &BTreeMap<&'static str, u64> {
        &self.bots.leaves
    }
    /// Make bots ignore their allies' planned harm (`true`), to measure
    /// what stepping out of it is worth.
    #[doc(hidden)]
    pub fn set_bots_deaf_to_allies(&mut self, deaf: bool) {
        self.bots.deaf_to_allies = deaf;
    }
    /// Make every step of `bot` fail (None: none), to test that one bot's
    /// failure leaves the others thinking.
    #[doc(hidden)]
    pub fn fail_bot_steps(&mut self, bot: Option<OwnerId>) {
        self.bots.failing = bot;
    }
    /// A new game, round or team: what the bot knew of its old one goes.
    fn bot_note_context(&mut self, bot: OwnerId) {
        let context = self.game_of(bot).and_then(|game| {
            Some((
                game,
                self.minigames.game(game).ok()?.round,
                self.minigames
                    .player(self.peers.get(&bot)?.combat.player)
                    .ok()?
                    .team,
            ))
        });
        if let Some(brain) = self.bots.brains.get_mut(&bot)
            && brain.evidence_context != context
        {
            brain.evidence_context = context;
            brain.forget_evidence();
            self.bots.claims.release_owner(bot);
            self.bots.hurt.remove(&bot);
            self.bots.claims.forget(bot);
        }
    }
    /// A dead bot asks to come back once its wait is up, and starts its
    /// next life knowing nothing of this one.
    fn step_dead_bot(&mut self, bot: OwnerId, tick: u64) -> Result<()> {
        let respawn_tick = self.peers[&bot].combat.respawn_tick;
        // A brick's bot comes back about a second after it may; a rules
        // bot soon after its game lets it (Slayer's bot respawn time).
        // Each death adds its own seeded delay, so bots one blast killed
        // do not all come back on the same tick.
        let (lo, hi) = if self.bots.by_rules.contains_key(&bot) {
            RULES_RESPAWN
        } else {
            BRICK_RESPAWN
        };
        let delay = cadence::spread(bot, cadence::salt::RESPAWN, respawn_tick, lo, hi);
        let wait = ticks(delay);
        // V21's hole bots (`isHoleBot`) ignore the game's player respawn:
        // their brick calls `spawnHoleBot` a second after death (five out of
        // any minigame), so they come back on their own clock, held or not.
        let hole = self.bots.is_brick_bot(bot)
            && self
                .bots
                .spawn_brick(bot)
                .is_some_and(|brick| self.simulation.state().bricks.contains_key(&brick));
        let ready = if hole {
            let hold = if self.game_of(bot).is_some() {
                HOLE_RESPAWN_IN_GAME
            } else {
                HOLE_RESPAWN_OUT_OF_GAME
            };
            tick >= self.peers[&bot].combat.died_tick.saturating_add(hold)
        } else {
            tick >= respawn_tick + wait
        };
        if self.bots.brains[&bot].auto_respawn && ready {
            // A bot a bite turned comes back as its own kind.
            if let Some(born) = self.bots.brains.get_mut(&bot).and_then(|b| b.born.take()) {
                self.bots.invalidate_relations();
                self.bots.brains.get_mut(&bot).unwrap().kind = born.clone();
                self.embody_bot(bot, &born)?;
            }
            let _ = if hole {
                // `spawnHoleBot`: straight back to its brick.
                let player = self.peers[&bot].combat.player;
                let effects = self
                    .minigames
                    .execute(bri_minigames::Command::ForceRespawn { target: player })
                    .map_err(|e| anyhow::anyhow!("Hole bot respawn rejected: {e}"))?;
                self.apply_minigame_effects(effects)
            } else {
                self.request_respawn(bot)
            };
        }
        // Respawn has already reset the new body before running spawn hooks.
        if !self.is_alive(bot) {
            self.reset_bot_life(bot);
        }
        Ok(())
    }

    pub(super) fn reset_bot_life(&mut self, bot: OwnerId) {
        if let Some(brain) = self.bots.brains.get_mut(&bot) {
            // A new life starts knowing nothing of the old one, and a
            // goal change alone cannot promise that: it only resets
            // the route when the goal actually changes. A bot that
            // died on its way home is already headed there, so the
            // change is a no-op and its stalls survive it -- the
            // check that guarded this point killed the host over
            // them. Wipe the route's state directly, whatever the
            // old goal was.
            brain.goal = None;
            brain.reset_navigation();
            brain.replans = 0;
            brain.progress.reset();
            brain.forget_evidence();
            brain.posed = false;
            brain.spot = None;
            brain.combat = hand_combat::State::default();
            brain.native_combat_tick = None;
            brain.objective = objectives::State::default();
            self.bots.hurt.remove(&bot);
            brain.dry = 0;
            brain.rehome = !brain.tethered();
            brain.leash = brain.home;
            self.bots.claims.release_owner(bot);
            self.bots.claims.forget(bot);
            brain.vehicle_since = None;
            brain.hull = None;
            brain.sweep = None;
            brain.edge_stop = false;
            brain.traffic_pass = None;
            brain.run_up = None;
            brain.vehicle_headway.clear();
            brain.fire_down = false;
            brain.objective_tool = false;
            brain.surprise.new_life();
            brain.breach = breach::State::default();
            brain.chase_offset = Vec3::ZERO;
            brain.pinned = None;
            brain.confined = None;
            // A life it ended itself begins where respawning brought it.
            brain.life = brain
                .life
                .filter(|(_, ended)| *ended)
                .map(|_| (Vec3::NAN, true));
        }
    }
    /// The turn a rule holds a held-still bot to (`set_bot_facing`), as
    /// yaw and pitch from its eyes: the same look math as its aim, with no
    /// error. Shots leave the muzzle at eye height, so aiming from the feet
    /// would send every shot over a target's head by the bot's own eye
    /// height. `None` when it has no facing hold, or its target sits right
    /// at its eyes (nothing to turn toward; its heading stays). A tracked
    /// object that is gone releases the hold.
    fn held_gaze(&mut self, bot: OwnerId) -> Option<(f32, f32)> {
        let target = self.bots.brains.get(&bot)?.rules_facing.clone()?;
        // Where the target is now; a gone object takes the hold with it.
        let at = match &target {
            FacingTarget::Point(at) => Vec3::from(*at),
            FacingTarget::Object(o) => match self.object_centre(*o) {
                Some(at) => at,
                None => {
                    let brain = self.bots.brains.get_mut(&bot).unwrap();
                    brain.rules_facing = None;
                    return None;
                }
            },
        };
        let eyes: Vec3 = self.peers.get(&bot)?.player.eye();
        let d = at - eyes;
        if d.length() < 1e-3 {
            return None;
        }
        Some((yaw_to(d), d.y.atan2(flat(d).length()).clamped(-1.5, 1.5)))
    }
    /// A bot the rules hold still, or one a player rides or carries: it
    /// stands (or is moved), holding its fire, and thinks no further — an
    /// anchored intent excepted, which it walks out as pure locomotion.
    /// Whether it was held.
    fn step_held_bot(&mut self, bot: OwnerId, tick: u64) -> Result<bool> {
        // Held still by the rules: it stands, holding its fire — unless an
        // anchored intent has it walking to its anchor first.
        if self.bots.brains.get(&bot).is_some_and(|b| b.resting) {
            // The normal path below is skipped for a held bot, so its anchor
            // moves here: a follow's leader feet, a guard's post, the patrol
            // point it heads for; a flee that has run its time and a leader
            // gone for good are let go. A fleeing intent keeps a held bot in
            // place — it does not run while held.
            self.bot_follow_intent(bot, tick);
            // A rule holds its facing too: turn toward where its target is
            // now, so a moving one stays in view and a gone one is let go.
            let gaze = self.held_gaze(bot);
            let feet = Vec3::from(self.peers[&bot].player.state().feet);
            let brain = self.bots.brains.get_mut(&bot).unwrap();
            // Where it walks now, if anywhere: its anchor once it has strayed
            // past the leash that intent keeps (a follow's distance, a guard's
            // radius), or the next patrol point. Walking owns the turn while
            // it lasts; standing resumes the held gaze.
            let intent = brain
                .intent
                .as_ref()
                .filter(|_| brain.rules_locomotion)
                .map(|h| h.intent.clone());
            let walk_to = match intent {
                Some(BotIntent::Follow { distance, .. })
                    if flat(brain.home - feet).length() > distance =>
                {
                    Some(brain.home)
                }
                Some(BotIntent::Guard { radius, .. })
                    if flat(brain.home - feet).length() > radius =>
                {
                    Some(brain.home)
                }
                Some(BotIntent::Patrol { .. }) => brain.patrol_point(feet),
                _ => None,
            };
            match (walk_to, gaze) {
                // Walking owns the turn: it faces where it is going.
                (Some(at), _) => {
                    brain.yaw = yaw_to(at - feet);
                    brain.pitch = 0.0;
                }
                (None, Some((yaw, pitch))) => {
                    // The stored heading keeps step with the turn: waking or
                    // releasing the facing starts from its last gaze.
                    brain.yaw = yaw;
                    brain.pitch = pitch;
                }
                _ => {}
            }
            brain.confined = None;
            brain.objective.suspend(tick);
            brain.native_combat_tick = None;
            brain.objective_tool = false;
            brain.sequence += 1;
            let sequence = brain.sequence;
            let input = MoveInput {
                yaw: brain.yaw,
                pitch: brain.pitch.clamp(-1.5, 1.5),
                jump: self.vehicles.is_mounted(bot),
                forward: f32::from(walk_to.is_some()),
                ..Default::default()
            };
            let release = std::mem::take(&mut brain.fire_down);
            self.movement(bot, sequence, input)?;
            self.vehicles.set_fire(bot, false);
            if release && !self.abort_bot_hand_charge(bot)? {
                let _ = self.weapon_trigger(bot, false, Vec3::ZERO, false);
            }
            return Ok(true);
        }
        // Ridden by a player who steers it, or carried by one
        // (`mountObject`): its brain rests.
        if self.riding.driver_of(bot).is_some() || self.riding.is_riding(bot) {
            let brain = self.bots.brains.get_mut(&bot).unwrap();
            brain.confined = None;
            brain.objective.suspend(tick);
            brain.native_combat_tick = None;
            brain.objective_tool = false;
            let release = std::mem::take(&mut brain.fire_down);
            self.vehicles.set_fire(bot, false);
            if release && !self.abort_bot_hand_charge(bot)? {
                self.weapon_trigger(bot, false, Vec3::ZERO, false)?;
            }
            return Ok(true);
        }
        Ok(false)
    }
    /// Its kind's own rules each tick: a swimmer out of water in a
    /// mini-game lasts only so long (the Shark's `hFishOutOfWater`), and its
    /// emote plays once each life (a zombie's arms out ahead). Whether it
    /// died of them.
    fn bot_kind_rules(
        &mut self,
        bot: OwnerId,
        wet: bool,
        feet: [f32; 3],
        tick: u64,
    ) -> Result<bool> {
        let gasping = self.bots.brains[&bot]
            .kind
            .out_of_water_seconds
            .filter(|_| !wet && self.game_of(bot).is_some());
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        brain.dry = if gasping.is_some() { brain.dry + 1 } else { 0 };
        if gasping.is_some_and(|seconds| brain.dry as f32 >= seconds * 120.0) {
            brain.dry = 0;
            self.kill(bot, None, combat::DamageKind::Suicide, None)?;
            return Ok(true);
        }
        // Harm on touch, whatever it is doing (`ability`).
        self.bot_contact(bot, tick)?;
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        // Its kind's emote, once each life (a zombie's arms out ahead).
        if !brain.posed {
            brain.posed = true;
            if let Some(name) = brain.kind.emote.clone() {
                self.emote_cue(
                    tick,
                    crate::presentation::CueKind::Emote { actor: bot, name },
                    feet,
                );
            }
        }
        Ok(false)
    }
    /// What it does with its hands and feet this tick, once its mind is
    /// made up: the trigger (tapped, held or let go to fire a charge), the
    /// move, a callout, a bite, an objective's tool and seat, and the
    /// weapon it takes out for the fight.
    fn bot_act(&mut self, bot: OwnerId, tick: u64, sequence: u64, act: Act) -> Result<()> {
        let Act {
            input,
            wanted,
            behaviour,
            weapon,
            bite,
            native,
            native_choice,
            target,
            fire,
            grabbing,
            gunning,
            vehicle_weapon,
            charged_ready,
            mounted_charging,
            objective,
            goof_trigger,
            breach,
            callout,
        } = act;
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        // Tap the trigger so semi-automatic weapons keep firing; a tool
        // that holds (as its data says, or reaching or holding now) keeps
        // it down.
        let charging = weapon.is_some_and(|w| w.charge);
        let held_down = grabbing || charging || weapon.is_some_and(|w| w.hold);
        // Each bot taps on its own beat, so gunners do not fire in unison.
        let beat = cadence::beat(bot, cadence::salt::FIRE, tick, 40);
        let pulse = fire && !held_down && beat && bite.is_none();
        // A charged weapon is held until letting go fires it, then let go.
        let pulse = pulse
            || fire
                && charging
                && (if vehicle_weapon {
                    charged_ready || !mounted_charging && beat
                } else {
                    self.weapons
                        .image_state(ActorId(bot), 0)
                        .is_some_and(|(image, state)| image.fires_on_release(state))
                });
        let bites = bite.as_ref().filter(|_| fire && tick >= brain.next_bite);
        if let Some(m) = bites {
            brain.next_bite = tick + (m.seconds * 120.0).round() as u64;
        }
        // A body's hit pulls no trigger. Native hand charge releases are
        // authorized only on its fair Ready turn and then validated postmove.
        let mut fire = fire && bite.is_none();
        // A gun seat fires the shot the chooser planned and found worth it
        // to its side (`hand_combat::choose`), as a hand weapon does.
        if vehicle_weapon {
            fire &= matches!(native, hand_combat::Decision::Ready(_));
        }
        let mut desired_down = fire && !pulse;
        let last_down = brain.fire_down;
        // A wind-up off target for a tick is kept while its target still
        // stands and the kind's hold time since it was last on target has
        // not run out: a moving enemy is not a reason to start again. On
        // target is firing, or the native chooser's live intent for it (a
        // charge it holds until its release is authorized).
        if charging && (fire || native_choice.is_some()) {
            brain.wind_up_on_target = tick;
        }
        // The attack a wind-up is for still stands: its enemy still in
        // sight, or remembered (a body a step away, round a corner or
        // behind a pillar, drops out of view for a moment), within the
        // kind's hold time since it was last on target. One rule for both
        // hand paths, the native chooser's and the scripted weapons'.
        let attack_stands = (target.is_some() || brain.memory.is_some_and(|k| tick < k.expires))
            && behaviour::paused_hold(brain.wind_up_on_target, tick, brain.kind.hold());
        let winding = !vehicle_weapon
            && charging
            && !fire
            && self
                .weapons
                .image_state(ActorId(bot), 0)
                .is_some_and(|(image, _)| {
                    charged_control::keeps_wind_up(last_down, image, attack_stands)
                });
        desired_down |= winding;
        let mut cancel_hand_charge = !fire && charging && !vehicle_weapon && last_down && !winding;
        if !vehicle_weapon && !matches!(native, hand_combat::Decision::Unsupported) {
            if let Some((image, image_state)) = self.weapons.image_state(ActorId(bot), 0) {
                let tracking_charge = charged_control::keeps_wind_up(
                    last_down,
                    image,
                    native_choice.is_some() || attack_stands,
                );
                // The unchanged participant/equipment intent owns this live
                // wind-up even if range temporarily selected Return/Wander.
                // Objective tool controls below still cancel/preempt it.
                let decision = hand_combat::trigger(
                    image,
                    image_state,
                    last_down,
                    fire && native_choice.is_some() || tracking_charge,
                    fire && matches!(native, hand_combat::Decision::Ready(_)),
                );
                desired_down = decision.down;
                cancel_hand_charge = decision.abort_charge;
            } else {
                desired_down = false;
            }
        }
        let objective_tool = objective.is_some_and(|view| view.trigger.is_some());
        let previous_objective_tool = brain.objective_tool;
        brain.objective_tool = objective_tool;
        if objective_tool {
            // Do not validate a manipulation trigger against yesterday's
            // hostile weapon intent at the post-movement launch gate.
            brain.native_combat_tick = None;
            desired_down = objective.unwrap().trigger.unwrap();
            cancel_hand_charge |= charging && last_down && !previous_objective_tool;
        } else if previous_objective_tool {
            desired_down = false;
            cancel_hand_charge |= charging && last_down;
        }
        if let Some(action) = breach {
            brain.native_combat_tick = None;
            desired_down = action.ready && !last_down;
            cancel_hand_charge |= charging && last_down;
        }
        if let Some(down) = goof_trigger {
            // A goof's click owns the trigger: pressed and let go as a
            // player fidgets, a wind-up's early release and all, never put
            // away as a fight's wind-up off target would be.
            desired_down = down;
            cancel_hand_charge = false;
        }
        brain.acted.trigger = if goof_trigger.is_some() {
            Some(act::Trigger::Goof)
        } else if breach.is_some() {
            Some(act::Trigger::Breach)
        } else if objective_tool {
            Some(act::Trigger::Objective)
        } else {
            (fire || desired_down).then_some(act::Trigger::Fight)
        };
        // Releasing a ready mounted charge is the firing control itself.
        // Preserve that intent before `fire` becomes the requested button
        // state; cancellation would otherwise erase the native charge before
        // the ordinary trigger-release executor could consume it.
        let mounted_release = fire
            && vehicle_weapon
            && charging
            && charged_ready
            && pulse
            && last_down
            && !objective_tool
            && !previous_objective_tool;
        let mut fire_changed = desired_down != last_down;
        fire = desired_down;

        brain.fire_down = desired_down;
        if cancel_hand_charge {
            self.abort_bot_hand_charge(bot)?;
        }
        if !fire && vehicle_weapon {
            self.vehicles.set_fire(bot, false);
            if !mounted_release && let Some(w) = &mut self.vehicles.world {
                w.cancel_weapon_charge(bri_vehicles::OccupantId(bot));
            }
        }
        // Preserve the brain's world aim before a seat converts look into
        // steering or a relative passenger angle.
        let direction = Vec3::new(
            input.yaw.sin() * input.pitch.cos(),
            input.pitch.sin(),
            -input.yaw.cos() * input.pitch.cos(),
        );
        self.bots.brains.get_mut(&bot).unwrap().pressed = input;
        let input = self.bot_seated_input(bot, input, wanted, behaviour, tick, objective)?;
        self.movement(bot, sequence, input)?;
        self.bot_opens_door(bot, tick);
        if let Some(line) = callout {
            self.team_say(bot, line, tick)?;
        }
        if let (Some(m), Some(seen)) = (bites, target) {
            self.bot_bite(bot, seen.owner, m, tick)?;
        }
        if self.bot_gone(bot) {
            return Ok(());
        }
        if behaviour == Behaviour::Objective {
            if let Some(view) = objective {
                // The step's tool slot as planned; one emptied since (the
                // item dropped, thrown or taken by the rules) fails the step,
                // which plans again, rather than the bot's whole turn.
                let filled = |slot: usize| {
                    self.weapons
                        .actor(ActorId(bot))
                        .is_some_and(|a| a.inventory.get(slot).is_some_and(Option::is_some))
                };
                if let Some(slot) = view.equip
                    && !filled(slot)
                {
                    self.bots
                        .brains
                        .get_mut(&bot)
                        .unwrap()
                        .objective
                        .fail(tick, "objective tool slot emptied");
                } else if let Some(slot) = view.equip
                    && self
                        .weapons
                        .actor(ActorId(bot))
                        .is_some_and(|a| a.selected != Some(slot))
                {
                    self.abort_bot_hand_charge(bot)?;
                    self.equip_tool(bot, Some(slot))?;
                    // The newly selected image has its own trigger state.
                    fire_changed = true;
                }
                if let Some((vehicle, seat)) = view.board
                    && self.try_bot_board(bot, vehicle, seat, tick)?
                {
                    self.bots.brains.get_mut(&bot).unwrap().objective.boarded();
                }
            }
            self.bot_objective_act(bot, tick)?;
            if self.bot_gone(bot) {
                return Ok(());
            }
        }
        if let Some(action) = breach
            && self
                .weapons
                .actor(ActorId(bot))
                .is_some_and(|a| a.selected != Some(action.slot))
        {
            self.abort_bot_hand_charge(bot)?;
            self.equip_tool(bot, Some(action.slot))?;
            self.bots.brains.get_mut(&bot).unwrap().fire_down = false;
            return Ok(());
        }
        if breach.is_none()
            && (behaviour != Behaviour::Objective
                || gunning
                || objective.is_some_and(|view| view.enemy.is_some()))
            && target.is_some()
            && !self.vehicles.weapon_seat(bot)
        {
            if let Some(choice) = native_choice {
                // The choice was made against this tick's tools and seat
                // before the bot acted on anything; its own turn can since
                // have changed them (a goof dropped the tool, a rule's hook
                // took it, the bot left the gun seat a seat gun's choice was
                // for). A choice whose slot no longer holds anything is a
                // plan that failed, seen: it is dropped, and the next tick
                // chooses again from what the bot has.
                let holds = |a: &bri_weapons::Actor| {
                    a.inventory.get(choice.slot).is_some_and(Option::is_some)
                };
                if self.weapons.actor(ActorId(bot)).is_some_and(|a| !holds(a)) {
                    let brain = self.bots.brains.get_mut(&bot).unwrap();
                    brain.combat.forget_intent();
                    brain.fire_down = false;
                    return Ok(());
                }
                if self
                    .weapons
                    .actor(ActorId(bot))
                    .is_some_and(|a| a.selected != Some(choice.slot))
                {
                    self.abort_bot_hand_charge(bot)?;
                    self.equip_tool(bot, Some(choice.slot))?;
                    self.bots.brains.get_mut(&bot).unwrap().fire_down = false;
                    return Ok(());
                }
            } else if matches!(native, hand_combat::Decision::Unsupported) {
                self.bot_arm(bot)?;
            }
        }
        if fire_changed || (pulse && matches!(native, hand_combat::Decision::Unsupported)) {
            if self.vehicles.weapon_seat(bot) {
                let _ = self.command(
                    bot,
                    sequence,
                    Command::WeaponTrigger {
                        down: fire && !pulse,
                    },
                );
                return Ok(());
            }
            let down = desired_down;
            if self.weapons.image_state(ActorId(bot), 0).is_some() || !down {
                // A bot's look reaches the host with its trigger.
                let _ = self.weapon_trigger(bot, down, direction, false);
                if down {
                    if breach.is_some() {
                        self.bot_breach_pressed(bot, tick);
                    }
                    self.note_shot(bot);
                    let target = target.map(|s| s.owner);
                    self.surprise_fired(bot, native_choice, target, tick);
                }
            }
        }
        Ok(())
    }
    /// The way to its goal: swum straight in water; otherwise a route the
    /// planner searches toward it a slice at a time, waypoints taken as
    /// reached, a chase given up where its best route cannot reach the
    /// enemy (unless a door it may open stands across the way), and a near
    /// interaction point finished by the ordinary motor. The next waypoint.
    #[allow(clippy::too_many_arguments)]
    fn bot_path(
        &mut self,
        bot: OwnerId,
        feet: Vec3,
        body: &Body,
        mut costs: crate::route::Costs,
        swim: Option<f32>,
        state: &crate::player::PlayerState,
        tick: u64,
    ) -> Option<Waypoint> {
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        let home = brain.home;
        if brain.settled
            && brain
                .path_stop
                .is_some_and(|(at, _)| feet.distance(at) > body.width.max(crate::nav::CELL))
        {
            brain.settled = false;
            brain.path_stop = None;
            brain.partial_route = None;
            brain.out_of_reach = None;
            brain.progress.reset();
        }
        if !brain.settled {
            brain.path_stop = None;
        }
        let mut wanted = None;
        if let Some(height) = swim {
            // In water it swims straight there, keeping to the water.
            brain.plan.clear();
            brain.search = None;
            if let Some(goal) = brain.goal
                && let Some((water, _)) = self.simulation.liquid_at(state.feet, height)
            {
                let to = crate::water::swim_point(water, goal.point(home), height);
                if to.distance(feet) < 0.8 {
                    brain.settled = true;
                    if matches!(brain.goal, Some(Goal::Wander(_) | Goal::Home)) {
                        brain.goal = None;
                    }
                } else {
                    wanted = Some(Waypoint::walk(to));
                }
            }
        } else if let Some(goal) = brain.goal {
            let point = goal.point(home);
            if brain.plan.is_empty() && brain.search.is_none() && !brain.settled {
                // On a long way to an objective each bot (each life of it)
                // leans its own way (`Costs::veer`), so a side spreads over
                // the ways there instead of filing down one. A near one (a
                // ball it is closing on) it takes straight.
                if matches!(goal, Goal::Objective(_)) && flat(point - feet).length() > VEER_FROM {
                    let life = self.peers.get(&bot).map_or(0, |p| p.combat.spawn_tick);
                    costs.veer = (bot << 32) ^ life | 1;
                }
                let search = Search::with(feet, point, SEARCH_BOUND, costs);
                let search = if matches!(goal, Goal::Chase(_) | Goal::Search(_))
                    && (point.y - feet.y).abs() > body.step
                {
                    search
                        .prefer_goal_floor()
                        .limited(crate::nav::EXPANSIONS_PER_TICK)
                } else {
                    search
                };
                brain.search = Some(if matches!(goal, Goal::Stand(_)) {
                    search.limited(STAND_EXPANSIONS)
                } else {
                    search
                });
            }
            // Where a chase's route ends short of its enemy, and the enemy.
            let mut gave_up = None;
            if brain.search.is_some() {
                let physics = &self.simulation.physics;
                let simulation = &self.simulation;
                let terrain = |o: Vec3, d: Vec3, r: f32| simulation.terrain_ray(o, d, r);
                let waters = simulation.liquids();
                // Living bodies a takeoff must not climb into, nor a
                // pulled straight walk cut through (`nav::pull`).
                let (bodies, motions): (Vec<(Vec3, Vec3)>, Vec<Vec3>) = {
                    self.peers
                        .iter()
                        .filter(|(o, p)| **o != bot && p.combat.alive)
                        .map(|(_, p)| {
                            let (lo, hi) = p.player.world_bounds();
                            (
                                (Vec3::from(lo), Vec3::from(hi)),
                                Vec3::from(p.player.state().velocity),
                            )
                        })
                        .unzip()
                };
                // A map door the package marked for bots to open is not in
                // their way: they walk to it and open it.
                let passable = simulation.bot_passable();
                let solid = |handle: rapier3d::prelude::ColliderHandle,
                             _: &rapier3d::prelude::Collider| {
                    !passable.contains(&handle)
                };
                let ground = Ground {
                    physics,
                    terrain: &terrain,
                    passages: simulation.passages(),
                    waters: &waters,
                    bodies: &bodies,
                    motions: &motions,
                    solid: &solid,
                };
                let at = match self.bots.navs.iter().position(|(b, _)| *b == *body) {
                    Some(at) => at,
                    None => {
                        let mut nav = Nav::default();
                        nav.begin_tick();
                        self.bots.navs.push((body.clone(), nav));
                        self.bots.navs.len() - 1
                    }
                };
                let (bots_navs, brains) = (&mut self.bots.navs, &mut self.bots.brains);
                let nav = &mut bots_navs[at].1;
                let brain = brains.get_mut(&bot).unwrap();
                let search = brain.search.as_mut().unwrap();
                if let Some(mut found) = search.step(nav, &ground, body) {
                    // Keep the frontier for short or backwards detours. A long
                    // productive leg is worth walking before the search finishes.
                    if let Found::Partial(path) = &mut found
                        && search.can_resume()
                    {
                        let pursuit = !body.conservative
                            && matches!(
                                goal,
                                Goal::Chase(_) | Goal::Search(_) | Goal::Objective(_)
                            );
                        // Replan a partial climb on its landing, before the
                        // path crosses the wrong floor beneath the goal.
                        if pursuit
                            && let Some(end) = path.last().map(|w| w.feet)
                            && (point.y - end.y).abs() > crate::nav::ARRIVAL_HEIGHT
                            && (point.y - feet.y).abs() - (point.y - end.y).abs() >= body.height
                            && let Some(i) = path
                                .iter()
                                .rposition(|w| (w.feet.y - end.y).abs() > crate::nav::HINT_BAND)
                        {
                            path.truncate(i + 2);
                        }
                        let end = path.last().map(|w| w.feet);
                        if end.is_none_or(|end| feet.distance(end) <= crate::nav::CELL)
                            || pursuit
                                && !useful_partial_progress(
                                    feet,
                                    point,
                                    end,
                                    body.width,
                                    body.height,
                                )
                        {
                            search.resume();
                            return None;
                        }
                    }
                    let explored = search.explored();
                    let confinement_radius = 2.0 * PINNED;
                    if brain.kind.weight("respawn") > 0.0
                        && !body.conservative
                        && !ground.bodies.iter().any(|(min, max)| {
                            let centre = (*min + *max) * 0.5;
                            centre.distance(feet)
                                < confinement_radius + (*max - *min).length() * 0.5
                        })
                        && flat(point - feet).length() > confinement_radius
                        && matches!(found, Found::Partial(_))
                        && brain
                            .search
                            .as_ref()
                            .is_some_and(|s| s.confined(confinement_radius))
                    {
                        let epoch = simulation.support_epoch();
                        let since = brain
                            .confined
                            .filter(|(at, _, old_epoch)| {
                                *old_epoch == epoch && at.distance(feet) <= confinement_radius
                            })
                            .map_or(tick, |(_, since, _)| since);
                        brain.confined = Some((feet, since, epoch));
                    }
                    let partial = matches!(&found, Found::Partial(_)).then(|| {
                        if brain.search.as_ref().unwrap().exhausted() {
                            PartialRoute::Exhausted
                        } else {
                            PartialRoute::Limited
                        }
                    });
                    if partial == Some(PartialRoute::Exhausted) || matches!(found, Found::Nowhere) {
                        brain.blocked_region = brain.search.as_ref().map(|s| s.region(body));
                    }
                    brain.search = None;
                    if let Found::Partial(path) = &found
                        && partial == Some(PartialRoute::Exhausted)
                        && let Some(goal) = brain.goal
                        && self
                            .bots
                            .dead_end_told
                            .get(&bot)
                            .is_none_or(|at| tick >= at + STALL_TELL_TICKS)
                    {
                        self.bots.dead_end_told.insert(bot, tick);
                        if explored <= 2 {
                            bri_console::warn(format!(
                                "bot {bot} is closed in at ({:.2}, {:.2}, {:.2}): {}",
                                feet.x,
                                feet.y,
                                feet.z,
                                nav.closed_in(&ground, body, feet)
                            ));
                        }
                        bri_console::warn(format!(
                            "bot {bot} ({}) got only part of the way from ({:.2}, {:.2}, {:.2}) toward {:?} at {:?}: {} waypoints, ending {:.2} short of it at {:?}, {explored} grid nodes reached, its body {} fit here",
                            brain.kind.id,
                            feet.x,
                            feet.y,
                            feet.z,
                            goal,
                            goal.point(brain.home),
                            path.len(),
                            path.last()
                                .map_or(f32::NAN, |w| w.feet.distance(goal.point(brain.home))),
                            path.last().map(|w| w.feet),
                            if ground.fits(body, feet, false) {
                                "does"
                            } else {
                                "does NOT"
                            }
                        ));
                    }
                    match found {
                        Found::Path(path) if !path.is_empty() => {
                            brain.partial_route = None;
                            if matches!(brain.goal, Some(Goal::Chase(_))) {
                                brain.out_of_reach = None;
                            }
                            brain.plan = crate::nav::pull(&ground, nav, body, feet, path);
                        }
                        Found::Partial(path) if !path.is_empty() => {
                            // The best route to an enemy ends where it cannot
                            // hurt them: chasing them there is worth nothing.
                            if partial == Some(PartialRoute::Exhausted)
                                && let (Some(Goal::Chase(p)), Some(end)) = (brain.goal, path.last())
                            {
                                let (across, up) = brain.reach;
                                if let Some(at) = brain.chase_feet.filter(|_| !body.conservative)
                                    && (flat(at - end.feet).length() > across
                                        || at.y - end.feet.y > up)
                                {
                                    brain.out_of_reach = Some(p);
                                    gave_up = Some((end.feet, at));
                                }
                            }
                            brain.partial_route = partial;
                            brain.segment_anchor = feet;
                            brain.plan = crate::nav::pull(&ground, nav, body, feet, path);
                        }
                        // Already as close as it gets, or nowhere to stand.
                        _ => {
                            brain.partial_route = partial;
                            brain.plan.clear();
                        }
                    }
                }
            }
            // A door it may open stands across the way on from where the
            // route ends: the enemy is in reach once it is clicked open.
            if let Some((end, at)) = gave_up
                && (self.bot_opens_way(end, at) || self.bot_breachable_way(bot, end, at, tick))
            {
                self.bots.brains.get_mut(&bot).unwrap().out_of_reach = None;
            }
            let brain = self.bots.brains.get_mut(&bot).unwrap();
            while let Some(next) = brain.plan.first() {
                let d = next.feet - feet;
                // A chassis is at a point once its side is: half its
                // footprint, never a pedestrian's tolerance.
                let near = if body.conservative {
                    (body.width * 0.5).max(1.2)
                } else {
                    0.4
                };
                // One it got nowhere toward, within a step of it (wedged
                // on a door jamb), it takes as reached, if more of the
                // route follows. (Not on the way to work a body or a brick:
                // pressing against those is the work.)
                let wedged = brain.progress.stalls() > 0
                    && !next.jump
                    && !next.crouch
                    && brain.plan.len() > 1
                    && flat(d).length() < 1.0
                    && !matches!(brain.goal, Some(Goal::Objective(_) | Goal::Interact(_)));
                // One through an opening is reached by going through; one
                // swum to by being over it, at whatever depth; one flown to
                // by standing on it after the landing.
                let reached = match next.mode {
                    Mode::Walk => {
                        next.through.is_none()
                            && (flat(d).length() < near || wedged)
                            && d.y.abs() < body.step + 0.5
                    }
                    Mode::Swim => next.through.is_none() && flat(d).length() < near.max(0.6),
                    Mode::Leap { .. } => {
                        state.grounded && flat(d).length() < near && d.y.abs() < body.step
                    }
                    Mode::Jet { .. } | Mode::Climb { .. } => {
                        state.grounded && flat(d).length() < 2.0 && d.y.abs() < body.step + 0.5
                    }
                };
                if reached {
                    brain.plan.remove(0);
                    // Waypoints may be re-created under the same stationary
                    // body after a replan. Only observed physical movement
                    // counts as headway; consuming one must not erase stalls.
                } else {
                    break;
                }
            }
            if brain.plan.is_empty() && brain.search.is_none() {
                // Walked the whole plan: arrived, or as near as it goes.
                if (body.conservative && !matches!(brain.goal, Some(Goal::Wander(_)))
                    || matches!(brain.goal, Some(Goal::Objective(_) | Goal::Home))
                    || matches!(brain.goal, Some(Goal::Chase(_) | Goal::Search(_)))
                        && brain.partial_route == Some(PartialRoute::Limited))
                    && brain.partial_route.is_some()
                {
                    // A search reaches only so far across and expands only so
                    // many nodes: a goal beyond that is gone for in segments,
                    // each from where the last ended. A segment that got
                    // nowhere is the end of the way.
                    brain.partial_route = None;
                    if feet.distance(brain.segment_anchor) > 0.5 {
                        brain.settled = false;
                    } else {
                        brain.settled = true;
                        if matches!(brain.goal, Some(Goal::Home)) {
                            brain.home_given_up = Some(feet);
                        } else if !body.conservative {
                            brain
                                .objective
                                .navigation_failed(tick, "objective navigation made no progress");
                        }
                    }
                } else {
                    brain.settled = true;
                }
                // An authored patrol keeps its stopped route until the next
                // waypoint, a corridor edit, displacement or a later retry.
                let patrol = matches!(brain.goal, Some(Goal::Wander(_)))
                    && brain
                        .intent
                        .as_ref()
                        .is_some_and(|h| matches!(h.intent, BotIntent::Patrol { .. }));
                if !patrol
                    && matches!(brain.goal, Some(Goal::Wander(_) | Goal::Home))
                    && (!body.conservative || brain.settled)
                {
                    brain.goal = None;
                }
            }
            wanted = brain.plan.first().copied();
            // Still searching the way to a goal that just moved: on along
            // the walk it was on while that heads toward it, as a player
            // keeps walking while they look where next.
            if wanted.is_none() && brain.search.is_some() {
                wanted = brain.bridge.filter(|w| {
                    let to = flat(w.feet - feet);
                    to.length() > 0.4
                        && (w.feet.y - feet.y).abs() < body.step + 0.5
                        && to.dot(flat(point - feet)) > 0.0
                });
            }
            if wanted.is_none() || !brain.plan.is_empty() {
                brain.bridge = None;
            }
            // Standing over a drop's landing, at the very edge or on a body
            // above it (a vehicle's roof, which a route from the floor
            // beneath starts under): heading for the landing itself just
            // wobbles there, so walk on toward the first of what comes
            // after it that is not underfoot until the drop carries it down.
            if let Some(next) = wanted.as_mut()
                && next.through.is_none()
                && state.grounded
                && next.feet.y < feet.y - body.step - 0.05
                && flat(next.feet - feet).length() < 0.6
            {
                let beyond = brain
                    .plan
                    .iter()
                    .skip(1)
                    .map(|w| w.feet)
                    .find(|at| flat(*at - feet).length() > 0.6)
                    .unwrap_or(point);
                if flat(beyond - feet).length() > 0.6 {
                    next.through = Some(beyond);
                }
            }
            // A grid route ends at a cell, not necessarily at the authored
            // interaction point. Finish a nearby approach with the ordinary
            // motor; the action's physical reach decides when it succeeds.
            // Include the search's arrival radius, consumed-waypoint tolerance
            // and bounded target drift rather than stopping in the gap between
            // those tolerances and an unrelated fixed one-unit cutoff.
            if wanted.is_none()
                && brain.search.is_none()
                && matches!(goal, Goal::Interact(_) | Goal::Objective(_) | Goal::Arm(_))
                && flat(point - feet).length()
                    < crate::nav::ARRIVAL_RADIUS + if body.conservative { 1.2 } else { 0.4 } + 0.2
                && flat(point - feet).length() > 0.1
                && (point.y - feet.y).abs() < body.step + 0.5
            {
                wanted = Some(Waypoint::walk(point));
            }
        }
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        if brain.settled {
            brain.path_stop.get_or_insert((feet, tick));
        }
        wanted
    }
    fn step_bot(&mut self, bot: OwnerId, tick: u64, changes: &[(Vec3, Vec3)]) -> Result<()> {
        if let Some(brain) = self.bots.brains.get_mut(&bot) {
            brain.driving = None;
        }
        if self.bots.failing == Some(bot) {
            anyhow::bail!("this bot's steps were made to fail");
        }
        // A rule's hook in an earlier bot's turn this tick took it away.
        if self.bot_gone(bot) {
            return Ok(());
        }
        if self.bots.brains[&bot].objective.drive(self, bot).is_none() {
            self.promote_bot_seat(bot)?;
        }
        self.bot_note_context(bot);
        let Some(peer) = self.peers.get(&bot) else {
            return Ok(());
        };
        if !peer.combat.alive {
            return self.step_dead_bot(bot, tick);
        }
        // Zero-delay spawn policy runs in this tick's event phase before
        // this new body may make its first autonomous attack.
        if peer.combat.spawn_tick == tick
            && self.bots.brains[&bot].brick.is_some_and(|brick| {
                self.simulation.state().bricks.get(&brick).is_some_and(|b| {
                    b.events
                        .iter()
                        .any(|r| r.enabled && r.input.eq_ignore_ascii_case("onBotSpawn"))
                })
            })
        {
            return Ok(());
        }
        if self.step_held_bot(bot, tick)? {
            return Ok(());
        }
        if !self.seated(bot) {
            let brain = self.bots.brains.get_mut(&bot).unwrap();
            brain.vehicle_since = None;
            brain.hull = None;
            brain.sweep = None;
            brain.edge_stop = false;
            brain.traffic_pass = None;
            brain.run_up = None;
            brain.vehicle_headway.clear();
            brain.mount_anchor = None;
        }
        self.bot_follow_intent(bot, tick);
        let peer = &self.peers[&bot];
        let state = peer.player.state().clone();
        let own_feet = Vec3::from(state.feet);
        let eye = self
            .bot_weapon_origin(bot)
            .unwrap_or_else(|| peer.player.eye());
        // The legs its body can take now, costed from its own tuning: jets
        // when it can lift itself and its kind flies at all.
        let fly_weight = self.bots.brains[&bot].kind.weight("fly");
        // A kind that keeps to its water (`moves: swim`) swims there by
        // itself and takes no swim or jet legs.
        let walker = self.bots.brains[&bot].kind.moves != Moves::Swim;
        let costs = crate::route::Costs {
            swim: walker.then(|| crate::route::Swim::of(peer.player.tuning())),
            jets: (walker && !self.seated(bot))
                .then(|| crate::route::Jets::of(peer.player.tuning(), state.energy, fly_weight))
                .flatten(),
            veer: 0,
        };
        let driving = self.bot_vehicle_body(bot);
        let (feet, mut body) = driving
            .clone()
            .unwrap_or_else(|| (own_feet, Body::of(peer.player.tuning(), 1.0)));
        // Jets that break a fall make a high edge a way down, as for a
        // player: walked off, braked near the floor (`route::brake_fall`).
        if driving.is_none()
            && costs
                .jets
                .as_ref()
                .is_some_and(|jets| jets.seconds >= JET_DROP_SECONDS)
        {
            body.drop = body.drop.max(JET_DROP);
        }
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        brain.navigate_as(&body);
        brain.collision_changed(feet, &body, changes);
        if driving.is_some() {
            let mounted = self.mounted(bot).map(|(vehicle, _)| vehicle);
            let brain = self.bots.brains.get_mut(&bot).unwrap();
            if brain.mount_anchor.map(|(v, _)| v) != mounted {
                brain.mount_anchor = mounted.map(|v| (v, feet));
            }
        }
        let mut leash = self.bots.brains[&bot].leash(driving.is_some());
        // A passenger goes where its driver takes it: however far that is
        // from its brick, it keeps its enemy (a gunner fights on).
        if driving.is_none() && self.seated(bot) {
            leash.at = feet;
        }
        // A swimmer in water: how tall it is, to keep it under.
        // The live motor tuning already includes scale and posture.
        let height = crate::water::body_height(&state, peer.player.tuning());
        let water = self.simulation.liquid_at(state.feet, height);
        let swim = (self.bots.brains[&bot].kind.moves == Moves::Swim
            && water.is_some_and(|(_, covered)| covered >= SWIM_COVERAGE))
        .then_some(height);
        let wet = water.is_some();
        if self.bot_kind_rules(bot, wet, state.feet, tick)? {
            return Ok(());
        }
        self.bot_crossed(bot);
        self.surprise_settle(bot, tick);
        let brain = &self.bots.brains[&bot];
        let mut sight = self.bot_sight(bot, brain, eye);
        // A crossing immediately after direct sight can carry that last
        // observation through the opening. It never reads the hidden body.
        let followed = brain
            .memory
            .filter(|k| {
                Some(k.subject) == brain.target
                    && sight.target.is_none()
                    && tick < k.expires
                    && self.bot_enemy(bot, &brain.kind, k.subject)
            })
            .and_then(|k| {
                self.crossings
                    .last_of(ObjectRef::Player(k.subject))
                    .filter(|c| tick.saturating_sub(c.tick) <= 2 && c.tick >= k.observed)
                    .map(|c| Knowledge {
                        at: c.carry.transform_point3(k.at),
                        ..k
                    })
            });
        self.bots.brains.get_mut(&bot).unwrap().resume_scan = sight.resume;
        let Hand {
            native,
            native_choice,
            held,
            bite,
            weapon,
        } = self.bot_hand(bot, sight.target, tick)?;
        // A bite reaches a seated enemy at the hull it sits in, where the
        // bite wears that down (`bot_bite`): that is where it goes, what it
        // looks at, and what it measures its reach to.
        if let (Some(seen), Some(melee)) = (sight.target.as_mut(), bite.as_ref())
            && let Some((_, at)) = self.bite_hull(melee, seen.owner, eye)
        {
            let floor = Vec3::new(at.x, feet.y.min(at.y), at.z);
            seen.feet = floor;
            seen.real = floor;
            seen.aim = at;
            // Its attack aims half a unit below an eye (`bot_act`).
            seen.eye = at + Vec3::Y * 0.5;
        }
        let (hurt_by, threat) = self.bot_evidence(bot, sight.target, feet, tick);
        // Hurt to its kind's `flee_below`, or told to run (`intents`): what
        // it runs from.
        let flee_from = self.bot_flee_from(
            bot,
            sight.target.map(|seen| seen.real),
            hurt_by.or(threat).or(self.bots.brains[&bot].memory),
        );
        // Holding something with its tool: carry it to open space to throw.
        let holding = self.held_by(bot).is_some();
        let grabbing = holding || self.is_reaching(bot);
        let interaction_enemy = sight
            .target
            .map(|s| Knowledge {
                subject: s.owner,
                at: s.real,
                observed: tick,
                expires: tick + ticks(self.bots.brains[&bot].kind.memory_seconds),
            })
            .or(self.bots.brains[&bot].memory)
            .or(hurt_by)
            .filter(|_| leash.holds(feet));
        let vehicle_weapon = self.bot_vehicle_weapon(bot).is_some();
        let can_retaliate = vehicle_weapon
            || self.bot_spare_gun(bot, tick).is_some()
            || self.bots.brains[&bot].kind.body_attack()
            || hand_combat::has_possible_attack(self, bot);
        let ranged_in_hand = held.is_some_and(|w| !w.melee);
        let objective = self.bot_objective(bot, tick).filter(|view| {
            // A carrier keeps delivering (it shoots back on the way); one
            // that can shoot back on the way does not stop for a hurt from
            // an enemy it sees.
            if view.committed
                || view.feet_only()
                    && ranged_in_hand
                    && threat.is_some_and(|k| sight.target.is_some_and(|s| s.owner == k.subject))
            {
                return true;
            }
            // A different visible hostile is an ordinary combat interruption,
            // not execution of the retained intended-participant action.
            view.enemy
                .is_none_or(|target| sight.target.is_none_or(|seen| seen.owner == target))
        });
        // Far on foot from where an objective's next step needs only its
        // feet (not carrying its delivery yet), a vehicle on the way there is
        // worth taking as a player would (`bot_interaction`): the
        // objective's point is where the drive must serve.
        let objective_to = objective
            .filter(|view| {
                view.feet_only()
                    && !view.committed
                    && !view.waiting
                    && driving.is_none()
                    && !self.seated(bot)
                    && flat(view.point - feet).length() > OBJECTIVE_DRIVE_FROM
            })
            .map(|view| view.point);
        // Objective reservations use the bot itself as their subject. Hand a
        // reservation the objective moved on from back before combat
        // discovery sees it and mistakes it for a failure. Successful policy
        // progress must not cool down the next action on the same physical
        // resource. One left when the objective ended is the opportunity's
        // to judge (`bot_interaction` hands back what it no longer wants).
        if self
            .bots
            .claims
            .owner_claim(bot, tick)
            .is_some_and(|claim| {
                claim.subject == bot
                    && objective.is_some_and(|view| view.resource != Some(claim.resource))
                    && !(objective_to.is_some()
                        && matches!(claim.resource, claims::Resource::Seat { .. }))
            })
        {
            self.bots.claims.release_interaction(bot);
        }
        // A live objective reservation is not a combat opportunity. Both use
        // the same advisory leases, occupancy and native action admission.
        // Nor is anything taken up before its planning turn in a new game
        // or round has said what that game asks (the body it would push at
        // an enemy may be the game's own ball).
        let unplanned = self.bots.brains[&bot].objective.unplanned();
        if unplanned {
            self.bots.claims.release_owner(bot);
        }
        let opportunity = if unplanned || objective.is_some_and(|view| view.resource.is_some()) {
            None
        } else {
            self.bot_interaction(
                bot,
                interaction_enemy,
                objective.is_none(),
                objective_to,
                tick,
            )
        };
        let objective_holding = objective
            .and_then(|view| view.held)
            .is_some_and(|target| self.held_by(bot) == Some(target));
        let objective_hold_control = objective.is_some_and(|view| {
            view.trigger.is_some() && matches!(view.resource, Some(claims::Resource::Body { .. }))
        });
        let Shot {
            crew_ready,
            attack_clear,
            ally_in_way,
            harm,
            mounted_charging,
            charged_ready,
            target_velocity,
        } = self.bot_shot(bot, weapon, sight.target, eye, tick);

        // A known noncombat body/tool cannot resolve a threat by staring at
        // it. Keep its useful objective; unknown scripted attacks retain their
        // existing behavior rather than being silently classified as harmless.
        // At a body an opponent is also moving, staying engaged in the
        // contest keeps this side's intention live (`contest::engaged`).
        let contest_engaged = objective
            .and_then(|view| view.resource)
            .is_some_and(|resource| contest::engaged(self, bot, resource, feet));
        self.bots.brains.get_mut(&bot).unwrap().contest_body = objective
            .and_then(|view| view.resource)
            .and_then(|resource| match resource {
                claims::Resource::Body { vehicle } => Some(vehicle),
                claims::Resource::Seat { .. } => None,
            });
        // How much going after the enemy in sight is worth (`bot_menace`):
        // nothing when it cannot hurt them; with nothing at stake, all of
        // it; more for one that hurt it; at play, all of it for one that
        // contests the body it works or that the play names, less for one
        // armed elsewhere and less still for one unarmed.
        let menace = self.bot_menace(
            objective.as_ref(),
            sight.target,
            threat,
            contest_engaged,
            can_retaliate,
        );
        let mounted = self.mounted(bot).map(|(vehicle, _)| vehicle);
        let allies = self.claim_allies(bot, tick);
        // A teammate has the body it works: it covers it (`contest::cover`).
        let cover = objective.and_then(|view| {
            contest::cover(self, bot, view.resource?, feet, view.heading).map(|point| (point, view))
        });
        // Nothing to attack with (a driver has its chassis), an enemy about
        // and no peaceful objective: it arms itself from a weapon in sight
        // before it goes after anyone. Armed and in a game, a better weapon
        // in sight is an upgrade it may go for (`arming`).
        let enemy_known =
            sight.target.is_some() || threat.is_some() || self.bots.brains[&bot].memory.is_some();
        let enemy_distance = sight
            .target
            .map(|seen| seen.feet)
            .or(self.bots.brains[&bot].memory.map(|k| k.at))
            .map(|at| flat(at - feet).length());
        // It arms with nothing to fight with and an enemy about, or
        // upgrades in a game with nothing else at stake.
        let wants_arm = driving.is_none()
            && (!can_retaliate || objective.is_none())
            && self.bots.brains[&bot].kind.weapons
            && self.bots.brains[&bot].kind.weight("arm") > 0.0
            && if can_retaliate {
                self.game_of(bot).is_some()
            } else {
                enemy_known
            };
        let arm = if wants_arm {
            arming::arm_point(self, bot, feet, enemy_distance, can_retaliate, tick)
        } else {
            self.bots.brains.get_mut(&bot).unwrap().arming.clear();
            None
        };
        // A spawn-protected target is watched; its reaction waits until it
        // can be hurt.
        let damageable = sight.target.is_none_or(|s| !self.spawn_protected(s.owner));
        // What guards the surprise chooser: carrying an objective, urgency.
        let carrying = objective_holding || self.surprise_carrying(bot, objective.as_ref());
        let gate = self.surprise_gate(bot, feet, carrying, threat, tick);
        // Hurt just now, and it matters (low health, or from close by).
        let hurt_now = hurt_by.is_some() && gate.urgent;
        let flanks = sight.target.map_or([None, None], |seen| {
            self.surprise_flanks(bot, feet, seen.real)
        });
        // Teammates' intents, and what this bot exposes to them (`team`).
        // A kind with no teamwork pays nothing for them.
        let intents = if self.bots.brains[&bot].kind.team.teamwork > 0.0 {
            self.team_intents(bot, tick)
        } else {
            Vec::new()
        };
        let seats = self.team_seats(bot);
        let mount = self.mounted(bot).map(|(v, _)| v);
        let sightline = if driving.is_none() {
            self.team_sightline(
                bot,
                eye,
                sight
                    .target
                    .map(|s| s.real)
                    .or(self.bots.brains[&bot].memory.map(|k| k.at)),
            )
        } else {
            None
        };
        let carries = driving.as_ref().and_then(|_| self.team_carries(bot, feet));
        // Going to find the game (`explore`): a place to look, when it
        // knows of no fight, has no objective, and enemies play.
        let memory = self.bots.brains[&bot].search_knowledge(tick);
        self.bots.brains.get_mut(&bot).unwrap().explore.note(
            feet,
            memory,
            body.width,
            body.step,
            body.height,
            tick,
        );
        let explore_to = (!self.bots.brains[&bot].tethered()
            && sight.target.is_none()
            && memory.is_none()
            && threat.is_none()
            && objective.is_none()
            && swim.is_none()
            // A passenger goes where its driver takes it.
            && (driving.is_some() || !self.seated(bot))
            && self.bot_enemies_about(bot, &self.bots.brains[&bot].kind))
        .then(|| self.bot_explore_target(bot, feet, eye, &body, &intents, tick))
        .flatten();
        // Whether it may respawn itself, trapped: not while it rides, nor
        // where a respawn it chose brought it (it would only come back),
        // and only as the game's rules let a player (`allow_suicide`).
        let confinement_radius = 2.0 * PINNED;
        let epoch = self.simulation.support_epoch();
        let other_near = self.bots.brains[&bot].confined.is_some()
            && self.peers.iter().any(|(owner, peer)| {
                *owner != bot
                    && peer.combat.alive
                    && Vec3::from(peer.player.state().feet).distance(feet)
                        < confinement_radius + peer.player.tuning().width
            });
        let respawn_worth = {
            let brain = self.bots.brains.get_mut(&bot).unwrap();
            let (began, ended) = match brain.life {
                Some((at, ended)) if at.is_finite() => (at, ended),
                Some((_, ended)) => (feet, ended),
                None => (feet, false),
            };
            let ended = ended
                && trap_distance(feet, began, state.grounded || wet || state.jetting)
                    <= 2.0 * PINNED;
            brain.life = Some((began, ended));
            brain.confined = valid_confinement(brain.confined, feet, epoch, other_near)
                .filter(|_| brain.kind.weight("respawn") > 0.0);
            let confined_worth = brain
                .confined
                .filter(|_| state.grounded && !wet)
                .map_or(0.0, |(at, since, _)| trapped(Some((at, since, tick))));
            let worth = trapped(brain.pinned).max(confined_worth);
            if worth > 0.0
                && !ended
                && self.mounted(bot).is_none()
                && self.package_policy("suicide", bot).is_ok()
            {
                worth
            } else {
                0.0
            }
        };
        let simulation = &self.simulation;
        let clear = move |a: Vec3, b: Vec3| {
            let d = b - a;
            super::admin_players::world_ray(simulation, a, d.normalize_or_zero(), d.length())
                .is_none()
        };
        // Pressure multiplies only objective utility. Avoid walking every
        // team roster when the bot has no objective to score.
        let deficit = if objective.is_some() && self.bots.brains[&bot].kind.team.pressure != 0.0 {
            self.team_deficit(bot)
        } else {
            0.0
        };
        // The target it went after died or left (not merely out of sight).
        let target_gone = self.bots.brains[&bot]
            .choice_was
            .target
            .is_some_and(|t| !self.peers.get(&t).is_some_and(|p| p.combat.alive));
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        let kind = brain.kind.clone();
        // The grounded objective owns its hold controls, including ordinary
        // release of a different body caught by the real ray. Legacy carry
        // must not take over that recovery or start a combat swing.
        if !holding || objective_hold_control {
            brain.carry = None;
        } else if brain.carry.is_none() {
            brain.carry = Some(Carry {
                to: Spot::Looking(0),
                since: tick,
                swing: None,
            });
        }
        // Where to throw from, looked for over as many ticks as the shared
        // ray budget takes.
        if let Some(Spot::Looking(from)) = brain.carry.map(|c| c.to) {
            let to = self.bot_open_spot(bot, feet, from);
            if let Some(carry) = self.bots.brains.get_mut(&bot).unwrap().carry.as_mut() {
                carry.to = to;
            }
        }
        // Alone at the controls, the free gun a seat away is its weapon,
        // but for one the chassis runs down before the gun can: inside its
        // near edge (`bot_runs_over_near`).
        let spare_band = self
            .bot_spare_gun(bot, tick)
            .map(|g| g.band())
            .filter(|(near, _)| {
                !sight
                    .target
                    .is_some_and(|seen| self.bot_runs_over_near(bot, seen.owner, *near))
            });
        // What getting through the next opening on its route would cost it
        // in health, to the enemies it knows of that cover it.
        let exposed = if objective.is_some() && !objective.is_some_and(|view| view.committed) {
            let mut threats: Vec<OwnerId> = sight.target.iter().map(|seen| seen.owner).collect();
            for k in [threat, hurt_by].into_iter().flatten() {
                if !threats.contains(&k.subject) {
                    threats.push(k.subject);
                }
            }
            self.bot_exposure(bot, &threats, feet)
        } else {
            0.0
        };
        // A destination is not sight: attacks still use the normal sight path.
        let idle_player = if self.bots.brains[&bot].seek_players_when_idle {
            self.peers
                .iter()
                .filter(|(owner, _)| {
                    !self.bots.brains.contains_key(owner)
                        && self.bot_enemy(bot, &self.bots.brains[&bot].kind, **owner)
                })
                .map(|(owner, peer)| (*owner, Vec3::from(peer.player.state().feet)))
                .min_by(|(a_id, a), (b_id, b)| {
                    a.distance_squared(feet)
                        .total_cmp(&b.distance_squared(feet))
                        .then(a_id.cmp(b_id))
                })
                .map(|(_, at)| at)
        } else {
            None
        };
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        if std::mem::take(&mut brain.rehome) {
            brain.home = feet;
            brain.leash = feet;
            leash = brain.leash(driving.is_some());
        }
        if brain.sequence == 0 {
            brain.yaw = state.yaw;
        }
        // Remember enemies seen, and where a hit came from.
        let memory_ticks = ticks(kind.memory_seconds);
        let mut warn = None;
        match sight.target {
            Some(seen) => {
                let fresh = brain.target != Some(seen.owner);
                if fresh {
                    brain.target = Some(seen.owner);
                    brain.seen_since = tick;
                    self.bots.reports.tell(Report::Spotted(bot, seen.owner));
                }
                brain.perceive(seen.owner, seen.real, feet, tick, fresh, damageable);
                let knowledge = Knowledge {
                    subject: seen.owner,
                    at: seen.real,
                    observed: tick,
                    expires: tick + memory_ticks,
                };
                brain.memory = Some(knowledge);
                brain.evidence_search.observe(knowledge, feet);
                if cadence::beat(bot, cadence::salt::ALERT, tick, 30) || brain.seen_since == tick {
                    warn = Some(knowledge);
                }
            }
            None => {
                if let Some(lost) = brain.target.take()
                    && self.peers.get(&lost).is_some_and(|p| p.combat.alive)
                {
                    self.bots.reports.tell(Report::LostEnemy(bot, lost));
                }
                if let Some(k) = hurt_by.or(followed) {
                    if brain.memory.is_none_or(|old| old.observed <= k.observed) {
                        brain.memory = Some(k);
                    }
                    warn = hurt_by;
                }
            }
        }
        // A hit still interrupts at once; return fire waits its reaction.
        if let Some(k) = hurt_by {
            brain.hurt_by(&k, feet, tick);
        }
        if kind.alerts_allies
            && let Some(knowledge) = warn
        {
            self.bots.alerts.push(Alert {
                from: bot,
                knowledge,
                reach: kind.sight,
            });
        }
        let away = leash.away(feet);
        if away > leash.radius {
            brain.memory = None;
            brain.evidence_search.clear();
            brain.target = None;
        }

        // Behaviour: the most urgent that applies.
        let enemy = sight.target.filter(|_| away <= leash.radius);
        // An enemy in sight it can shoot on the way to an objective that
        // needs only its feet (run and gun).
        let can_gun = enemy.is_some()
            && weapon.is_some_and(|w| !w.melee)
            && objective.is_some_and(|view| view.feet_only());
        let (near, far) = if driving.is_some() && !vehicle_weapon {
            spare_band.unwrap_or((0.0, 0.0))
        } else {
            weapon.map_or((2.0, 3.0), |w| w.band())
        };
        let remembers = brain
            .search_knowledge(tick)
            .is_some_and(|m| brain.may_pursue(m.at) && !brain.evidence_search.exhausted_for(m));
        let situation = Situation {
            holding: holding && !objective_hold_control,
            interaction: opportunity.map_or(0.0, |o| o.utility),
            objective: objective.is_some(),
            committed: objective.is_some_and(|view| view.committed),
            arm: arm.map_or(0.0, |(_, score)| score),
            // A swimmer reaches any depth, and a swing reaches round it
            // alike: only how far counts.
            spared: 1.0 - menace,
            exposed,
            enemy: enemy
                // A visible enemy above still warrants holding the reachable
                // frontier. It might descend or allies might provide support;
                // unseen enemies retain the ordinary bounded search policy.
                .filter(|seen| {
                    brain.may_pursue(seen.real) || seen.feet.y > feet.y + body.step + 1.0
                })
                .map(|seen| {
                    if swim.is_some() || weapon.is_none_or(|w| w.melee) {
                        (seen.feet.distance(feet), 0.0)
                    } else {
                        (flat(seen.feet - feet).length(), seen.feet.y - feet.y)
                    }
                }),
            far,
            step: body.step,
            // A ranged weapon shoots up at what its band reaches; only a
            // body or melee hit must be level with its enemy.
            reach_up: weapon
                .filter(|w| !w.melee && far > 0.0)
                .map_or(0.0, |_| far),
            // Nor is searching where it cannot reach them.
            // Nor once it has looked everywhere that evidence leads: it
            // gets on with something else rather than stand there until
            // the memory fades.
            hunted: threat.is_some() && sight.target.is_none(),
            remembers,
            // Strayed past where it strolls; while it works a body or a
            // seat (an interaction, idle play's included) its leash is
            // the chase's, as for a fight.
            strayed: if brain.tethered() && idle_player.is_none() {
                let radius = if opportunity.is_some() {
                    brain.chase_radius()
                } else {
                    brain.stroll_radius()
                };
                (away - radius) / STRAY
            } else {
                0.0
            },
            // Returning home is idle work, not a competing reaction to a
            // valid target or a dated search still being carried out.
            pursuing: brain.objective.pursuing()
                || enemy.is_some() && (kind.weight("chase") > 0.0 || kind.weight("fight") > 0.0)
                || remembers && kind.weight("search") > 0.0,
            explore: explore_to.is_some(),
            flee: flee_from.is_some(),
            // Never a way out of a fight: not with an enemy in sight or
            // one that hurt it, nor while it carries something.
            trapped: if brain.auto_respawn
                && sight.target.is_none()
                && hurt_by.is_none()
                && !holding
                && !objective.is_some_and(|view| view.committed)
            {
                respawn_worth
            } else {
                0.0
            },
        };
        // Across its band; up, what a jump brings within its band.
        brain.reach = (situation.far.max(2.0), body.jump + 1.0 + situation.reach_up);
        brain.chase_feet = enemy.map(|seen| seen.feet);
        let mut scores = behaviour::scores(&situation, |b| kind.weight(b.name()));
        // What the choice must answer at once (`behaviour::Hold`): urgent
        // damage, an objective offered (one gone a moment is held, `paused`),
        // picked up or dropped, an enemy coming into sight, another target,
        // or the target dead or gone (one out of sight a moment is held). A choice no longer possible, or a must-do
        // one winning, the rule sees for itself.
        let target = sight.target.map(|seen| seen.owner);
        let retarget = brain
            .choice_was
            .target
            .is_some_and(|t| target.is_some_and(|now| now != t));
        // Hurt by the one it already went after tells it nothing new: only
        // a hit from someone else re-opens the choice at once.
        let hurt_anew =
            hurt_now && hurt_by.is_some_and(|k| brain.choice_was.target != Some(k.subject));
        let interrupt = hurt_anew
            || situation.flee && !brain.choice_was.flee
            || situation.objective && !brain.choice_was.objective
            || situation.committed != brain.choice_was.committed
            || situation.holding != brain.choice_was.holding
            || retarget
            || target_gone
            || brain.behaviour == Behaviour::Wander
                && brain.choice_was.target.is_none()
                && target.is_some();
        brain.choice_was = ChoiceWas {
            flee: situation.flee,
            objective: situation.objective,
            committed: situation.committed,
            holding: situation.holding,
            target,
        };
        // What each option would do, and what allies' intents add to it
        // (`team`): never while it carries an objective or is urgent.
        let choices = team_choices(
            opportunity,
            enemy,
            brain.memory,
            arm.map(|(at, _)| at),
            objective,
            brain.home,
            brain.spot.map_or(feet, |a| a.at),
            carries,
            explore_to,
        );
        let plain_before = team::pressed(&kind.team, deficit, &mut scores);
        let claims = &self.bots.claims;
        brain.team.terms = team::side_terms(
            &kind.team,
            bot,
            gate,
            |b| claims.held_since(bot, b as u8, choices[b].target, tick),
            &mut scores,
            &choices,
            &intents,
            &clear,
        );
        brain.team.allies = intents.len();
        // The plain pick, or a near one the surprise chooser takes.
        brain.surprise.gate = gate;
        let behaviour = surprise::behaviour(
            &mut brain.surprise,
            &kind.surprise,
            kind.hold(),
            &scores,
            interrupt,
            // Between steps, or the objective gone a moment as one step
            // hands over to the next (a checkpoint reached), or the enemy
            // it chases out of sight a moment (heading for where it was
            // last seen): held, not dropped for a tick.
            brain.behaviour == Behaviour::Objective
                && (brain.objective.between_steps() || objective.is_none())
                || brain.behaviour == Behaviour::Chase
                    && target.is_none()
                    && brain.memory.is_some(),
            if can_retaliate {
                &behaviour::MUST_ARMED
            } else {
                &behaviour::MUST
            },
            gate,
            tick,
        );
        // A choice the terms changed is called out, else a vehicle's seats
        // newly offered, or a shot held for an ally in its way (`team`).
        let offering = seats.is_some() && seats != brain.team.offered;
        brain.team.offered = seats;
        let callout = (tick >= brain.team.next_callout)
            .then(|| {
                (behaviour != brain.behaviour && behaviour as usize != plain_before)
                    .then(|| {
                        team::callout(
                            &kind.team,
                            &brain.team.terms,
                            plain_before,
                            behaviour as usize,
                        )
                    })
                    .flatten()
                    .or_else(|| {
                        team::call(&kind.team, offering, ally_in_way && sight.target.is_some())
                    })
            })
            .flatten()
            .map(str::to_owned);
        if behaviour != brain.behaviour {
            brain.behaviour_since = tick;
        }
        brain.behaviour = behaviour;
        // A driver's harm is its shot's, else what its chassis sweeps.
        let harm = harm.or(brain.sweep.take());
        let chosen = choices[behaviour as usize];
        self.bots.claims.publish(
            bot,
            claims::Intent {
                option: behaviour as u8,
                since: self
                    .bots
                    .claims
                    .held_since(bot, behaviour as u8, chosen.target, tick),
                place: chosen.place,
                target: chosen.target,
                seats,
                harm,
                mount,
                sight: sightline,
                flavour: brain.surprise.flavour().map(|f| f as u8),
                until: tick + 3,
            },
        );
        let mut selected_objective = objective.filter(|_| behaviour == Behaviour::Objective);
        let objective_resource = selected_objective
            .and_then(|view| view.resource)
            .filter(|_| {
                // After real sensor admission, the native grip already owns
                // exclusivity. A stationary delayed guard needs no advisory
                // approach lease; expiring that lease must not release an
                // otherwise valid physical hold. The provider still checks
                // identity, inventory, permission and occupancy every turn.
                // A delivered loose body likewise needs no lease while its
                // authored delay runs; an ally may take it up meanwhile.
                !selected_objective.is_some_and(|view| {
                    view.waiting
                        && if view.held.is_some() {
                            objective_holding
                        } else {
                            view.drive.is_none() && view.board.is_none()
                        }
                })
            });
        if behaviour != Behaviour::Interact
            && self
                .bots
                .claims
                .owner_claim(bot, tick)
                .is_some_and(|claim| {
                    objective_resource != Some(claim.resource) || claim.subject != bot
                })
        {
            self.bots.claims.release_interaction(bot);
        }
        if let Some(resource) = objective_resource {
            if self.bots.claims.acquire(
                bot,
                bot,
                resource,
                selected_objective.unwrap().point.distance(feet),
                tick,
                |o| allies.contains(&o),
            ) {
                // Boarding ends the walk to the seat and starts the drive:
                // the drive's progress counts from where it begins.
                self.bots.claims.leg(
                    bot,
                    mounted == Some(resource.vehicle()),
                    selected_objective.unwrap().point.distance(feet),
                    tick,
                );
                self.bots.claims.progress(
                    bot,
                    selected_objective.unwrap().point.distance(feet),
                    selected_objective.unwrap().physical_progress || contest_engaged,
                    tick,
                );
            } else if let Some((point, view)) = cover {
                // A teammate has the body: keep the objective and cover
                // behind it instead, ready to take it up when the claim ends.
                selected_objective = Some(objectives::View::locomotion(point, view.aim));
            } else {
                // Advisory contention blocks this proposed action, never the
                // authority/physics rules. It cannot grant tool or seat use.
                // Retry a blocked walk to a seat. A driver who already
                // boarded and failed a delivery needs a different method.
                if selected_objective.is_some_and(|view| view.board.is_some()) {
                    brain
                        .objective
                        .navigation_failed(tick, "objective resource claimed");
                } else {
                    brain.objective.fail(tick, "objective resource claimed");
                }
                brain.set_goal(None);
                brain.native_combat_tick = None;
                selected_objective = None;
            }
        }

        // Where it fights from (`spots`): a ranged fighter on its feet
        // weighs a few places to stand, against the enemies it knows of;
        // anything else stands its ground where it is.
        let spot = match (enemy, weapon) {
            (Some(seen), Some(weapon))
                if behaviour == Behaviour::Fight
                    && kind.tactics.cover
                    && !weapon.melee
                    && swim.is_none()
                    && driving.is_none()
                    && !self.seated(bot) =>
            {
                let mut threats = vec![seen.owner];
                for k in [threat, hurt_by].into_iter().flatten() {
                    if !threats.contains(&k.subject) {
                        threats.push(k.subject);
                    }
                }
                self.bot_stand(bot, seen, weapon, &threats, feet, &body, &costs, tick)
            }
            _ => None,
        };
        // A preferred combat band is not proof that a body attack can land.
        // Continue ordinary navigation until its actual contact rule agrees.
        let bite_contact = bite
            .as_ref()
            .and_then(|m| enemy.and_then(|seen| self.bot_bite_contact(bot, seen.owner, m)));
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        brain.spot = spot;

        // Carrying an objective's delivery that needs only its feet (no
        // tool, trigger, body or seat), it shoots an enemy in sight on the
        // way, as a player runs and guns; the walk goes on. (On the way to
        // pick up, an enemy in its band is fought instead.)
        let gunning = behaviour == Behaviour::Objective
            && can_gun
            && selected_objective.is_some_and(|view| view.committed)
            && selected_objective.is_some_and(|view| view.feet_only());
        // Goal.
        brain.chase_offset = Vec3::ZERO;
        if behaviour != Behaviour::Wander {
            brain.idle_seek_active = false;
        }
        // Both objective-directed and autonomous pursuit must keep closing
        // until a required physical contact is actually possible.
        let can_hold = bite.is_none() || bite_contact.is_some();
        let hold = match behaviour {
            Behaviour::Arm => {
                if let Some((at, _)) = arm {
                    brain.set_goal_near(Goal::Arm(at));
                }
                false
            }
            Behaviour::Interact => {
                if let Some(o) = opportunity {
                    brain.set_goal_near(Goal::Interact(o.point));
                }
                false
            }
            Behaviour::Objective => {
                if let Some(step) = selected_objective.as_ref() {
                    if step.enemy.is_some() {
                        // The objective supplies the intended participant;
                        // ordinary bands and dated evidence execute combat.
                        if let Some(evidence) = step.enemy_evidence
                            && brain.memory.is_none_or(|memory| {
                                memory.subject != evidence.subject
                                    || memory.observed < evidence.observed
                            })
                        {
                            // This is a dated observation from the selected
                            // participant, never its current hidden transform.
                            brain.memory = Some(evidence);
                            brain.evidence_search.observe(evidence, feet);
                        }
                        let intended = enemy.filter(|seen| Some(seen.owner) == step.enemy);
                        let in_band = can_hold && situation.in_band();
                        brain.pursue(intended, in_band, near, feet, body.width * 0.5, tick)
                    } else {
                        if step.waiting && !step.move_while_waiting {
                            brain.set_goal(None);
                        } else {
                            brain.set_goal_near(Goal::Objective(step.point));
                        }
                        false
                    }
                } else {
                    // Between steps, held by the hold rule: it stands where
                    // the last step finished until the next is planned.
                    brain.set_goal(None);
                    false
                }
            }
            Behaviour::Carry => {
                brain.set_goal(brain.carry.and_then(|c| c.to.place()).map(Goal::Carry));
                false
            }
            Behaviour::Fight => brain.pursue(enemy, can_hold, near, feet, body.width * 0.5, tick),
            Behaviour::Chase | Behaviour::Search => {
                // Straight at them, or wide round a side (`surprise`).
                if let Some(seen) = enemy.filter(|_| behaviour == Behaviour::Chase) {
                    brain.chase_offset = surprise::route(
                        &mut brain.surprise,
                        &kind.surprise,
                        kind.hold(),
                        seen.real,
                        flanks,
                        gate,
                        tick,
                    );
                }
                brain.pursue(enemy, false, near, feet, body.width * 0.5, tick)
            }
            Behaviour::Return => {
                // Where the way home ended short of it, it stands there.
                // Searching again from the same spot finds the same end.
                if brain
                    .home_given_up
                    .is_some_and(|at| at.distance(feet) > HOME_GIVEN_UP)
                {
                    brain.home_given_up = None;
                }
                brain.set_goal(brain.home_given_up.is_none().then_some(Goal::Home));
                false
            }
            Behaviour::Flee => {
                if let Some(from) = flee_from {
                    brain.flee(feet, from, tick);
                }
                false
            }
            Behaviour::Respawn => {
                brain.set_goal(None);
                false
            }
            Behaviour::Explore => {
                // A route that ends short of the place is as far as it goes
                // that way: it looks elsewhere next.
                if brain.settled && matches!(brain.goal, Some(Goal::Wander(_))) {
                    brain.explore.to = None;
                    brain.set_goal(None);
                } else if let Some(to) = explore_to {
                    brain.set_goal_near(Goal::Wander(to));
                }
                false
            }
            Behaviour::Wander => {
                if let Some(at) = idle_player {
                    brain.idle = None;
                    brain.idle_seek_active = true;
                    if flat(at - feet).length() <= body.width + 1.0
                        && (at.y - feet.y).abs() <= body.step + 1.0
                    {
                        brain.set_goal(None);
                    } else {
                        brain.set_goal_near(Goal::Wander(at));
                    }
                } else {
                    if std::mem::take(&mut brain.idle_seek_active) {
                        brain.set_goal(None);
                    }
                    brain.wander(feet, tick, swim.is_some());
                }
                false
            }
        };
        // Idle asks are the stroll's; any other behaviour has its own goal.
        if behaviour != Behaviour::Wander {
            brain.idle = None;
        }
        // Respawning: the command a player gives (Ctrl+K), with what it
        // costs them in this game.
        if behaviour == Behaviour::Respawn {
            if let Some((at, _)) = brain.life {
                brain.life = Some((at, true));
            }
            let sequence = self.peers.get(&bot).map_or(1, |p| p.last_sequence + 1);
            let _ = self.command(bot, sequence, Command::Suicide);
            return Ok(());
        }

        // Its kind's own attack (`ability`): wound up in range of the enemy
        // it fights or chases, then the Add-On's hooks run.
        let quarry = sight
            .target
            .map(|seen| (seen.owner, seen.real, true))
            .or(self.bots.brains[&bot]
                .memory
                .map(|k| (k.subject, k.at, false)));
        let winding = self.bot_ability(
            bot,
            quarry.map(|(o, at, _)| (o, at)),
            quarry.is_some_and(|(_, _, seen)| seen),
            matches!(
                behaviour,
                Behaviour::Fight | Behaviour::Chase | Behaviour::Search
            ),
            feet,
            tick,
        )?;
        if self.bot_gone(bot) || !self.is_alive(bot) {
            return Ok(());
        }
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        if winding.stand {
            brain.set_goal(None);
        }
        // Path.
        let home = brain.home;
        let departure = self.bots.brains[&bot].drive_departure;
        // A declared stretch of road has a direct approach. The driver
        // checks live obstacles, edges and room to land on the way.
        let road =
            selected_objective.filter(|v| (v.launch.is_some() || v.exit.is_some()) && !v.waiting);
        let mut wanted = if let Some(view) = road {
            Some(Waypoint::walk(view.point))
        } else if let Some(to) = departure.filter(|to| flat(*to - feet).length() > 0.5) {
            Some(Waypoint::walk(to))
        } else {
            if departure.is_some() {
                let brain = self.bots.brains.get_mut(&bot).unwrap();
                brain.drive_departure = None;
                brain.settled = false;
            }
            self.bot_path(bot, feet, &body, costs, swim, &state, tick)
        };
        if wanted.is_none()
            && driving.is_some()
            && (tick + bot).is_multiple_of(60)
            && self.bots.brains[&bot].search.is_none()
            && let Some(goal) = self.bots.brains[&bot].goal
            && let Some(to) = self.bot_vehicle_departure(bot, feet, &body, goal.point(home))
        {
            self.bots.brains.get_mut(&bot).unwrap().drive_departure = Some(to);
            wanted = Some(Waypoint::walk(to));
        }
        // A contact can hold an ungrounded body on a corner after a blast
        // or failed hop. Waiting for a landing cannot recover that pose.
        // Reuse the bounded safe-floor departure and ordinary air steering,
        // retaining its waypoint until it clears the obstruction.
        if wanted.is_none()
            && driving.is_none()
            && swim.is_none()
            && !wet
            && let Some(to) = self.bot_stranded_step(bot, feet, &body, &state, tick)
        {
            let next = Waypoint::walk(to);
            let brain = self.bots.brains.get_mut(&bot).unwrap();
            brain.plan = vec![next];
            brain.search = None;
            brain.partial_route = Some(PartialRoute::Limited);
            brain.segment_anchor = feet;
            brain.settled = false;
            brain.path_stop = None;
            wanted = Some(next);
        }
        // Standing on a body (a vehicle's roof, a crate, a head): the
        // world has no floor anywhere under its feet (its middle can stand
        // over a gap between bricks it stands on).
        let on_body = swim.is_none()
            && driving.is_none()
            && state.grounded
            && [
                (0.0, 0.0),
                (1.0, 1.0),
                (1.0, -1.0),
                (-1.0, 1.0),
                (-1.0, -1.0),
            ]
            .into_iter()
            .all(|(x, z)| {
                let at = own_feet + Vec3::new(x, 0.0, z) * (body.width * 0.4);
                super::admin_players::world_ray(
                    &self.simulation,
                    at + Vec3::Y * 0.1,
                    Vec3::NEG_Y,
                    0.4,
                )
                .is_none()
            });
        // An actual allied support can give a melee fighter a higher takeoff
        // than the static walk grid knows. If an ordinary vertical jump can
        // bring a visible opponent into reach, use that contact rather than
        // immediately stepping down to the grid. The motor still owns the
        // jump and all collision and attack checks.
        let support_jump = kind.cooperative_stack
            && on_body
            && driving.is_none()
            && !self.seated(bot)
            && flat(Vec3::from(state.velocity)).length() <= STILL_HOP
            && matches!(behaviour, Behaviour::Fight | Behaviour::Chase)
            && wanted.is_none_or(|w| w.feet.y < feet.y - body.step - 0.5)
            && self.peers[&bot].player.support_tag().is_some_and(|tag| {
                tag >> 64 == 1
                    && self.peers.get(&(tag as OwnerId)).is_some_and(|p| {
                        p.combat.alive
                            && p.player.state().grounded
                            && Vec3::from(p.player.state().velocity).length() <= STILL_HOP
                    })
                    && self.bot_allies(bot, tag as OwnerId)
                    && self
                        .bots
                        .brains
                        .get(&(tag as OwnerId))
                        .is_none_or(|b| b.kind.cooperative_stack)
            })
            && sight.target.is_some_and(|seen| {
                if seen.feet.distance(seen.real) > 0.01 {
                    return false;
                }
                let reach = bite
                    .as_ref()
                    .map(|m| m.reach)
                    .or_else(|| weapon.filter(|w| w.melee).map(|w| w.reach));
                reach
                    .and_then(|reach| support_jump_rise(eye, seen.aim, reach, body.motion.apex()))
                    .is_some_and(|rise| {
                        let sim = &self.simulation;
                        let terrain = |o, d, r| sim.terrain_ray(o, d, r);
                        let passable = sim.bot_passable();
                        let solid = |h, _: &_| !passable.contains(&h);
                        let ground = Ground {
                            physics: &sim.physics,
                            terrain: &terrain,
                            passages: sim.passages(),
                            waters: &[],
                            bodies: &[],
                            motions: &[],
                            solid: &solid,
                        };
                        ground.sweep(&body, feet, feet + Vec3::Y * rise)
                    })
            });
        if support_jump {
            wanted = None;
        }
        // The walk grid has no place for its feet there and no route: it
        // walks straight off toward wherever it is going, and plans again
        // once down. One going nowhere, or whose goal is close by below it
        // (under its feet or at the body's foot), goes nowhere walking at
        // it: it steps off to the nearest free floor instead, toward the
        // goal where that side is open.
        if wanted.is_none() && on_body && !support_jump && self.bots.brains[&bot].search.is_none() {
            let to = match self.bots.brains[&bot].goal.map(|g| g.point(home)) {
                Some(point) if flat(point - feet).length() > 1.5 => Some(point),
                Some(point) if point.y >= feet.y - body.step - 0.5 => None,
                point => self.bot_step_off(bot, feet, &body, point.unwrap_or(feet), f32::INFINITY),
            };
            if let Some(to) = to {
                wanted = Some(Waypoint::walk(to));
                self.bots.brains.get_mut(&bot).unwrap().settled = false;
            }
        }
        // The same when its route starts well below its feet, right by it:
        // it stands on something the walk grid does not see (a narrow wall
        // top, a ledge between cell centres), so it steps off to the
        // nearest free floor toward the route first. On a moving body this
        // also applies to a distant waypoint: walking along someone's head
        // toward the deck's far rim leaves no room to land on that deck.
        if let Some(next) = wanted
            && next.mode == Mode::Walk
            && next.through.is_none()
            && feet.y - next.feet.y > body.step + 0.5
            && (on_body || flat(next.feet - feet).length() < body.width + 1.0)
            && driving.is_none()
            && !self.seated(bot)
            && swim.is_none()
            && !support_jump
        {
            let to = self.bot_step_off(bot, feet, &body, next.feet, feet.y - body.step - 0.5);
            if on_body || to.is_some() {
                // No clear landing beside the support: wait for one rather
                // than resuming a route grounded for a different height.
                wanted = to.map(Waypoint::walk);
            }
        }
        let pushing = if behaviour == Behaviour::Interact {
            self.act_bot_interaction(bot, interaction_enemy.map(|k| k.at), tick)?
        } else {
            None
        };
        // The enemy it goes after is walked up to, not around.
        let quarry = sight
            .target
            .filter(|_| matches!(behaviour, Behaviour::Fight | Behaviour::Chase))
            .map(|seen| seen.owner);
        let goal_at = self.bots.brains[&bot].goal.map(|g| g.point(home));
        let walk_direction = wanted.map(|p| {
            self.bot_walk_direction(
                bot,
                flat(p.feet - feet).normalize_or_zero(),
                quarry,
                goal_at,
            )
        });
        // Only a grounded strafe asks about nearby allies. Keep the same
        // vertical overlap rule as walking and stall recovery.
        let (lo, hi) = self.peers[&bot].player.world_bounds();
        let same_level = |p: &Peer| {
            let (a, b) = p.player.world_bounds();
            a[1] < hi[1] && b[1] > lo[1]
        };
        let allies_near: Vec<Vec3> = if behaviour == Behaviour::Fight
            && wanted.is_none()
            && hold
            && kind.moves != Moves::Swim
            && weapon.is_some_and(|w| !w.melee)
        {
            self.peers
                .iter()
                .filter_map(|(&owner, p)| {
                    let delta = flat(Vec3::from(p.player.state().feet) - feet);
                    (owner != bot
                        && p.combat.alive
                        && delta.length_squared() < 1.5 * 1.5
                        && same_level(p)
                        && !self.seated(owner)
                        && self.bot_allies(bot, owner))
                    .then_some(delta)
                })
                .collect()
        } else {
            Vec::new()
        };
        let may_glance = perception::may_glance(behaviour) && sight.target.is_none();
        let glance = self.bot_glance(
            bot,
            tick,
            eye,
            may_glance
                && driving.is_none()
                && !self.seated(bot)
                && !situation.objective
                && !situation.holding,
            behaviour == Behaviour::Wander,
        );
        // Now and then something idle (`surprise`): goofing is an option
        // the chooser weighs against playing (`play_worth`).
        let idle = behaviour == Behaviour::Wander && objective.is_none();
        let play = self.play_worth(
            bot,
            behaviour,
            objective.as_ref(),
            selected_objective.is_some_and(|v| v.enemy.is_some()),
            sight.target,
            feet,
            tick,
        );
        // Idle play with a body (Interact) is already the bot's fun: a goof
        // would stand it still beside the ball it came to push.
        let natural = threat.is_none()
            && !matches!(behaviour, Behaviour::Interact | Behaviour::Carry)
            && !holding
            && driving.is_none()
            // A swimmer's idle hops and walks would take it out of its
            // water at the surface.
            && kind.moves != Moves::Swim
            && !self.seated(bot);
        let pause_gate = surprise::Gate {
            carrying: objective_holding || objective.as_ref().is_some_and(|v| v.committed),
            ..gate
        };
        // Carrying: the catch hangs off the floor, or it drags and trails
        // back into its holder's path, and under the roof, or it snags on
        // the roof's edge on the way out. The hold's point is raised or
        // lowered by how far the catch's body is off that band.
        let carry_pitch = holding
            .then(|| {
                let (_, distance, grip, _) = self.bot_hold_geometry(bot)?;
                let (low, high) = self.held_extent(bot)?;
                let ceiling =
                    super::admin_players::world_ray(&self.simulation, eye, Vec3::Y, CARRY_HEADROOM)
                        .map_or(f32::INFINITY, |up| eye.y + up);
                let lift = (feet.y + CARRY_CLEARANCE - low).max(0.0);
                let duck = (high - (ceiling - CARRY_CLEARANCE)).max(0.0);
                let wanted = grip.y + if duck > 0.0 { -duck } else { lift };
                Some(
                    ((wanted - eye.y) / distance.max(0.5))
                        .clamp(-1.0, 1.0)
                        .asin(),
                )
            })
            .flatten();
        let mut pause = self.surprise_pause(bot, natural, idle, pause_gate, eye, tick);
        pause.play = play;
        pause.perched = on_body;
        (pause.pull, pause.copy) = self.team_mood_now(bot, (feet, eye), threat.is_some(), tick);
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        if tick >= brain.surprise_player.0 + surprise::LOOK_TICKS {
            brain.surprise_player = (tick, pause.player);
            self.bots.goof_looks += 1;
        }
        let moment = brain
            .surprise
            .goof(&brain.kind.surprise, brain.kind.hold(), &pause, tick);
        let act = self.surprise_act(bot, moment, feet, eye, tick)?;
        if self.bot_gone(bot) {
            return Ok(());
        }
        let extra = self.bot_extras(
            bot,
            extras::Scene {
                behaviour,
                enemy_seen: sight.target.is_some(),
                hurt_by,
                holding: wanted.is_none(),
                natural,
                calm: !gate.urgent && !gate.carrying,
                carrying: gate.carrying,
                feet,
            },
            tick,
        )?;
        if self.bot_gone(bot) {
            return Ok(());
        }
        let breach = self.bot_breach(
            bot,
            tick,
            sight.target.is_none()
                && driving.is_none()
                && swim.is_none()
                && !wet
                && state.grounded
                && !self.seated(bot)
                && !matches!(
                    behaviour,
                    Behaviour::Carry | Behaviour::Interact | Behaviour::Flee
                )
                && selected_objective.is_none_or(|v| v.trigger.is_none() && v.equip.is_none())
                && act.trigger.is_none()
                && act.direction.is_none()
                && !extra.stand
                && extra.direction.is_none(),
        );
        // The gaze a rule holds (`set_bot_facing`) turns the bot even while
        // it walks: an armed bot tracks whoever its script aims it at (V21's
        // hShootAim), strafing as it goes. A gone target releases the hold.
        let rules_gaze = self.held_gaze(bot);
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        // Carried there (or as near as it gets: settled, or no way there):
        // swing, after holding it up a moment.
        if let Some(carry) = brain.carry.as_mut()
            && carry.swing.is_none()
            && tick >= carry.since + LIFT_TICKS
            && match carry.to {
                Spot::Looking(_) => false,
                Spot::Found(to) => {
                    to.is_none_or(|to| flat(to - feet).length() < 0.6) || brain.settled
                }
            }
        {
            carry.swing = Some(tick);
        }
        if brain.carry.is_some_and(|c| c.swing.is_some()) {
            wanted = None;
        }

        // It runs on facing its way and shoots only an enemy ahead or to
        // the side: walking backwards is slow (`PlayerTuning::backward`).
        let gunning = gunning
            && sight.target.zip(wanted).is_none_or(|(seen, next)| {
                let way = flat(next.feet - feet).normalize_or_zero();
                let to = flat(seen.feet - feet).normalize_or_zero();
                way == Vec3::ZERO || way.dot(to) > GUN_BEHIND_COS
            });
        // Aim: each that wants its eyes proposes a look; the highest has
        // them (`act::look`).
        let mut looks = vec![act::Look {
            by: act::Looker::Hold,
            yaw: brain.yaw,
            pitch: 0.0,
        }];
        let pitch_to = |delta: Vec3| delta.y.atan2(flat(delta).length()).clamp(-1.5, 1.5);
        let mut fire = false;
        let mut step = kind.turn_degrees.to_radians() * TICK;
        if behaviour == Behaviour::Carry
            && let Some(carry) = brain.carry
        {
            // Hold on while carrying; the swing turns as fast as it can,
            // rising, and lets go while still turning, so it flings.
            fire = true;
            match carry.swing {
                Some(start) => {
                    looks.push(act::Look {
                        by: act::Looker::Carry,
                        yaw: wrap(brain.yaw + 1.0),
                        pitch: 0.6,
                    });
                    step *= 2.0;
                    fire = tick < start + SWING_TICKS;
                    if !fire {
                        brain.next_grab = tick + REGRAB_TICKS;
                    }
                }
                None => {
                    let d = wanted.map_or(Vec3::ZERO, |next| {
                        flat(next.through.unwrap_or(next.feet) - feet)
                    });
                    looks.push(act::Look {
                        by: act::Looker::Carry,
                        yaw: if d.length() > 0.05 {
                            yaw_to(d)
                        } else {
                            brain.yaw
                        },
                        pitch: carry_pitch.unwrap_or(0.15),
                    });
                }
            }
        } else if behaviour == Behaviour::Objective
            && !gunning
            && selected_objective.is_none_or(|view| view.enemy.is_none())
        {
            // On the way to a step that needs only its feet it faces the
            // way it walks, as a player does (round a wall, down a stair),
            // and turns to the point once it is near: not walking sideways
            // or backwards while it stares at the point through the walls.
            let along = selected_objective
                .filter(|view| {
                    view.feet_only() && flat(view.point - feet).length() > OBJECTIVE_LOOK_NEAR
                })
                .and(wanted)
                .map(|next| flat(next.through.unwrap_or(next.feet) - feet))
                .filter(|d| d.length() > 0.05);
            if let Some(d) = along {
                looks.push(act::Look {
                    by: act::Looker::Route,
                    yaw: yaw_to(d),
                    pitch: 0.0,
                });
            } else {
                let delta = selected_objective
                    .as_ref()
                    .map(|objective| objective.aim - eye);
                looks.push(act::Look {
                    by: act::Looker::Objective,
                    yaw: delta.map_or(brain.yaw, yaw_to),
                    pitch: delta.map_or(0.0, pitch_to),
                });
            }
        } else if let Some(seen) = sight
            .target
            .filter(|_| wanted.is_none() || gunning || behaviour == Behaviour::Fight && hold)
        {
            // A blast hurts all around where it lands: a splash weapon
            // aims at the feet, so a near miss still lands within it.
            let mut at = if weapon.is_some_and(|w| !w.melee && w.splash > 0.0) {
                seen.feet + Vec3::Y * FEET_AIM
            } else {
                bite_contact
                    .as_ref()
                    .map_or(seen.eye - Vec3::Y * 0.5, |c| c.point)
            };
            if let Some(w) = weapon.filter(|w| !w.melee && w.speed > 0.0) {
                let time = at.distance(eye) / w.speed;
                at += target_velocity * lead(bot, tick) * time;
                at.y += 0.5 * w.fall * time * time;
            }
            let delta = native_choice.map_or(at - eye, |c| c.direction);
            let tracked = tick.saturating_sub(brain.seen_since) as f32 * TICK;
            // How fast it moves across the bot's line of sight, the bot's
            // own motion included: tracking it lags (`perception`).
            let line = (at - eye).normalize_or_zero();
            let relative = target_velocity - Vec3::from(state.velocity);
            let across = (relative - line * relative.dot(line)).length();
            let size = kind.aim_error_degrees.to_radians()
                * (1.0 - (tracked / 2.0).min(1.0) * (1.0 - ERROR_FLOOR))
                * brain.perception.aim_scale(seen.owner, tracked)
                + perception::steady_error(&kind.perception, across, at.distance(eye));
            brain.error = aim_error(bot, tick, size);
            let aim_yaw = wrap(yaw_to(delta) + brain.error.0);
            let aim_pitch = (delta.y.atan2(flat(delta).length()) + brain.error.1).clamp(-1.5, 1.5);
            looks.push(act::Look {
                by: act::Looker::Target,
                yaw: aim_yaw,
                pitch: aim_pitch,
            });
            let reaction = ticks(kind.reaction_seconds);
            let in_reach = weapon.is_some_and(|w| at.distance(eye) <= w.reach.max(1.0) * 1.1 + 0.5);
            fire = enemy.is_some()
                && (driving.is_none() || vehicle_weapon)
                && brain
                    .perception
                    .acted(seen.owner, tick)
                    .unwrap_or(tick >= brain.seen_since + reaction)
                && in_reach
                && attack_clear
                && crew_ready
                && wrap(aim_yaw - brain.yaw).abs() < 0.1
                && (aim_pitch - brain.pitch).abs() < 0.12
                // It fires in bursts with short pauses, as a player does;
                // a charge it winds up is let go when it is ready instead.
                && (weapon.is_some_and(|w| w.charge) || cadence::bursting(bot, tick));
            // A tool reaching to hold keeps its trigger down while it
            // watches its target, until it catches; none just after a
            // throw.
            if grabbing && enemy.is_some() && driving.is_none() {
                fire = true;
            }
            // A goof is not an attack.
            if tick < brain.next_grab || brain.surprise.flavour().is_some() {
                fire = false;
            }
        } else if let Some(at) = glance {
            // A glance turns the ordinary aim; the walk goes on.
            let delta = at - eye;
            looks.push(act::Look {
                by: act::Looker::Glance,
                yaw: yaw_to(delta),
                pitch: pitch_to(delta),
            });
        } else if let Some(next) = wanted {
            let d = flat(next.through.unwrap_or(next.feet) - feet);
            let mut yaw = if d.length() > 0.05 {
                yaw_to(d)
            } else {
                brain.yaw
            };
            // A climber faces the rungs, going up or down.
            if let Mode::Climb { yaw: rungs, .. } = next.mode {
                yaw = rungs;
            }
            // Strolling, the look drifts a little off the way.
            if idle {
                yaw = wrap(yaw + perception::drift(&kind.perception, bot, tick));
            }
            looks.push(act::Look {
                by: act::Looker::Route,
                yaw,
                pitch: 0.0,
            });
        } else if hold {
            // Searching the spot: it looks one way and back, all round the
            // way it came facing, pausing unevenly (a seeded drift eases in
            // and out of each point), not a turret's steady spin.
            let from = *brain.sweep_from.get_or_insert(brain.yaw);
            looks.push(act::Look {
                by: act::Looker::Sweep,
                yaw: wrap(
                    from + SWEEP * cadence::drift(bot, cadence::salt::SWEEP, 0, tick, SWEEP_TICKS),
                ),
                pitch: 0.0,
            });
        }
        if !hold || sight.target.is_some() || glance.is_some() {
            brain.sweep_from = None;
        }
        // A goof's gesture (waving a tool, looking about) does not keep its
        // eyes off someone it just noticed: the glance has the look.
        if let Some((yaw, pitch)) = act.aim.filter(|_| glance.is_none()).or(extra.aim) {
            looks.push(act::Look {
                by: act::Looker::Gesture,
                yaw,
                pitch,
            });
        }
        if act.look_down && glance.is_none() {
            looks.push(act::Look {
                by: act::Looker::Down,
                yaw: brain.yaw,
                pitch: LOOK_DOWN,
            });
        }
        if let Some(action) = breach {
            let delta = action.aim - eye;
            looks.push(act::Look {
                by: act::Looker::Breach,
                yaw: yaw_to(delta),
                pitch: pitch_to(delta),
            });
        }
        let look = act::look(&looks);
        // A held facing outranks every look the walk proposes: the bot turns
        // to its rule's target and keeps tracking it as it moves.
        let (aim_yaw, aim_pitch) = rules_gaze.unwrap_or((look.yaw, look.pitch));
        brain.acted.look = look.by;
        // Handling things (a carry's swing, an objective's or interaction's
        // controls) keeps the plain turn its controllers are built on, and
        // a startle does not stop it.
        let handling = matches!(
            behaviour,
            Behaviour::Carry | Behaviour::Objective | Behaviour::Interact
        );
        if let Some(seen) = sight.target {
            step *= brain.perception.turn_scale(seen.owner, tick);
        } else if !handling && brain.perception.startled(tick) {
            step = 0.0;
        }
        brain.yaw = if handling {
            turn(brain.yaw, aim_yaw, step)
        } else {
            brain
                .perception
                .turn(&kind.perception, brain.yaw, aim_yaw, step)
        };
        brain.pitch += (aim_pitch - brain.pitch).clamp(-step, step);

        // Move along the plan, facing wherever it aims.
        let mut input = MoveInput {
            yaw: brain.yaw,
            pitch: brain.pitch.clamp(-1.5, 1.5),
            ..Default::default()
        };
        let forward = Vec3::new(brain.yaw.sin(), 0.0, -brain.yaw.cos());
        let right = Vec3::new(brain.yaw.cos(), 0.0, brain.yaw.sin());
        // How it moves (`act`): each mover proposes, one order decides,
        // safety has the last word.
        let mut proposals: Vec<act::Proposal> = Vec::new();
        // Along its route, or through the opening it leads through.
        if let Some(next) = wanted {
            proposals.push(act::Proposal {
                jump: Some(
                    next.jump
                        && flat(next.feet - feet).length() < crate::route::PRESS_NEAR
                        && state.grounded,
                ),
                // Into a crawlspace: crouch on the way in (the body stays
                // down until it has room to stand); one jumped into, once
                // off the ground. A pulled waypoint may lie deep inside the
                // gap: waiting until near it wedges the standing body at
                // the entrance, before it can reach the crouch threshold.
                crouch: Some(next.crouch && !(next.jump && state.grounded)),
                // Bent round a body in the way, its walk is no longer
                // the route's own: a step off the route's line is judged
                // by an unplanned step's rules at an edge.
                plan: next
                    .through
                    .is_none()
                    .then(|| flat(next.feet - feet).normalize_or_zero()),
                ..act::Proposal::walk(
                    act::Mover::Route,
                    if let Some(through) = next.through {
                        flat(through - feet).normalize_or_zero()
                    } else {
                        walk_direction.unwrap_or(Vec3::ZERO)
                    },
                )
            });
        }
        let routed = proposals.first().and_then(|p| p.walk).unwrap_or(Vec3::ZERO);
        if let Some(action) = breach {
            proposals.push(act::Proposal::walk(act::Mover::Breach, action.walk));
        }
        if let Some(push) = pushing {
            proposals.push(act::Proposal::walk(act::Mover::Push, push));
        }
        // Its stance, from the walk the route or the push gives it.
        let given = pushing.unwrap_or(routed);
        let stance = match behaviour {
            // In its band at an objective, or a swimmer fighting (no floor
            // to probe, its water all round): weave so it is not a still
            // target.
            Behaviour::Objective | Behaviour::Fight
                if wanted.is_none()
                    && hold
                    && (behaviour == Behaviour::Objective || kind.moves == Moves::Swim) =>
            {
                let side = brain.strafe_leg(tick, WEAVE_SECONDS, &|_| true, false) * 0.7;
                Some(right * side)
            }
            Behaviour::Fight if wanted.is_none() && hold => {
                let mut walk = given;
                let melee = weapon.is_none_or(|w| w.melee);
                let gap = enemy.map(|seen| flat(seen.feet - feet).length());
                if melee {
                    // A melee fighter closes to its band rather than
                    // circling its target; one on its head, or under it,
                    // steps off sideways (no swing reaches straight up or
                    // down its own body).
                    let stacked = enemy.is_some_and(|seen| {
                        flat(seen.feet - feet).length() < body.width
                            && (seen.feet.y - feet.y).abs() > body.step
                    });
                    if stacked {
                        walk = right;
                    } else if gap.is_some_and(|gap| gap > near.max(1.0) + 0.5) {
                        // Straight at it: not along its facing, which its
                        // aim error turns off the line (off a stair's edge).
                        walk = enemy
                            .map_or(forward, |seen| flat(seen.feet - feet).normalize_or(forward));
                    } else if let Some(gap) = gap {
                        // In its band it keeps its feet moving: in, back
                        // out and aside, on its own seeded beat.
                        // A kind that never gives ground steps in and
                        // aside only.
                        let room = kind.tactics.retreat && gap + FOOTWORK_BACK <= near.max(1.0);
                        walk = footwork(bot, tick, forward, right, room);
                    }
                } else {
                    // A ranged fighter strafes one way for a while, but
                    // not where the floor ends or a wall or an ally stands
                    // that way.
                    let floor = |side: f32| {
                        let under = floor_below(&self.simulation, feet + right * side * 0.9, &body);
                        let wall = super::admin_players::world_ray(
                            &self.simulation,
                            feet + Vec3::Y * 0.5,
                            right * side,
                            0.9,
                        );
                        under.is_some() && wall.is_none()
                    };
                    let ally = |side: f32| allies_near.iter().any(|d| d.dot(right * side) > 0.0);
                    let ground = |side: f32| floor(side) && !ally(side);
                    // Each leg turns back the other way, unless only this
                    // way is open. One that reaches an edge stands there
                    // until the leg is up; one that meets an ally, or is hit
                    // mid-leg, turns the other way at once.
                    let parted =
                        (hurt_by.is_some() || ally(brain.strafe.0)) && ground(-brain.strafe.0);
                    let side = brain.strafe_leg(tick, STRAFE_SECONDS, &ground, parted);
                    if ground(side) {
                        walk = right * side * 0.7;
                    }
                }
                Some(walk)
            }
            _ => None,
        };
        if let Some(walk) = stance {
            proposals.push(act::Proposal::walk(act::Mover::Stance, walk));
        }
        // A jet leg flies itself: climb in the open, cross, land.
        let mut missed = None;
        match wanted.map(|w| (w.feet, w.mode)) {
            Some((
                to,
                Mode::Jet {
                    from,
                    apex,
                    seconds,
                },
            )) if driving.is_none() => {
                let leg = brain
                    .jet_leg
                    .get_or_insert(crate::route::JetLeg::start(to, from, tick));
                if leg.to != to {
                    *leg = crate::route::JetLeg::start(to, from, tick);
                }
                let control = crate::route::jet(
                    leg,
                    feet,
                    Vec3::from(state.velocity),
                    state.grounded,
                    to,
                    apex,
                    self.peers[&bot].player.tuning(),
                );
                // Replan from what happened.
                if leg.failed(feet, state.grounded, body.step, seconds, tick) {
                    brain.jet_leg = None;
                    brain.route_failed();
                } else {
                    proposals.push(act::Proposal {
                        jet: Some(control.jet),
                        jump: Some(control.jump),
                        crouch: Some(false),
                        ..act::Proposal::walk(act::Mover::Jet, control.direction)
                    });
                }
            }
            Some((to, Mode::Leap { from, seconds })) if driving.is_none() => {
                brain.jet_leg = None;
                let tuning = self.peers[&bot].player.tuning();
                let leg = brain
                    .leap_leg
                    .get_or_insert(crate::route::LeapLeg::start(to, from, feet, tuning, tick));
                if leg.to != to {
                    *leg = crate::route::LeapLeg::start(to, from, feet, tuning, tick);
                }
                let control = crate::route::leap(
                    leg,
                    feet,
                    Vec3::from(state.velocity),
                    state.grounded,
                    tuning,
                    tick,
                );
                // Replan from what happened.
                if leg.failed(feet, state.grounded, body.step, seconds, tick) {
                    missed = Some((from, to));
                    brain.leap_leg = None;
                    brain.route_failed();
                } else {
                    proposals.push(act::Proposal {
                        jet: Some(false),
                        jump: Some(control.jump),
                        crouch: Some(false),
                        ..act::Proposal::walk(act::Mover::Leap, control.direction)
                    });
                }
            }
            Some((to, Mode::Climb { from, yaw, seconds })) if driving.is_none() => {
                brain.jet_leg = None;
                let began = *brain.climb_since.get_or_insert(tick);
                // Pushed into the rungs it climbs; past the last of them it
                // steps off toward the floor above.
                // Down, it backs off the edge facing the rungs, falls onto
                // them and lets itself down; past the last rung it walks on
                // toward the floor.
                let facing = Vec3::new(yaw.sin(), 0.0, -yaw.cos());
                let down = to.y < from.y - body.step;
                let direction = if (!down && feet.y >= to.y - body.step)
                    || (down && feet.y <= to.y + body.step)
                {
                    flat(to - feet).normalize_or_zero()
                } else if down {
                    -facing
                } else {
                    facing
                };
                if tick.saturating_sub(began) as f32 > (seconds * 2.0 + 4.0) * 120.0 {
                    // Replan from what happened.
                    missed = Some((from, to));
                    brain.climb_since = None;
                    brain.route_failed();
                } else {
                    proposals.push(act::Proposal {
                        jet: Some(false),
                        jump: Some(false),
                        crouch: Some(false),
                        ..act::Proposal::walk(act::Mover::Climb, direction)
                    });
                }
            }
            Some((to, Mode::Swim | Mode::Walk)) if swim.is_none() && wet && !state.grounded => {
                // Afloat: swim on toward it, rising where the way on (out
                // onto a higher bank) is higher.
                brain.jet_leg = None;
                if to.y > feet.y - 0.2 {
                    proposals.push(act::Proposal {
                        jump: Some(true),
                        ..act::Proposal::buttons(act::Mover::Swim)
                    });
                }
            }
            _ => brain.jet_leg = None,
        }
        if !wanted.is_some_and(|w| matches!(w.mode, Mode::Leap { .. })) {
            brain.leap_leg = None;
        }
        if !wanted.is_some_and(|w| matches!(w.mode, Mode::Climb { .. })) {
            brain.climb_since = None;
        }
        if swim.is_some() {
            // Up and down as a swimmer does: jump rises, crouch dives.
            let to = match behaviour {
                Behaviour::Fight => enemy.map(|seen| seen.feet),
                _ => wanted.map(|w| w.feet),
            };
            if let Some(to) = to {
                proposals.push(act::Proposal {
                    jump: Some(to.y > feet.y + 0.4),
                    crouch: Some(to.y < feet.y - 0.4),
                    ..act::Proposal::buttons(act::Mover::Swim)
                });
            }
        }
        if let Some(walk) = act.direction {
            proposals.push(act::Proposal::walk(act::Mover::Goof, walk));
        }
        if let Some(walk) = extra.direction {
            proposals.push(act::Proposal::walk(act::Mover::Dodge, walk));
        }
        if extra.stand {
            proposals.push(act::Proposal::walk(act::Mover::Stand, Vec3::ZERO));
        }
        // Falling, with jets, too fast to land unhurt: it holds them and
        // stops walking (they push straight up), as a player breaks a fall.
        let tuning = self.peers[&bot].player.tuning();
        if driving.is_none()
            && swim.is_none()
            && !wet
            && !state.grounded
            && state.velocity[1] < -BRAKE_FROM
            && kind.weight("fly") > 0.0
            && tuning.can_jet
            && state.energy > tuning.min_jet_energy
            && let Some(safe) = self.bot_safe_drop(bot)
            && let Some(height) = self.world_ray(feet + Vec3::Y * 0.1, Vec3::NEG_Y, 256.0)
            && crate::route::brake_fall(
                height - 0.1,
                -state.velocity[1],
                (2.0 * tuning.gravity.max(1.0) * safe).sqrt(),
                tuning,
            )
        {
            proposals.push(act::Proposal {
                jet: Some(true),
                crouch: Some(false),
                ..act::Proposal::walk(act::Mover::Brake, Vec3::ZERO)
            });
        }
        // Walking into something: hop, then plan again, then give up. One
        // judge says whether it is getting anywhere; held back at an edge
        // it is not (safety only takes a walk away, so a walk proposed is
        // one it tries). Getting somewhere is net progress across a window
        // (`route`), not moving at an instant: wobbling on a roof's edge or
        // between two spots is as stuck as standing against a wall. (Not
        // pressing against what it came to work: an item to pick up, a
        // brick or a body to use, at the goal itself.)
        let trying = proposals
            .iter()
            .max_by_key(|p| p.walk.is_some().then_some(p.mover))
            // Deliberate diversions are not failed attempts at the route.
            .filter(|p| !matches!(p.mover, act::Mover::Goof | act::Mover::Dodge))
            .and_then(|p| p.walk)
            .is_some_and(|walk| walk != Vec3::ZERO);
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        let at_work = at_work(
            brain.goal,
            feet,
            &body,
            wanted.is_some(),
            selected_objective.is_some_and(|v| v.feet_only()),
        );
        let walking = driving.is_none()
            && trying
            && pushing.is_none()
            && !at_work
            && wanted.is_some_and(|w| matches!(w.mode, Mode::Walk | Mode::Swim));
        let stalled = walking
            && brain
                .progress
                .stalled(feet, self.peers[&bot].player.tuning().forward, 120.0, tick);
        if !walking {
            brain.progress.reset();
        }
        // Trapped: trying again and again to get somewhere beyond
        // `2 * PINNED` (walking at it, or wanting a goal it has no route
        // to), and still within `PINNED` of where it began. A stroll that
        // gets there leaves the spot, which clears it, as does no try for
        // `TRY_GAP`. An objective's step is the step's to give up (its own
        // deadline), not a trap.
        let far_goal = brain.goal.is_some_and(|g| {
            !matches!(g, Goal::Objective(_))
                && flat(g.point(brain.home) - feet).length() > 2.0 * PINNED
        });
        let tries = far_goal
            && driving.is_none()
            && pushing.is_none()
            && !at_work
            && (walking || wanted.is_none());
        brain.pinned = update_pinned(
            brain.pinned,
            feet,
            tick,
            tries,
            state.grounded || wet || state.jetting,
        );
        // A goof's, an extra's, an objective's (into a body) or the stall
        // judge's hop, which safety lets through where it comes down on
        // floor. The first window gone nowhere hops (off a body it stands
        // on, over what its shins catch); the next plans again.
        let into_body = selected_objective.is_some_and(|v| v.jump);
        let stall_hop = stalled && brain.progress.stalls() == 1;
        // Stalled while still moving (wobbling between two spots, not
        // pressed against what it cannot pass): its jump carries it on the
        // way it moves, so safety judges where it comes down, as a hop's.
        let in_place = flat(Vec3::from(state.velocity)).length() <= STILL_HOP;
        let controls = act::resolve(
            &mut proposals,
            act::Press {
                hop: act.jump || extra.jump || into_body || stall_hop && !in_place,
                jump: stall_hop && in_place || support_jump,
                crouch: act.crouch || extra.crouch,
                jet: extra.jet,
            },
        );
        (input.crouch, input.jet) = (controls.crouch, controls.jet);
        // Safety follows the exact leg the controller is executing,
        // including a verified bridge into the route. Later waypoints do
        // not authorize this step's descent.
        let route_floor = wanted.map(|way| way.feet.y);
        // The walk grid leaves vehicles out. Walk around them except
        // when pushing one or boarding the vehicle we're approaching.
        // A narrow bay can leave no space beside the door. Within a
        // stride, hop onto the sill when walking into the hull stalls.
        // Use the usual landing check and the real boarding reach.
        let boarding = selected_objective
            .filter(|_| {
                driving.is_none()
                    && swim.is_none()
                    && !wet
                    && matches!(controls.by, None | Some(act::Mover::Route))
            })
            .and_then(|view| view.board)
            .and_then(|(id, seat)| {
                self.observed_vehicle(id)
                    .and_then(|v| v.seats.get(usize::from(seat)))
            })
            .map(|seat| Vec3::from(seat.transform.position) - feet)
            .filter(|delta| {
                flat(*delta).length() < body.width * 3.0 && delta.y.abs() < body.height
            });
        let controls = act::Controls {
            hop: controls.hop
                || boarding.is_some()
                    && state.grounded
                    && flat(Vec3::from(state.velocity)).length() < 1.,
            walk: if let Some(delta) = boarding {
                flat(delta).normalize_or_zero()
            } else if driving.is_none() && pushing.is_none() {
                self.bot_vehicle_detour(bot, controls.walk, quarry, goal_at)
            } else {
                controls.walk
            },
            ..controls
        };
        let (direction, vetoed, jump) = self.bot_safe_walk(
            bot,
            &body,
            feet,
            &state,
            controls,
            act::Ground {
                route_floor,
                driving: driving.is_some(),
                swimming: swim.is_some() || wet,
                air_leg: matches!(
                    controls.by,
                    Some(act::Mover::Jet | act::Mover::Leap | act::Mover::Climb)
                ),
            },
        );
        // Facing the way it walks, it turns into a sharp bend (a stair's
        // landing, a wall's end) before it goes on at full pace, rather than
        // sidestepping or backing round it while its head comes about.
        let direction = if controls.by == Some(act::Mover::Route)
            && self.bots.brains[&bot].acted.look == act::Looker::Route
            && driving.is_none()
            && state.grounded
        {
            direction * turn_pace(direction.dot(forward))
        } else {
            direction
        };
        let brain = self.bots.brains.get_mut(&bot).unwrap();
        input.forward = direction.dot(forward).clamp(-1.0, 1.0);
        input.right = direction.dot(right).clamp(-1.0, 1.0);
        input.jump = jump;
        let mut forget = false;
        if stalled && brain.progress.stalls() > 1 && wanted.is_some() {
            // A crowd at this height may explain the stall without a world edit.
            let jammed = self.peers.iter().any(|(&other, p)| {
                let distance = (body.width + p.player.tuning().width) * 0.5 + CLEARANCE_BODIES;
                other != bot
                    && p.combat.alive
                    && same_level(p)
                    && flat(Vec3::from(p.player.state().feet) - feet).length_squared()
                        < distance * distance
            });
            brain.route_failed();
            // Stuck: what it was doing is not working.
            let cfg = &brain.kind.surprise;
            let route = brain.surprise.chosen(surprise::Domain::Route);
            brain.surprise.outcome(
                cfg,
                surprise::Domain::Behaviour,
                behaviour as u32,
                false,
                tick,
            );
            if let Some(route) = route.filter(|_| behaviour == Behaviour::Chase) {
                brain
                    .surprise
                    .outcome(cfg, surprise::Domain::Route, route, false, tick);
            }
            // What blocked it may be newer than the grid: look again. Not
            // when other bodies hold it up (a crowd in a gap): that way is
            // open, and the search keeps off where they stand.
            forget = !jammed;
            if brain.replans > MAX_REPLANS {
                brain.goal = None;
                brain.explore.to = None;
                if behaviour == Behaviour::Arm {
                    // No way to the item: pass it over.
                    brain.arming.pass_over(tick);
                }
                if let Some(carry) = brain.carry.as_mut() {
                    // No way to open space: throw from here.
                    carry.to = Spot::Found(None);
                }
                if behaviour == Behaviour::Objective {
                    brain
                        .objective
                        .navigation_failed(tick, "objective navigation blocked");
                }
                brain.replans = 0;
                brain.next_wander = tick + 120;
                if let Some(c) = self.bots.claims.owner_claim(bot, tick) {
                    self.bots.claims.fail(bot, c.resource, tick);
                }
            }
        }
        brain.acted.walk = controls.by;
        brain.acted.held_back = vetoed;
        brain.acted.stalls = brain.progress.stalls();
        brain.acted.replans = brain.replans;
        brain.sequence += 1;
        let sequence = brain.sequence;
        if state.grounded {
            brain.footing = feet;
        }
        let brain_footing = brain.footing;
        if brain.acted.stalls == 2 {
            self.tell_stall(bot, feet, tick);
            if stalled {
                self.bots.reports.tell(Report::Stalled(bot));
            }
        }
        if forget && let Some((_, nav)) = self.bots.navs.iter_mut().find(|(b, _)| *b == body) {
            nav.resample(feet - Vec3::splat(1.0), feet + Vec3::splat(1.0), &body);
            // What it walked toward and got nowhere: the grid avoids that
            // way out of where it stands a while, for every body of this
            // size (`Nav::avoid_walk`).
            if let Some(next) = wanted.filter(|w| w.through.is_none()) {
                nav.avoid_walk(
                    brain_footing,
                    next.feet,
                    body.width * 0.5,
                    tick + AVOID_TICKS,
                );
            }
        }
        // A leap that missed: that leap alone is avoided.
        if let Some((from, to)) = missed
            && let Some((_, nav)) = self.bots.navs.iter_mut().find(|(b, _)| *b == body)
        {
            nav.avoid(from, to, tick + AVOID_TICKS);
        }
        // A kind whose only attack is its ability or its touch pulls no
        // trigger: its hands are empty.
        let body_only = held.is_none() && bite.is_none() && !vehicle_weapon;
        self.bot_act(
            bot,
            tick,
            sequence,
            Act {
                input,
                wanted,
                behaviour,
                weapon,
                bite,
                native,
                native_choice,
                target: sight.target,
                fire: fire && !body_only,
                grabbing,
                gunning,
                vehicle_weapon,
                charged_ready,
                mounted_charging,
                objective: selected_objective,
                goof_trigger: act.trigger,
                breach: breach.map(|mut a| {
                    let delta = a.aim - eye;
                    a.ready &= wrap(yaw_to(delta) - input.yaw).abs() < 0.025
                        && (pitch_to(delta) - input.pitch).abs() < 0.025;
                    a
                }),
                callout,
            },
        )
    }
}

#[cfg(test)]
mod work_tests {
    use super::*;

    /// A bot a step below a weapon, near it across, with the step still to
    /// climb is on its way, not at its work: getting nowhere there is a
    /// stall (the Afghanistan cubby, where one stood frozen for minutes).
    /// At a body or brick it works, pressing on is the work.
    #[test]
    fn near_a_weapon_with_a_step_still_to_climb_is_not_at_work() {
        let body = Body::of(&crate::player::PlayerTuning::default(), 1.0);
        let (feet, item) = (Vec3::new(-84.36, 16.4, 37.5), Vec3::new(-85.5, 17.9, 37.77));
        assert!(!at_work(Some(Goal::Arm(item)), feet, &body, true, false));
        assert!(at_work(Some(Goal::Arm(item)), feet, &body, false, false));
        assert!(at_work(
            Some(Goal::Interact(item)),
            feet,
            &body,
            true,
            false
        ));
    }

    #[test]
    fn an_objective_on_another_floor_does_not_suppress_stall_recovery() {
        let body = Body::of(&crate::player::PlayerTuning::default(), 1.0);
        let feet = Vec3::ZERO;
        let close = Vec3::new(0.5, body.height * 0.5, 0.0);
        let upstairs = close + Vec3::Y * (body.height * 2.0);
        assert!(at_work(
            Some(Goal::Objective(close)),
            feet,
            &body,
            true,
            true
        ));
        assert!(!at_work(
            Some(Goal::Objective(upstairs)),
            feet,
            &body,
            true,
            true
        ));
        assert!(at_work(
            Some(Goal::Objective(upstairs)),
            feet,
            &body,
            true,
            false
        ));
        assert!(!at_work(
            Some(Goal::Objective(-upstairs)),
            feet,
            &body,
            true,
            true
        ));
    }

    #[test]
    fn a_supported_melee_jump_requires_an_elevated_reachable_target() {
        let eye = Vec3::ZERO;
        let reach = 2.0;
        let apex = 3.0;
        assert_eq!(
            support_jump_rise(eye, Vec3::new(0.0, 4.0, 0.0), reach, apex),
            Some(2.0)
        );
        assert!(support_jump_rise(eye, Vec3::new(0.0, 6.0, 0.0), reach, apex).is_none());
        assert!(support_jump_rise(eye, Vec3::new(2.1, 3.0, 0.0), reach, apex).is_none());
        assert!(support_jump_rise(eye, Vec3::Y, reach, apex).is_none());
        assert!(support_jump_rise(eye, Vec3::NEG_Y * 4.0, reach, apex).is_none());
        assert!(support_jump_rise(eye, Vec3::Y * 4.0, f32::NAN, apex).is_none());
    }
}

#[cfg(test)]
mod strafe_tests {
    use super::*;

    #[test]
    fn strafe_legs_vary_about_their_mean() {
        for bot in [1, 7, 42] {
            let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, bot, 0);
            let mean = 3.5;
            let (mut tick, mut legs, mut sides) = (0u64, Vec::new(), Vec::new());
            for _ in 0..400 {
                let side = brain.strafe_leg(tick, mean, &|_| true, false);
                let until = brain.strafe.1;
                legs.push((until - tick) as f32 / 120.0);
                sides.push(side);
                tick = until;
            }
            let n = legs.len() as f32;
            let m = legs.iter().sum::<f32>() / n;
            let sd = (legs.iter().map(|l| (l - m).powi(2)).sum::<f32>() / n).sqrt();
            assert!((m - mean).abs() < 0.25, "bot {bot} mean {m}");
            assert!(sd / m > 0.25, "bot {bot} cv {}", sd / m);
            let kept = sides.windows(2).filter(|w| w[0] == w[1]).count();
            assert!(kept > 40 && kept < 160, "bot {bot} kept on {kept} times");
        }
    }

    #[test]
    fn hits_through_a_leg_turn_the_strafe_once() {
        let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, 5, 0);
        let side = brain.strafe_leg(0, 3.5, &|_| true, false);
        // Hit on two ticks running, mid-leg: it turns at the first only.
        let first = brain.strafe_leg(10, 3.5, &|_| true, true);
        let second = brain.strafe_leg(11, 3.5, &|_| true, true);
        assert_eq!((first, second), (-side, -side));
        // A new leg may turn at once again.
        let until = brain.strafe.1;
        let next = brain.strafe_leg(until, 3.5, &|_| true, false);
        assert_eq!(brain.strafe_leg(until + 1, 3.5, &|_| true, true), -next);
    }

    #[test]
    fn a_strafe_turns_at_once_from_a_closed_side() {
        let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, 3, 0);
        let side = brain.strafe_leg(0, 3.5, &|_| true, false);
        let other = brain.strafe_leg(1, 3.5, &|s| s != side, true);
        assert_eq!(other, -side);
    }
}

#[cfg(test)]
mod footwork_tests {
    use super::*;

    #[test]
    fn melee_footwork_steps_in_out_aside_and_stands_unlike_its_neighbours() {
        let (forward, right) = (Vec3::NEG_Z, Vec3::X);
        let steps = |bot| {
            (0..1200)
                .map(|t| footwork(bot, t, forward, right, true))
                .collect::<Vec<_>>()
        };
        for bot in 1..=4 {
            let s = steps(bot);
            let into = s.iter().filter(|d| d.dot(forward) > 0.0).count();
            let out = s.iter().filter(|d| d.dot(forward) < 0.0).count();
            let aside = s.iter().filter(|d| d.dot(right).abs() > 0.0).count();
            let still = s.iter().filter(|d| **d == Vec3::ZERO).count();
            assert!(
                into > 150 && out > 150 && aside > 150 && still > 150,
                "bot {bot}: {into} {out} {aside} {still}"
            );
            // Net drift stays small: it does not walk off its band.
            let net: f32 = s.iter().map(|d| d.dot(forward)).sum::<f32>() / s.len() as f32;
            assert!(net.abs() < 0.2, "bot {bot} drifts {net}");
        }
        assert_ne!(steps(1), steps(2));
        // At the edge of its reach it never steps back out of it.
        for bot in 1..=4 {
            assert!((0..1200).all(|t| footwork(bot, t, forward, right, false).dot(forward) >= 0.0));
        }
    }
}

#[cfg(test)]
mod trap_progress_tests {
    use super::*;

    #[test]
    fn confinement_evidence_expires_on_geometry_actor_or_location_change() {
        let observed = Some((Vec3::ZERO, 100, 7));
        assert_eq!(valid_confinement(observed, Vec3::X, 7, false), observed);
        assert!(valid_confinement(observed, Vec3::X, 8, false).is_none());
        assert!(valid_confinement(observed, Vec3::X, 7, true).is_none());
        assert!(valid_confinement(observed, Vec3::X * 5.0, 7, false).is_none());
    }

    #[test]
    fn climbing_is_progress_but_a_stationary_bot_can_still_be_trapped() {
        let mut climbing = None;
        let mut stationary = None;
        let mut hopping = None;
        for tick in 0..=3600 {
            // Three units every ten seconds: slower than an ordinary stair,
            // yet enough physical headway to leave each two-unit trap area.
            let feet = Vec3::Y * (tick as f32 * 3.0 / 1200.0);
            climbing = update_pinned(climbing, feet, tick, true, true);
            stationary = update_pinned(stationary, Vec3::ZERO, tick, true, true);
            let airborne = tick % 120 < 60;
            let hop_feet = if airborne { Vec3::Y * 3.0 } else { Vec3::ZERO };
            hopping = update_pinned(hopping, hop_feet, tick, true, !airborne);
            assert_eq!(trapped(climbing), 0.0, "climbing at tick {tick}");
        }
        assert_eq!(trapped(stationary), 1.0);
        assert_eq!(trapped(hopping), 1.0, "hopping in place is not progress");
        assert!(update_pinned(stationary, Vec3::ZERO, 3600 + TRY_GAP, false, true).is_none());
    }
}

/// What each of a bot's options would do (`team::Choice`): where it would
/// stand, what it acts on and whose seat it takes. A fight stands where it
/// is, or at `exit`, the nearest place out of a teammate's line of fire.
#[allow(clippy::too_many_arguments)]
fn team_choices(
    opportunity: Option<interactions::Opportunity>,
    enemy: Option<Seen>,
    memory: Option<Knowledge>,
    arm: Option<Vec3>,
    objective: Option<objectives::View>,
    home: Vec3,
    stand: Vec3,
    carries: Option<(u64, Vec3)>,
    explore: Option<Vec3>,
) -> [team::Choice; Behaviour::COUNT] {
    use claims::{Resource, Target};
    let mut c = [team::Choice::default(); Behaviour::COUNT];
    let at = |b: Behaviour| b as usize;
    // Where it would go looking: teammates look elsewhere (`explore`).
    c[at(Behaviour::Explore)].place = explore;
    if let Some(o) = opportunity {
        c[at(Behaviour::Interact)] = team::Choice {
            place: Some(o.point),
            target: match o.resource {
                Resource::Body { vehicle } => Some(Target::Object(vehicle)),
                Resource::Seat { .. } => None,
            },
            seat: match o.resource {
                Resource::Seat { vehicle, .. } => Some(vehicle),
                Resource::Body { .. } => None,
            },
            ..Default::default()
        };
    }
    if let Some(seen) = enemy {
        let target = Some(Target::Player(seen.owner));
        c[at(Behaviour::Fight)] = team::Choice {
            place: Some(stand),
            target,
            ..Default::default()
        };
        c[at(Behaviour::Chase)].target = target;
    }
    // A search goes to look where the enemy was: searchers crowd one spot,
    // but one coming to back up an ally on that enemy is not a pile-on.
    if let Some(k) = memory {
        c[at(Behaviour::Search)].place = Some(k.at);
    }
    c[at(Behaviour::Arm)].place = arm;
    c[at(Behaviour::Return)].place = Some(home);
    if let Some(v) = objective {
        c[at(Behaviour::Objective)] = team::Choice {
            // Only a team's step crowds a teammate's: one's own progress
            // is not given way to an ally making the same.
            place: (v.shared).then_some(v.point),
            target: v
                .resource
                .map(|r| Target::Object(r.vehicle()))
                .or(v.enemy.map(Target::Player)),
            seat: v.board.map(|(vehicle, _)| vehicle),
            ..Default::default()
        };
    }
    for choice in &mut c {
        choice.carries = carries;
    }
    c
}

#[cfg(test)]
mod hop_tests {
    use super::*;
    use crate::player::MoveInput;

    /// A player standing on a deck whose edge is 4 units ahead (+z) of
    /// the origin.
    fn deck() -> (Session, OwnerId) {
        use rapier3d::prelude::*;
        let world = bri_world::World::new("Hops".into(), "fixture".into(), vec![[1.0; 4]]);
        let deck =
            ColliderBuilder::cuboid(20.0, 0.5, 12.0).translation(Vector::new(0.0, -0.5, -8.0));
        let sim =
            crate::simulation::Simulation::new(world, crate::testing::definitions(), vec![deck])
                .unwrap();
        let mut s = Session::new(sim);
        let owner = s
            .join("Hopper".into(), Vec3::new(0.0, 0.05, -10.0), false)
            .unwrap();
        for _ in 0..30 {
            s.step().unwrap();
        }
        (s, owner)
    }

    /// Seconds a real hop is in the air: from leaving the deck until it
    /// stands again, its jets held for `jet_ticks`, with a move each tick as
    /// a client sends them.
    fn airborne(jet_ticks: u64) -> (f32, crate::player::PlayerTuning) {
        let (mut s, owner) = deck();
        let mut left = None;
        let mut airborne = 0u32;
        for tick in 0..600u64 {
            s.movement(
                owner,
                tick + 1,
                MoveInput {
                    jump: tick == 0,
                    jet: tick < jet_ticks,
                    ..Default::default()
                },
            )
            .unwrap();
            s.step().unwrap();
            let grounded = s.peers[&owner].player.state().grounded;
            match (left, grounded) {
                (None, false) => left = Some(tick),
                (Some(_), true) => break,
                _ => {}
            }
            if left.is_some() {
                airborne += 1;
            }
        }
        (
            airborne as f32 / 120.0,
            s.peers[&owner].player.tuning().clone(),
        )
    }

    /// The motor steps v20's 32 ms ticks inside the 120 Hz steps, so it
    /// stands again up to a few steps after the exact landing: three of its
    /// ticks.
    const LANDING_SLACK: f32 = 3.0 * crate::player::TORQUE_TICK;

    #[test]
    fn a_hop_is_judged_over_the_time_a_real_jump_is_in_the_air() {
        let (measured, tuning) = airborne(0);
        let flight = hop_flight(&tuning, 0.0);
        assert!(
            (measured - flight).abs() < LANDING_SLACK,
            "a jump is {measured} s in the air, judged {flight} s"
        );
        // Moving 4 units from the edge, a little too fast it comes down
        // past it; a little slow, on the deck.
        let (mut s, _) = deck();
        s.step().unwrap();
        let at = Vec3::ZERO;
        let speed = 4.0 / flight;
        assert!(!hop_lands(
            &s.simulation,
            at,
            Vec3::Z * speed * 1.2,
            &tuning,
            0.0
        ));
        assert!(hop_lands(
            &s.simulation,
            at,
            Vec3::Z * speed * 0.8,
            &tuning,
            0.0
        ));
    }

    #[test]
    fn a_hop_that_fires_its_jets_is_judged_over_its_jetted_flight() {
        let jets = extras::HOP_TICKS;
        let (measured, tuning) = airborne(jets);
        let flight = hop_flight(&tuning, jets as f32 / 120.0);
        assert!(
            (measured - flight).abs() < LANDING_SLACK,
            "a jetted hop is {measured} s in the air, judged {flight} s"
        );
        assert!(flight > hop_flight(&tuning, 0.0) + LANDING_SLACK);
        // At a speed the plain hop lands from, the jetted one goes off.
        let (s, _) = deck();
        let speed = 4.0 / flight;
        assert!(hop_lands(
            &s.simulation,
            Vec3::ZERO,
            Vec3::Z * speed,
            &tuning,
            0.0
        ));
        assert!(!hop_lands(
            &s.simulation,
            Vec3::ZERO,
            Vec3::Z * speed * 1.1,
            &tuning,
            jets as f32 / 120.0
        ));
    }
}

#[cfg(test)]
mod navigation_body_tests {
    use super::*;

    #[test]
    fn brief_lost_sight_and_nearby_warnings_keep_the_pursuit_frontier() {
        let feet = Vec3::ZERO;
        let target = Vec3::new(10.0, 30.0, 0.0);
        let mut brain = Brain::new(None, BotKind::default(), feet, 1, 0);
        brain.set_goal(Some(Goal::Chase(target)));
        brain.search = Some(Search::new(feet, target, 72.0));
        for (tick, offset) in [(1, 0.0), (2, 0.4), (3, -0.4)] {
            brain.memory = Some(Knowledge {
                subject: 2,
                at: target + Vec3::X * offset,
                observed: tick,
                expires: 1200,
            });
            brain.pursue(None, false, 1.0, feet, 0.5, tick);
            assert!(
                brain.search.is_some(),
                "a nearby report must not discard an unfinished route"
            );
        }
        let seen = Seen {
            owner: 2,
            real: target,
            feet: target,
            eye: target,
            aim: target,
            way: Way {
                aim: target,
                carry: None,
                length: target.length(),
            },
        };
        brain.pursue(Some(seen), false, 1.0, feet, 0.5, 4);
        assert!(
            brain.search.is_some(),
            "regaining sight of the same destination keeps the frontier"
        );
        brain.search = None;
        brain.plan = vec![Waypoint::walk(Vec3::X), Waypoint::walk(target)];
        brain.pursue(None, false, 1.0, feet, 0.5, 4);
        assert_eq!(
            brain.plan.len(),
            2,
            "lost sight also keeps an existing route"
        );
        brain.pursue(Some(seen), false, 1.0, feet, 0.5, 4);
        assert_eq!(brain.plan.len(), 2, "regained sight keeps that route");
        for tick in 5..600 {
            brain.pursue(None, false, 1.0, feet, 0.5, tick);
            assert_eq!(
                brain.plan.len(),
                2,
                "travel is not time spent searching the destination"
            );
        }
        brain.plan.clear();
        brain.search = Some(Search::new(feet, target, 72.0));
        brain.memory = Some(Knowledge {
            subject: 2,
            at: target + Vec3::X * 12.0,
            observed: 600,
            expires: 1200,
        });
        brain.pursue(None, false, 1.0, feet, 0.5, 600);
        assert!(
            brain.search.is_none(),
            "materially displaced evidence needs a new route"
        );
    }

    #[test]
    fn a_settled_visible_enemy_does_not_restart_the_same_failed_route() {
        let feet = Vec3::ZERO;
        let target = Vec3::new(10.0, 12.0, 0.0);
        let mut brain = Brain::new(None, BotKind::default(), feet, 1, 0);
        brain.goal = Some(Goal::Chase(target));
        brain.out_of_reach = Some(target);
        brain.settled = true;
        let seen = |at: Vec3| Seen {
            owner: 2,
            real: at,
            feet: at,
            eye: at,
            aim: at,
            way: Way {
                aim: at,
                carry: None,
                length: at.length(),
            },
        };
        brain.pursue(Some(seen(target + Vec3::X * 0.1)), false, 1.0, feet, 0.5, 1);
        assert!(
            brain.settled,
            "small target movement must not restart a failed route"
        );
        assert_eq!(brain.goal, Some(Goal::Chase(target)));
        let moved = target + Vec3::X * (CHASE_SLACK + 1.0);
        brain.pursue(Some(seen(moved)), false, 1.0, feet, 0.5, 2);
        assert!(
            !brain.settled,
            "a materially moved target must be replanned"
        );
        assert_eq!(brain.goal, Some(Goal::Chase(moved)));
    }

    #[test]
    fn a_settled_chase_retries_when_its_unreachable_marker_is_for_an_old_target_position() {
        let feet = Vec3::ZERO;
        let target = Vec3::new(10.0, 0.0, 0.0);
        let mut brain = Brain::new(None, BotKind::default(), feet, 1, 0);
        brain.goal = Some(Goal::Chase(target));
        brain.out_of_reach = Some(target + Vec3::Z * (CHASE_SLACK + 1.0));
        brain.settled = true;
        let seen = Seen {
            owner: 2,
            real: target,
            feet: target,
            eye: target,
            aim: target,
            way: Way {
                aim: target,
                carry: None,
                length: target.length(),
            },
        };
        brain.pursue(Some(seen), false, 1.0, feet, 0.5, 1);
        assert!(
            !brain.settled,
            "stale failure must not suppress the current route"
        );
        assert_eq!(brain.out_of_reach, None);
        assert_eq!(brain.goal, Some(Goal::Chase(target)));
    }

    #[test]
    fn a_budget_partial_with_headway_does_not_reject_a_reachable_enemy() {
        use rapier3d::prelude::ColliderBuilder;
        let from = Vec3::new(-2.0, 0.05, 0.0);
        let to = Vec3::new(4.0, 0.05, 0.0);
        let simulation = crate::simulation::Simulation::new(
            bri_world::World::new("Enemy detour".into(), "fixture".into(), vec![[1.0; 4]]),
            crate::testing::definitions(),
            vec![
                ColliderBuilder::cuboid(12.0, 0.5, 12.0).translation(Vec3::new(0.0, -0.5, 0.0)),
                ColliderBuilder::cuboid(0.2, 5.0, 8.0).translation(Vec3::new(0.0, 5.0, 0.0)),
            ],
        )
        .unwrap();
        let mut session = Session::new(simulation);
        let bot = session.join("Searcher".into(), from, true).unwrap();
        let mut brain = Brain::new(None, BotKind::default(), from, bot, 0);
        brain.goal = Some(Goal::Chase(to));
        brain.chase_feet = Some(to);
        brain.reach = (1.0, 2.0);
        // Force the same soft-limit boundary cheaply. The best early node
        // makes horizontal headway toward the wall but is not the real detour.
        brain.search = Some(Search::new(from, to, 24.0).limited(64));
        session.bots.brains.insert(bot, brain);
        let body = Body::of(session.peers[&bot].player.tuning(), 1.0);
        let state = session.peers[&bot].player.state().clone();
        let mut found = false;
        for tick in 1..=600 {
            for (_, nav) in &mut session.bots.navs {
                nav.begin_tick();
            }
            session.bot_path(bot, from, &body, Default::default(), None, &state, tick);
            let brain = &session.bots.brains[&bot];
            assert!(
                brain.out_of_reach.is_none(),
                "a time-sliced planning limit is not evidence that the enemy cannot be reached"
            );
            if brain.search.is_none() {
                found = brain
                    .plan
                    .last()
                    .is_some_and(|way| way.feet.distance(to) < 2.0);
                break;
            }
        }
        assert!(
            found,
            "the retained frontier must find the walk around the wall"
        );
    }

    #[test]
    fn an_objective_keeps_its_frontier_for_a_detour_after_a_soft_limit() {
        use rapier3d::prelude::ColliderBuilder;
        let from = Vec3::new(-2.0, 0.05, 0.0);
        let to = Vec3::new(4.0, 0.05, 0.0);
        let simulation = crate::simulation::Simulation::new(
            bri_world::World::new("Objective detour".into(), "fixture".into(), vec![[1.0; 4]]),
            crate::testing::definitions(),
            vec![
                ColliderBuilder::cuboid(12.0, 0.5, 12.0).translation(Vec3::new(0.0, -0.5, 0.0)),
                ColliderBuilder::cuboid(0.2, 5.0, 8.0).translation(Vec3::new(0.0, 5.0, 0.0)),
            ],
        )
        .unwrap();
        let mut session = Session::new(simulation);
        let bot = session.join("Searcher".into(), from, true).unwrap();
        let mut brain = Brain::new(None, BotKind::default(), from, bot, 0);
        brain.goal = Some(Goal::Objective(to));
        brain.search = Some(Search::new(from, to, 24.0).limited(64));
        session.bots.brains.insert(bot, brain);
        let body = Body::of(session.peers[&bot].player.tuning(), 1.0);
        let state = session.peers[&bot].player.state().clone();
        let mut found = false;
        for tick in 1..=600 {
            for (_, nav) in &mut session.bots.navs {
                nav.begin_tick();
            }
            session.bot_path(bot, from, &body, Default::default(), None, &state, tick);
            let brain = &session.bots.brains[&bot];
            if brain.search.is_none() {
                found = brain
                    .plan
                    .last()
                    .is_some_and(|way| way.feet.distance(to) < 2.0);
                break;
            }
        }
        assert!(
            found,
            "the objective search must retain its frontier and find the route around the wall"
        );
    }

    #[test]
    fn distant_partial_progress_does_not_send_bots_under_an_elevated_goal() {
        let start = Vec3::ZERO;
        let goal = Vec3::new(0.0, 40.0, 100.0);
        assert!(useful_partial_progress(
            start,
            goal,
            Some(Vec3::Z * 50.0),
            1.25,
            2.25
        ));
        assert!(!useful_partial_progress(
            start,
            goal,
            Some(Vec3::Z * 99.0),
            1.25,
            2.25
        ));
        assert!(!useful_partial_progress(
            start,
            goal,
            Some(Vec3::NEG_Z * 10.0),
            1.25,
            2.25
        ));
        assert!(!useful_partial_progress(start, goal, None, 1.25, 2.25));
    }

    #[test]
    fn a_partial_stair_route_counts_rise_without_requiring_horizontal_distance() {
        for sign in [-1.0, 1.0] {
            let goal = Vec3::Y * sign * 30.0;
            assert!(useful_partial_progress(
                Vec3::ZERO,
                goal,
                Some(Vec3::new(8.0, sign * 4.0, 0.0)),
                1.25,
                2.25
            ));
            assert!(!useful_partial_progress(
                Vec3::ZERO,
                goal,
                Some(Vec3::new(0.0, sign * 0.2, 0.0)),
                1.25,
                2.25
            ));
            assert!(!useful_partial_progress(
                Vec3::X * 20.,
                goal,
                Some(Vec3::Y * sign * 4.0),
                1.25,
                2.25
            ));
            assert!(!useful_partial_progress(
                Vec3::ZERO,
                goal,
                Some(Vec3::new(8.0, -sign * 4.0, 0.0)),
                1.25,
                2.25
            ));
        }
    }

    #[test]
    fn replanned_underfoot_waypoints_cannot_erase_a_stationary_walk() {
        for moving in [false, true] {
            let sim = crate::simulation::Simulation::new(
                bri_world::World::new("Waypoint headway".into(), "fixture".into(), vec![[1.0; 4]]),
                crate::testing::definitions(),
                vec![],
            )
            .unwrap();
            let mut s = Session::new(sim);
            let bot = s.join("Walker".into(), Vec3::ZERO, true).unwrap();
            let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, bot, 0);
            brain.set_goal(Some(Goal::Objective(Vec3::X * 30.0)));
            s.bots.brains.insert(bot, brain);
            let body = Body::of(s.peers[&bot].player.tuning(), 1.0);
            let state = s.peers[&bot].player.state().clone();
            let mut stalls = 0;
            for tick in 0..360 {
                let feet = if moving {
                    Vec3::X * (tick as f32 / 120.0) * 6.0
                } else {
                    Vec3::ZERO
                };
                if tick % 12 == 0 {
                    s.bots.brains.get_mut(&bot).unwrap().plan =
                        vec![Waypoint::walk(feet), Waypoint::walk(Vec3::X * 30.0)];
                }
                let next = s.bot_path(bot, feet, &body, Default::default(), None, &state, tick);
                assert!(
                    next.is_some(),
                    "there is a proposed walk after the underfoot waypoint"
                );
                stalls += usize::from(
                    s.bots
                        .brains
                        .get_mut(&bot)
                        .unwrap()
                        .progress
                        .stalled(feet, 6.0, 120.0, tick),
                );
            }
            assert_eq!(
                stalls == 0,
                moving,
                "only real displacement satisfies the walk"
            );
        }
    }

    #[test]
    fn a_stalled_approach_cannot_skip_an_unfinished_jump_or_crouched_landing() {
        for (jump, crouch) in [(false, false), (true, false), (false, true), (true, true)] {
            let sim = crate::simulation::Simulation::new(
                bri_world::World::new("Required stance".into(), "fixture".into(), vec![[1.0; 4]]),
                crate::testing::definitions(),
                vec![],
            )
            .unwrap();
            let mut s = Session::new(sim);
            let bot = s.join("Walker".into(), Vec3::ZERO, true).unwrap();
            let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, bot, 0);
            let goal = Vec3::X * 30.0;
            let required = Waypoint {
                feet: Vec3::new(0.65, 1.2, 0.0),
                jump,
                crouch,
                through: None,
                mode: Mode::Walk,
            };
            brain.set_goal(Some(Goal::Chase(goal)));
            brain.plan = vec![required, Waypoint::walk(goal)];
            brain.progress.stalled(Vec3::ZERO, 8.0, 120.0, 0);
            assert!(brain.progress.stalled(Vec3::ZERO, 8.0, 120.0, 91));
            s.bots.brains.insert(bot, brain);
            let body = Body::of(s.peers[&bot].player.tuning(), 1.0);
            let state = s.peers[&bot].player.state().clone();
            let next = s
                .bot_path(bot, Vec3::ZERO, &body, Default::default(), None, &state, 92)
                .unwrap();
            assert_eq!(
                next.feet,
                if jump || crouch { required.feet } else { goal },
                "jump={jump}, crouch={crouch}: only plain walking points may be skipped at a jam"
            );
            assert_eq!(
                s.bots.brains[&bot].progress.stalls(),
                1,
                "a waypoint is not physical progress"
            );
        }
    }

    #[test]
    fn changing_search_targets_cannot_erase_failed_physical_headway() {
        for moving in [false, true] {
            let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, 1, 0);
            let mut failures = 0;
            for tick in 0..360 {
                if tick % 12 == 0 {
                    brain.set_goal(Some(Goal::Search(Vec3::new(tick as f32, 2.0, 30.0))));
                }
                let feet = if moving {
                    Vec3::X * (tick as f32 / 120.0) * 6.0
                } else {
                    Vec3::ZERO
                };
                if brain.progress.stalled(feet, 6.0, 120.0, tick) {
                    failures += 1;
                }
            }
            if moving {
                assert_eq!(failures, 0, "ordinary moving pursuit is still progress");
            } else {
                assert!(
                    failures >= 2,
                    "retargeting must not suppress hop/replan recovery"
                );
            }
            brain.set_goal(None);
            assert_eq!(
                brain.progress.stalls(),
                0,
                "an intentional stop ends the attempt"
            );
        }
    }

    #[test]
    fn an_ungrounded_empty_route_can_depart_but_real_flight_and_guards_do_not() {
        let sim = crate::simulation::Simulation::new(
            bri_world::World::new("Departure".into(), "fixture".into(), vec![[1.0; 4]]),
            crate::testing::definitions(),
            vec![
                rapier3d::prelude::ColliderBuilder::cuboid(30.0, 0.5, 30.0)
                    .translation(Vec3::new(0.0, -0.5, 0.0)),
            ],
        )
        .unwrap();
        let mut s = Session::new(sim);
        let feet = Vec3::Y * 2.0;
        let bot = s.join("Hung up".into(), feet, true).unwrap();
        let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, bot, 0);
        brain.set_goal(Some(Goal::Objective(Vec3::X * 20.0)));
        brain.path_stop = Some((feet, 0));
        s.bots.brains.insert(bot, brain);
        let body = Body::of(s.peers[&bot].player.tuning(), 1.0);
        let mut state = s.peers[&bot].player.state().clone();
        state.grounded = false;
        assert!(s.bot_stranded_step(bot, feet, &body, &state, 60).is_none());
        let to = s.bot_stranded_step(bot, feet, &body, &state, 121).unwrap();
        assert!(to.y.abs() < 0.02 && flat(to - feet).length() >= body.width);
        assert!(feet.y - to.y <= body.drop);
        state.velocity = [0.0, -5.0, 0.0];
        assert!(s.bot_stranded_step(bot, feet, &body, &state, 121).is_none());
        state.velocity = [0.0; 3];
        state.jetting = true;
        assert!(s.bot_stranded_step(bot, feet, &body, &state, 121).is_none());
        state.jetting = false;
        state.grounded = true;
        assert!(s.bot_stranded_step(bot, feet, &body, &state, 121).is_none());
        state.grounded = false;
        s.bots.brains.get_mut(&bot).unwrap().set_goal(None);
        assert!(s.bot_stranded_step(bot, feet, &body, &state, 121).is_none());
    }

    #[test]
    fn an_empty_airborne_route_is_reconsidered_after_landing_without_a_new_goal() {
        let sim = crate::simulation::Simulation::new(
            bri_world::World::new("Landing".into(), "fixture".into(), vec![[1.0; 4]]),
            crate::testing::definitions(),
            vec![
                rapier3d::prelude::ColliderBuilder::cuboid(30.0, 0.5, 30.0)
                    .translation(Vec3::new(0.0, -0.5, 0.0)),
            ],
        )
        .unwrap();
        let mut s = Session::new(sim);
        let air = Vec3::Y * 20.0;
        let bot = s.join("Displaced".into(), air, true).unwrap();
        let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, bot, 0);
        let goal = Goal::Objective(Vec3::X * 12.0);
        brain.set_goal(Some(goal));
        s.bots.brains.insert(bot, brain);
        let body = Body::of(s.peers[&bot].player.tuning(), 1.0);
        let mut state = s.peers[&bot].player.state().clone();
        assert!(
            s.bot_path(bot, air, &body, Default::default(), None, &state, 1)
                .is_none()
        );
        assert!(
            s.bots.brains[&bot].settled,
            "there was no start node in the air"
        );
        state.grounded = true;
        state.feet = [0.0; 3];
        let next = s.bot_path(bot, Vec3::ZERO, &body, Default::default(), None, &state, 2);
        let brain = &s.bots.brains[&bot];
        assert_eq!(
            brain.goal,
            Some(goal),
            "ordinary displacement does not abandon the objective"
        );
        assert!(
            next.is_some() || brain.search.is_some(),
            "landing makes the same objective approachable again"
        );
        assert!(!brain.settled);
    }

    #[test]
    fn a_partial_idle_drive_is_finished_instead_of_becoming_an_endless_pursuit() {
        let sim = crate::simulation::Simulation::new(
            bri_world::World::new("Idle drive".into(), "fixture".into(), vec![[1.0; 4]]),
            crate::testing::definitions(),
            vec![],
        )
        .unwrap();
        let mut s = Session::new(sim);
        let bot = s.join("Idler".into(), Vec3::Y * 3.0, true).unwrap();
        let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, bot, 0);
        brain.set_goal(Some(Goal::Wander(Vec3::X * 12.0)));
        brain.plan.push(Waypoint::walk(Vec3::X * 0.1));
        brain.partial_route = Some(PartialRoute::Exhausted);
        brain.segment_anchor = Vec3::NEG_X * 10.0;
        s.bots.brains.insert(bot, brain);
        let mut body = Body::of(s.peers[&bot].player.tuning(), 1.0);
        body.conservative = true;
        let state = s.peers[&bot].player.state().clone();
        s.bot_path(bot, Vec3::ZERO, &body, Default::default(), None, &state, 1);
        let brain = &s.bots.brains[&bot];
        assert!(
            brain.settled && brain.goal.is_none(),
            "an incidental stroll can end short; meaningful pursuit/transport is tested separately"
        );
    }

    #[test]
    fn a_partial_drive_segment_is_not_arrival_or_a_reason_to_explore_elsewhere() {
        for (conservative, extent) in [
            (false, PartialRoute::Limited),
            (false, PartialRoute::Exhausted),
            (true, PartialRoute::Limited),
            (true, PartialRoute::Exhausted),
        ] {
            let sim = crate::simulation::Simulation::new(
                bri_world::World::new("Segments".into(), "fixture".into(), vec![[1.0; 4]]),
                crate::testing::definitions(),
                vec![],
            )
            .unwrap();
            let mut session = Session::new(sim);
            let bot = session
                .join("Searcher".into(), Vec3::Y * 3.0, true)
                .unwrap();
            let feet = Vec3::ZERO;
            let mut brain = Brain::new(None, BotKind::default(), feet, bot, 0);
            let goal = Goal::Search(Vec3::X * 100.0);
            brain.goal = Some(goal);
            brain.plan = vec![Waypoint::walk(Vec3::X * 0.1)];
            brain.partial_route = Some(extent);
            brain.segment_anchor = Vec3::NEG_X * 10.0;
            session.bots.brains.insert(bot, brain);
            let mut body = Body::of(session.peers[&bot].player.tuning(), 1.0);
            body.conservative = conservative;
            let state = session.peers[&bot].player.state().clone();
            session.bot_path(bot, feet, &body, Default::default(), None, &state, 1);
            let brain = &session.bots.brains[&bot];
            assert_eq!(brain.goal, Some(goal));
            assert_eq!(
                brain.settled,
                !conservative && extent == PartialRoute::Exhausted,
                "an exhausted pedestrian route can end short; a planning window cannot declare arrival"
            );
        }
    }

    #[test]
    fn boarding_and_dismounting_invalidate_routes_without_dropping_the_goal() {
        let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, 1, 0);
        let walker = Body::of(&crate::player::PlayerTuning::default(), 1.0);
        brain.navigate_as(&walker);
        let goal = Goal::Objective(Vec3::new(20.0, 8.0, -30.0));
        brain.set_goal(Some(goal));
        let mut jump = Waypoint::walk(Vec3::new(2.0, 3.0, 0.0));
        jump.jump = true;
        brain.plan.push(jump);
        brain.bridge = Some(jump);
        brain.search = Some(Search::new(Vec3::ZERO, goal.point(Vec3::ZERO), 72.0));
        brain.settled = true;
        brain.partial_route = Some(PartialRoute::Exhausted);
        brain.navigate_as(&walker);
        assert_eq!(brain.plan.len(), 1, "the unchanged body retains its work");
        let mut chassis = walker.clone();
        chassis.width = 7.0;
        chassis.conservative = true;
        chassis.jump = 0.2;
        brain.navigate_as(&chassis);
        assert_eq!(brain.goal, Some(goal));
        assert!(brain.plan.is_empty() && brain.bridge.is_none() && brain.search.is_none());
        assert!(!brain.settled && brain.partial_route.is_none());
        brain.plan.push(Waypoint::walk(Vec3::X * 10.0));
        brain.drive_departure = Some(Vec3::X * 3.0);
        brain.navigate_as(&walker);
        assert_eq!(brain.goal, Some(goal));
        assert!(brain.plan.is_empty() && brain.drive_departure.is_none());
    }

    #[test]
    fn a_bot_that_died_on_its_way_home_starts_its_new_attempt_clean() {
        let sim = crate::simulation::Simulation::new(
            bri_world::World::new("Home death".into(), "fixture".into(), vec![[1.0; 4]]),
            crate::testing::definitions(),
            vec![],
        )
        .unwrap();
        let mut s = Session::new(sim);
        let bot = s.join("Walker".into(), Vec3::ZERO, true).unwrap();
        let mut brain = Brain::new(None, BotKind::default(), Vec3::ZERO, bot, 0);
        brain.set_goal(Some(Goal::Home));
        // Pinned on the walk home: every window closes with no progress.
        for tick in 0..360 {
            brain.progress.stalled(Vec3::ZERO, 6.0, 120.0, tick);
        }
        assert!(
            brain.progress.stalls() > 0,
            "the walk home stalled before the death"
        );
        s.bots.brains.insert(bot, brain);
        // It died on that walk. Its wait is not up yet, so the step
        // only wipes the old life's state -- no respawn machinery.
        let peer = s.peers.get_mut(&bot).unwrap();
        peer.combat.alive = false;
        peer.combat.respawn_tick = 1000;
        s.step_dead_bot(bot, 0).unwrap();
        let brain = s.bots.brains.get(&bot).unwrap();
        assert_eq!(brain.goal, None);
        assert_eq!(
            brain.progress.stalls(),
            0,
            "a new life knows nothing of the old one"
        );
        assert!(brain.bridge.is_none());
    }
}
