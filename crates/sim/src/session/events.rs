//! Wrench events: the vanilla input/output system executed by `bri-events`.
//!
//! The session installs every named or evented brick as an event program,
//! fires inputs from gameplay (activation, touch, projectile hits, respawns)
//! and applies the engine's intents to bricks, players, clients and
//! minigames under the host's permission rules.
use super::*;
use bri_events::{
    self as ev, Apply, BrickOp, Class, ClientOp, Dispatch, Entity, EventWorld, Id, Intent,
    MessageKind, MiniGameOp, PlayerOp, Slot, Trigger,
};
use bri_minigames as mg;
use bri_weapons::ActorId;

/// Print IDs `printCountUp` and friends display (Letters, digits 0-9).
const DIGIT_PRINTS: &str = "print/print_letters_default/";
/// The only player datablock; `changeDatablock` accepts it as a no-op.
const TICKS_PER_SECOND: u64 = 120;

pub(super) fn id(index: u64) -> Id {
    Id {
        index,
        generation: 1,
    }
}
pub(super) fn entity(class: Class, index: u64) -> Entity {
    Entity {
        class,
        id: id(index),
    }
}

impl Session {
    /// `owner`'s body as an event target: its generation is the body
    /// ([`super::combat::Combat::body`]), so what a delayed row scheduled on
    /// one body never reaches the next. A Client target outlives deaths.
    pub(in crate::session) fn player_entity(&self, owner: OwnerId) -> Entity {
        Entity {
            class: Class::Player,
            id: Id {
                index: owner,
                generation: self.peers.get(&owner).map_or(1, |p| p.combat.body),
            },
        }
    }
}

type ObjectiveInputKey = (BrickId, OwnerId, String, Option<u64>);
type ObjectiveInputObservation = (u64, u64);

#[derive(Default)]
pub(super) struct Events {
    pub(super) rules: super::rules::RuleState,
    pub(super) world: Option<EventWorld>,
    /// The host's own catalog, before Add-Ons' inputs are added.
    base: Option<ev::Catalog>,
    bindings: ev::Bindings,
    sounds: BTreeSet<String>,
    pub(in crate::session) installed: BTreeSet<BrickId>,
    /// Grounded objective/reaction sources, indexed by creator during install.
    pub(in crate::session) objective_sources: BTreeMap<OwnerId, BTreeSet<BrickId>>,
    pub(in crate::session) objective_deaths: BTreeMap<OwnerId, BTreeSet<BrickId>>,
    pub(in crate::session) objective_reactions: BTreeMap<OwnerId, BTreeSet<BrickId>>,
    /// Actual admitted physical bot inputs, bounded diagnostics/lifecycle data.
    pub(in crate::session) objective_inputs: BTreeMap<ObjectiveInputKey, ObjectiveInputObservation>,
    scanned: bool,
    origin: u64,
    /// Projectile outputs of zero-delay `onProjectileHit` rows, applied by the
    /// weapon runtime at the moment of contact.
    pub(super) projectile_responses: BTreeMap<BrickId, bri_weapons::ContactResponse>,
    /// Contact normal for each admitted activation, retained only while that
    /// existing scheduler origin has jobs. A later hit cannot replace it.
    projectile_activations: BTreeMap<u64, ProjectileActivation>,
    /// Bricks killed with `fakeKillBrick` and the tick they come back.
    pub(super) respawns: BTreeMap<BrickId, u64>,
    pub(super) restore_pending: BTreeSet<BrickId>,
    respawn_cursor: Option<BrickId>,
    restore_budget: Option<(u64, usize, u64)>,
    /// Projectiles events spawned, by the owner of the brick whose quota
    /// they count against (`QuotaObject`), newest last.
    pub(super) spawned: BTreeMap<OwnerId, VecDeque<u64>>,
    /// Items events dropped, likewise, for the item quota.
    pub(super) dropped: BTreeMap<OwnerId, VecDeque<u64>>,
    pub(super) diagnostics: VecDeque<String>,
    /// What the last tick's event phase ran.
    last_work: EventWork,
    slow: SlowEventTicks,
    /// Projectiles events spawned this host tick, and the tick.
    spawned_tick: (u64, usize),
    /// Explosions and projectiles refused for being over the per-tick limits
    /// since the host last asked.
    pub(super) over_limit: u64,
    /// Whether the event phase is running rows now, and the inputs Add-On
    /// rules fired from inside one (an output that drops a flag fires
    /// `onFlagDropped`): they run once the phase is done
    /// (`fire_package_input`).
    pub(super) advancing: bool,
    deferred: Vec<(BrickId, String, Option<OwnerId>, InputExtra)>,
    /// Add-On inputs that follow one of the engine's (`follows`), asked
    /// about when a player sets that one off.
    pub(super) follows: Vec<super::packages::Follower>,
}
/// Targets only some inputs have, for `fire_input_with`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct InputExtra {
    pub(super) object: Option<u64>,
    /// Capture the lifecycle body now, not when a deferred input is delivered.
    /// Another event may already have respawned that bot by then.
    pub(super) bot: Option<Entity>,
    pub(super) projectile: Option<ProjectileActivation>,
    /// The mini-game the input is about (`onMinigameRoundStart`).
    pub(super) game: Option<mg::GameId>,
    /// Whoever killed the player it is about (`onMinigameDeath`).
    pub(super) killer: Option<OwnerId>,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct ProjectileActivation {
    pub(super) projectile: u64,
    pub(super) normal: Vec3,
}
/// Most inputs rules may fire from inside one event phase.
const MAX_DEFERRED_INPUTS: usize = 256;

/// Event work per host tick, in the engine's cost units (a row plus each job
/// it expands into): everyone's rows together, and any one owner's, so an
/// administrator's zero-delay loop neither stalls the host nor starves
/// other builders' events. Rows over the budget wait, in order, for the
/// next tick. Counted, never timed, so the game plays the same on any
/// machine; sized so a release build spends about 8 ms and 4 ms of a 32 ms
/// tick at the measured cost per unit (`EVENT_UNIT_COST_NS`).
pub const EVENT_COST_PER_TICK: usize = 2 * EVENT_COST_PER_OWNER;
pub const EVENT_COST_PER_OWNER: usize = 4_000_000 / EVENT_UNIT_COST_NS;
/// Measured release cost of one unit on the event fuzzer's programs, in
/// nanoseconds, rounded up.
pub const EVENT_UNIT_COST_NS: usize = 1000;
/// An event phase longer than this is logged (`take_slow_event_ticks`). It
/// never changes which rows run.
pub const EVENT_WATCHDOG: std::time::Duration = std::time::Duration::from_millis(8);
/// The engine's limits with the host's per-tick budgets.
pub fn event_limits() -> ev::Limits {
    ev::Limits {
        cost_per_phase: EVENT_COST_PER_TICK,
        cost_per_scope: EVENT_COST_PER_OWNER,
        ..ev::Limits::default()
    }
}
/// Event work one host tick ran, counted by the engine. Tests check these
/// counts against the engine's limits instead of timing the tick, so they
/// hold however busy the machine is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventWork {
    /// Rows run.
    pub steps: usize,
    /// Rows expanded into jobs (relays and named targets).
    pub expanded: usize,
    /// Cost units every row spent, and the busiest owner's.
    pub cost: usize,
    pub busiest_owner_cost: usize,
    /// Rows waiting after the tick, and those already due.
    pub pending: usize,
    pub due_pending: usize,
    /// Brick programs installed before the phase ran: the bricks edited
    /// since the last one, or every brick with events on a session's first
    /// phase unless [`Session::prepare_events`] already did that.
    pub installed: usize,
    /// Wall time the phase took, for benchmarks and the watchdog only.
    pub elapsed_us: u64,
}
/// Event phases that ran past `EVENT_WATCHDOG` since the host last asked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SlowEventTicks {
    pub count: u64,
    /// The slowest one's work, with its wall time.
    pub worst: EventWork,
}
/// Projectiles events may spawn in one host tick, across every brick. Owner
/// quotas bound how many live at once; this bounds how fast a zero-delay
/// loop can make them. Explosions have their own per-tick limit,
/// `bri_weapons::MAX_EXPLOSIONS_PER_TICK`.
pub const MAX_EVENT_PROJECTILES_PER_TICK: usize = 8;

pub(super) fn note(queue: &mut VecDeque<String>, text: String) {
    if queue.len() == 64 {
        queue.pop_front();
    }
    queue.push_back(text);
}

/// The bodies `ChangeDatablock` may name: v20's selectable player types by
/// datablock name, then every named Add-On body by archetype id.
pub fn event_bodies(archetypes: &crate::archetype::Archetypes) -> Vec<String> {
    archetypes
        .choosable()
        .map(
            |(id, a)| match crate::player_types::PlayerType::from_archetype(id) {
                Some(t) => t.datablock_name().to_string(),
                None => a.id.clone(),
            },
        )
        .collect()
}

impl Session {
    /// Install the vanilla event catalog. Datablock parameters are bound to
    /// the content this session serves (tool catalog, weapon and vehicle
    /// packs) and follow later changes to it. `sounds` lists the sound IDs
    /// `playSound` may use.
    pub fn set_event_catalog(
        &mut self,
        catalog: ev::Catalog,
        sounds: impl IntoIterator<Item = String>,
    ) -> Result<()> {
        self.events.sounds = sounds.into_iter().collect();
        self.install_event_world(catalog)
    }
    /// Rebind datablocks after the server's content catalogs change.
    pub(super) fn refresh_event_bindings(&mut self) -> Result<()> {
        match self.events.base.clone() {
            Some(catalog) => self.install_event_world(catalog),
            None => Ok(()),
        }
    }
    fn install_event_world(&mut self, catalog: ev::Catalog) -> Result<()> {
        // Pending delayed events are dropped; this happens during setup.
        let tools = &self.tool_catalog;
        let mut datablocks = BTreeMap::new();
        datablocks.insert("ItemData".into(), tools.items.clone());
        datablocks.insert("FxLightData".into(), tools.lights.clone());
        datablocks.insert("ParticleEmitterData".into(), tools.emitters.clone());
        datablocks.insert("Music".into(), tools.sounds.clone());
        datablocks.insert("Vehicle".into(), tools.vehicles.clone());
        datablocks.insert(
            "ProjectileData".into(),
            self.weapons.pack.projectiles.keys().cloned().collect(),
        );
        // v20's player types by datablock name, as saves name them, then
        // every Add-On body a player may be by its id.
        datablocks.insert(
            "PlayerData".into(),
            event_bodies(&self.archetypes).into_iter().collect(),
        );
        datablocks.insert("Sound".into(), self.events.sounds.clone());
        let bindings = ev::Bindings {
            palette_len: self.simulation.state().palette.len(),
            datablocks,
        };
        let catalog = ev::rules::workshop_catalog(&catalog)?;
        let merged = catalog.extended(&self.package_brick_events())?;
        let follows = self.package_followers(&catalog);
        let world = EventWorld::new(merged, bindings.clone(), event_limits())?;
        self.events = Events {
            world: Some(world),
            base: Some(catalog),
            bindings,
            sounds: std::mem::take(&mut self.events.sounds),
            follows,
            rules: std::mem::take(&mut self.events.rules),
            ..Default::default()
        };
        Ok(())
    }
    pub fn event_catalog(&self) -> Option<&ev::Catalog> {
        self.events.world.as_ref().map(EventWorld::catalog)
    }
    /// Cancel every pending event job (delayed rows and chains in flight).
    pub(super) fn cancel_all_events(&mut self) {
        if let Some(world) = self.events.world.as_mut() {
            for brick in &self.events.installed {
                world.cancel_source(id(*brick), ev::CancelMode::All);
            }
        }
        self.events.projectile_activations.clear();
    }
    /// `ClearEventObjects`: remove the projectiles the owner's bricks spawned.
    pub(super) fn clear_event_projectiles(&mut self, owner: OwnerId) {
        for projectile in self.events.spawned.remove(&owner).unwrap_or_default() {
            self.weapons.remove_projectile(projectile);
        }
    }
    /// `GameConnection::ClearEventSchedules`: cancel the owner's pending events.
    pub(super) fn cancel_owner_events(&mut self, owner: OwnerId) {
        let bricks = &self.simulation.state().bricks;
        if let Some(world) = self.events.world.as_mut() {
            for brick in &self.events.installed {
                if bricks.get(brick).is_some_and(|b| b.owner == owner) {
                    world.cancel_source(id(*brick), ev::CancelMode::All);
                }
            }
        }
    }
    /// Event explosions and projectiles refused for being over the per-tick
    /// limits since the last call, for the host's log.
    pub fn take_event_overload(&mut self) -> u64 {
        std::mem::take(&mut self.events.over_limit)
    }
    pub fn take_event_diagnostics(&mut self) -> Vec<String> {
        self.events.diagnostics.drain(..).collect()
    }
    /// Reject rows the engine cannot run before they reach the world.
    pub(super) fn validate_event_rows(&self, rows: &[ev::Row]) -> Result<()> {
        let Some(world) = &self.events.world else {
            anyhow::bail!("Events are not available on this server");
        };
        // Colours are checked against the colorset as it is now: a load may
        // have grown it since the engine last looked.
        let palette_len = self.simulation.state().palette.len();
        let grown;
        let bindings = if self.events.bindings.palette_len == palette_len {
            &self.events.bindings
        } else {
            grown = ev::Bindings {
                palette_len,
                ..self.events.bindings.clone()
            };
            &grown
        };
        for (index, row) in rows.iter().enumerate() {
            world
                .catalog()
                .validate_row(row, bindings)
                .with_context(|| format!("Event line {}", index + 1))?;
        }
        Ok(())
    }
    /// `serverCmdAddEvent` takes a brick's lines one at a time: a line it
    /// cannot read is left out and the others still stand. Leaves out each
    /// row [`Self::validate_event_rows`] refuses and says why, by line.
    pub(super) fn drop_invalid_event_rows(&self, rows: &mut Vec<ev::Row>) -> Result<Vec<String>> {
        ensure!(
            self.events.world.is_some(),
            "Events are not available on this server"
        );
        let mut refused = Vec::new();
        let mut line = 0;
        rows.retain(|row| {
            line += 1;
            match self.validate_event_rows(std::slice::from_ref(row)) {
                Ok(()) => true,
                Err(error) => {
                    refused.push(format!(
                        "Event line {line} was left out: {}",
                        error.root_cause()
                    ));
                    false
                }
            }
        });
        Ok(refused)
    }
    /// The world's colorset is the one rows are checked against. Loading a
    /// save appends its colours (Demo Pong's black becomes colour 49 on
    /// Bedroom's 36), so when the colorset changes the engine takes the new
    /// size and every brick's rows are checked again: a row refused under
    /// the old colorset runs, and one past a smaller colorset stops.
    fn follow_palette(&mut self) {
        let palette_len = self.simulation.state().palette.len();
        if self.events.bindings.palette_len == palette_len {
            return;
        }
        let Some(world) = self.events.world.as_mut() else {
            return;
        };
        if let Err(error) = world.set_palette_len(palette_len) {
            note(
                &mut self.events.diagnostics,
                format!("Event colours: {error:#}"),
            );
            return;
        }
        self.events.bindings.palette_len = palette_len;
        self.events.scanned = false;
    }
    fn install_program(&mut self, brick_id: BrickId) {
        let Some(world) = self.events.world.as_mut() else {
            return;
        };
        if let Some(previous) = world.program(id(brick_id)) {
            for index in [
                &mut self.events.objective_sources,
                &mut self.events.objective_reactions,
                &mut self.events.objective_deaths,
            ] {
                if let Some(ids) = index.get_mut(&previous.owner_scope) {
                    ids.remove(&brick_id);
                    if ids.is_empty() {
                        index.remove(&previous.owner_scope);
                    }
                }
            }
        }
        let brick = self
            .simulation
            .state()
            .bricks
            .get(&brick_id)
            .filter(|b| !b.events.is_empty() || b.name.is_some());
        let Some(brick) = brick else {
            self.events
                .objective_inputs
                .retain(|(source, _, _, _), _| *source != brick_id);
            if self.events.installed.remove(&brick_id) {
                world.remove_brick(id(brick_id));
            }
            self.events.projectile_responses.remove(&brick_id);
            return;
        };
        set_projectile_response(
            &mut self.events.projectile_responses,
            brick_id,
            &brick.events,
        );
        // v20 `getPrintCount` starts from the digit the brick shows.
        let print_count = print_digit(brick.print.as_ref());
        // A row this server cannot run (for example one naming content it
        // does not have) is kept in the world but disabled in the engine.
        let rows = brick
            .events
            .iter()
            .map(
                |row| match world.catalog().validate_row(row, &self.events.bindings) {
                    Ok(_) => row.clone(),
                    Err(error) => {
                        note(
                            &mut self.events.diagnostics,
                            format!(
                                "Brick {brick_id} {} -> {}: {error:#}",
                                row.input, row.output
                            ),
                        );
                        ev::Row {
                            conditions: vec![],
                            preserved: Some(ev::PreservedRow {
                                original: format!("{} -> {}", row.input, row.output),
                                diagnostic: format!("{error:#}").chars().take(1000).collect(),
                            }),
                            enabled: false,
                            input: String::new(),
                            delay_ms: 0,
                            target: ev::Target::Slot(Slot::SelfBrick),
                            output: String::new(),
                            params: vec![],
                        }
                    }
                },
            )
            .collect();
        let program = ev::BrickProgram {
            id: id(brick_id),
            owner_scope: brick.owner,
            name: brick.name.as_deref().map(str::to_owned),
            rows,
            print_count,
            implicit_cancel_relays: false,
        };
        if world.program(id(brick_id)).is_none_or(|previous| {
            previous.rows != program.rows
                || previous.owner_scope != program.owner_scope
                || previous.name != program.name
        }) {
            self.events
                .objective_inputs
                .retain(|(source, _, _, _), _| *source != brick_id);
        }
        let has_objectives = program.rows.iter().any(|r| {
            r.enabled
                && matches!(
                    r.input.as_str(),
                    "onActivate" | "onBotTouch" | "onRegionEnter" | "onObjectEnter"
                )
        });
        let has_deaths = program
            .rows
            .iter()
            .any(|r| r.enabled && r.input == "onRulePlayerDied");
        let reaction_rows: Vec<_> = program
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.enabled
                    && matches!(
                        r.input.as_str(),
                        "onRuleScoreChanged" | "onRuleTimer" | "onRuleRoundEnd"
                    )
            })
            .map(|(i, _)| i as u16)
            .collect();
        match world.install_brick(program) {
            Ok(()) => {
                self.events.installed.insert(brick_id);
                let has_reactions = reaction_rows.into_iter().any(|row| {
                    !matches!(
                        world.row_intent(id(brick_id), row),
                        Some(Intent::Brick(BrickOp::PlaySound(_)))
                            | Some(Intent::Rule(ev::rules::RuleOp::Explain))
                    )
                });
                if has_reactions {
                    self.events
                        .objective_reactions
                        .entry(brick.owner)
                        .or_default()
                        .insert(brick_id);
                }
                if has_deaths {
                    self.events
                        .objective_deaths
                        .entry(brick.owner)
                        .or_default()
                        .insert(brick_id);
                }
                if has_objectives {
                    self.events
                        .objective_sources
                        .entry(brick.owner)
                        .or_default()
                        .insert(brick_id);
                }
            }
            Err(error) => {
                if self.events.installed.remove(&brick_id) {
                    world.remove_brick(id(brick_id));
                }
                note(
                    &mut self.events.diagnostics,
                    format!("Brick {brick_id} events disabled: {error:#}"),
                );
            }
        }
    }
    /// Keep engine programs in step with changed bricks.
    /// Install every brick's event program now; returns how many bricks
    /// were looked at. A session owes this whole-world scan to its first
    /// event phase (and again after the colorset changes size). A host runs
    /// it before it starts serving, or on the map loader's thread, so a big
    /// world with events does not stall the first tick that also answers
    /// joins.
    pub fn prepare_events(&mut self) -> usize {
        self.sync_event_programs(&BTreeSet::new())
    }
    /// Install the programs of `changed` bricks, or of every brick when the
    /// world has not been scanned yet; returns how many bricks were looked at.
    pub(in crate::session) fn sync_event_programs(&mut self, changed: &BTreeSet<BrickId>) -> usize {
        if self.events.world.is_none() {
            return 0;
        }
        self.follow_palette();
        let ids: Vec<BrickId> = if self.events.scanned {
            changed.iter().copied().collect()
        } else {
            self.events.scanned = true;
            self.simulation.state().bricks.keys().copied().collect()
        };
        let count = ids.len();
        for brick in ids {
            self.install_program(brick);
        }
        count
    }
    /// Fire an input on a brick. `player` supplies the Player/Bot, Client
    /// and MiniGame targets the input exposes.
    pub(super) fn fire_input(&mut self, brick: BrickId, input: &str, player: Option<OwnerId>) {
        self.fire_input_with(brick, input, player, InputExtra::default());
    }
    /// `fire_input` with the targets only some inputs have: the mini-game
    /// it is about, when no player gives one, and a killer.
    pub(super) fn fire_input_with(
        &mut self,
        brick: BrickId,
        input: &str,
        player: Option<OwnerId>,
        extra: InputExtra,
    ) {
        // Bricks edited since the last event phase run their new program.
        self.follow_palette();
        if self.dirty.unread_by_events(&brick) || !self.events.scanned {
            self.install_program(brick);
        }
        if !self.events.installed.contains(&brick) {
            return;
        }
        if self.schedules_exceeded(brick, input, player) {
            return;
        }
        self.events.origin += 1;
        let Some(trigger) = self.input_context(brick, input, player, extra, self.events.origin)
        else {
            return;
        };
        let observed_actor = if input == "onRulePlayerDied" {
            player
        } else {
            player.filter(|o| self.is_bot(*o))
        };
        let observed_origin = trigger.origin;
        let world = self.events.world.as_mut().unwrap();
        let admitted = world.trigger(trigger);
        if admitted.as_ref().is_ok_and(|count| *count > 0)
            && let Some(contact) = extra.projectile
        {
            self.events
                .projectile_activations
                .insert(observed_origin, contact);
        }
        if admitted.as_ref().is_ok_and(|count| *count > 0)
            && matches!(
                input,
                "onActivate"
                    | "onRegionEnter"
                    | "onBotTouch"
                    | "onObjectEnter"
                    | "onRulePlayerDied"
            )
            && let Some(bot) = observed_actor
        {
            if self.events.objective_inputs.len() >= 1024
                && let Some(old) = self
                    .events
                    .objective_inputs
                    .iter()
                    .min_by_key(|(key, value)| (value.1, *key))
                    .map(|(key, _)| key.clone())
            {
                self.events.objective_inputs.remove(&old);
            }
            self.events.objective_inputs.insert(
                (brick, bot, input.into(), extra.object),
                (observed_origin, self.simulation.state().tick),
            );
        }
        if let Err(error) = admitted {
            note(
                &mut self.events.diagnostics,
                format!("Brick {brick} {input}: {error:#}"),
            );
        }
        if let Some(owner) = player.filter(|o| !self.is_bot(*o)) {
            self.follow_input(brick, input, owner);
        }
    }
    /// Canonical read-only input context shared by actual dispatch and grounded
    /// observation. Building a context never schedules or executes an input.
    pub(in crate::session) fn input_context(
        &self,
        brick: BrickId,
        input: &str,
        player: Option<OwnerId>,
        extra: InputExtra,
        origin: u64,
    ) -> Option<Trigger> {
        let definition = self
            .events
            .world
            .as_ref()
            .and_then(|w| w.catalog().input(input))?;
        let slots: BTreeSet<Slot> = definition
            .targets
            .iter()
            .filter_map(|(slot, _)| Slot::parse(slot))
            .collect();
        let mut trigger = Trigger::new(id(brick), input, origin);
        if let Some(bot) = player.filter(|o| self.is_bot(*o) && self.peers.contains_key(o)) {
            // Physical actors use the same Player/MiniGame authoring universe.
            // Classic Bot/Driver remain, and the captured real account owns
            // quotas. An NPC has no GameConnection/Client target. This
            // deliberately replaces v20's absent Player/MiniGame bot slots.
            if slots.contains(&Slot::Bot) {
                trigger.targets.insert(Slot::Bot, self.player_entity(bot));
            }
            let driver = self
                .riding
                .riders_of(bot)
                .into_iter()
                .find_map(|(rider, seat)| (seat == 0).then_some(rider));
            if let Some(driver) = driver.filter(|_| slots.contains(&Slot::Driver)) {
                trigger
                    .targets
                    .insert(Slot::Driver, self.player_entity(driver));
            }
            let player = |o: &OwnerId| self.peers.contains_key(o) && !self.is_bot(*o);
            let client = self
                .bots
                .spawn_brick(bot)
                .and_then(|b| self.simulation.state().bricks.get(&b))
                .map(|b| b.owner)
                .filter(player)
                .or(driver.filter(player))
                // A rules bot (a team filled by the game) acts for the
                // game's creator, whose rules it plays.
                .or_else(|| {
                    self.game_of(bot)
                        .and_then(|g| self.minigames.game(g).ok())
                        .map(|g| g.owner.0)
                        .filter(player)
                })
                .or_else(|| {
                    self.lan_host
                        .then(|| self.peers.keys().copied().find(player))
                        .flatten()
                });
            let client = client?;
            trigger.client = Some(entity(Class::Client, client));
            // Reuse authoritative MiniGame selection, but never fabricate an
            // NPC Client. Captured quota client above remains a real account.
            let physical_slots = slots
                .iter()
                .copied()
                .filter(|s| *s != Slot::Client)
                .collect();
            self.player_targets(brick, &physical_slots, bot, &mut trigger);
        } else if let Some(owner) = player.filter(|o| self.peers.contains_key(o)) {
            self.player_targets(brick, &slots, owner, &mut trigger);
        }
        self.owner_targets(brick, &slots, &mut trigger.targets);
        if let Some(owner) =
            player.filter(|o| self.peers.contains_key(o) && slots.contains(&Slot::Instigator))
        {
            trigger
                .targets
                .insert(Slot::Instigator, self.player_entity(owner));
        }
        if let Some(object) = extra.object {
            trigger
                .targets
                .insert(Slot::Object, entity(Class::Vehicle, object));
        }
        if slots.contains(&Slot::Projectile)
            && let Some(contact) = extra.projectile
        {
            trigger.targets.insert(
                Slot::Projectile,
                entity(Class::Projectile, contact.projectile),
            );
        }
        if let Some(game) = extra.game.filter(|_| slots.contains(&Slot::MiniGame)) {
            trigger
                .targets
                .entry(Slot::MiniGame)
                .or_insert(entity(Class::MiniGame, game.0));
        }
        if input == "onRulePlayerDied" {
            trigger.targets.remove(&Slot::Instigator);
        }
        if let Some(killer) = extra.killer.filter(|k| self.peers.contains_key(k)) {
            if slots.contains(&Slot::Instigator) {
                trigger
                    .targets
                    .insert(Slot::Instigator, self.player_entity(killer));
            }
            if slots.contains(&Slot::KillerPlayer) && self.is_alive(killer) {
                trigger
                    .targets
                    .insert(Slot::KillerPlayer, self.player_entity(killer));
            }
            if slots.contains(&Slot::KillerClient) && !self.is_bot(killer) {
                trigger
                    .targets
                    .insert(Slot::KillerClient, entity(Class::Client, killer));
            }
        }
        if let Some(bot) = extra.bot.filter(|_| slots.contains(&Slot::Bot)) {
            trigger.targets.insert(Slot::Bot, bot);
        }
        Some(trigger)
    }
    /// The targets an input set off by `owner` offers: their player and
    /// client, and the minigame v20 picks for the brick and them.
    pub(in crate::session) fn player_targets(
        &self,
        brick: BrickId,
        slots: &BTreeSet<Slot>,
        owner: OwnerId,
        trigger: &mut Trigger,
    ) {
        if slots.contains(&Slot::Player) {
            trigger
                .targets
                .insert(Slot::Player, self.player_entity(owner));
        }
        if slots.contains(&Slot::Client) {
            trigger
                .targets
                .insert(Slot::Client, entity(Class::Client, owner));
            trigger.client = Some(entity(Class::Client, owner));
        }
        let brick_owner = self.simulation.state().bricks.get(&brick).map(|b| b.owner);
        // v20 onActivate and the other inputs: on single-player and LAN
        // servers ($Server::LAN) the MiniGame target is the activator's
        // game; elsewhere only a game the brick shares with them.
        let client_game = self.game_of(owner);
        let game = ev::semantics::minigame_target(
            self.lan_host,
            brick_owner
                .and_then(|o| self.resource_game(self.brick_group_owner_for(o, client_game)))
                .map(|g| entity(Class::MiniGame, g.0)),
            client_game.map(|g| entity(Class::MiniGame, g.0)),
        );
        if let Some(game) = game.filter(|_| slots.contains(&Slot::MiniGame)) {
            trigger.targets.insert(Slot::MiniGame, game);
        }
    }
    /// The brick owner's player and client, for inputs that offer them
    /// (Slayer's `onTeamCheckTrue`), while the owner is on the server.
    pub(in crate::session) fn owner_targets(
        &self,
        brick: BrickId,
        slots: &BTreeSet<Slot>,
        targets: &mut BTreeMap<Slot, ev::Entity>,
    ) {
        let owner = self
            .simulation
            .state()
            .bricks
            .get(&brick)
            .map(|b| b.owner)
            .filter(|o| self.peers.contains_key(o) && !self.is_bot(*o));
        if let Some(owner) = owner {
            if slots.contains(&Slot::OwnerPlayer) {
                targets.insert(Slot::OwnerPlayer, self.player_entity(owner));
            }
            if slots.contains(&Slot::OwnerClient) {
                targets.insert(Slot::OwnerClient, entity(Class::Client, owner));
            }
        }
    }
    /// Inputs gameplay fires during `tick` (touches, projectile hits) start
    /// their delays at that tick, like v20's `schedule` from `getSimTime`.
    pub(super) fn start_event_tick(&mut self, tick: u64) -> Result<()> {
        match self.events.world.as_mut() {
            Some(world) => world.set_clock(ev::convert::world_tick_to_us(tick)?),
            None => Ok(()),
        }
    }
    /// One event phase per tick, after gameplay has fired this tick's inputs.
    pub(super) fn step_events(&mut self, changed: &BTreeSet<BrickId>) -> Result<()> {
        let installed = self.sync_event_programs(changed);
        let tick = self.simulation.state().tick;
        // Bound scanning as well as mutation; future or held deadlines must
        // not turn each tick into a scan of every knocked-out brick.
        use std::ops::Bound::{Excluded, Included, Unbounded};
        let after = self.events.respawn_cursor;
        let candidates: Vec<_> = self
            .events
            .respawns
            .range((after.map_or(Unbounded, Excluded), Unbounded))
            .chain(
                self.events
                    .respawns
                    .range((Unbounded, after.map_or(Excluded(0), Included))),
            )
            .take(512)
            .map(|(&id, &at)| (id, at))
            .collect();
        if let Some((id, _)) = candidates.last() {
            self.events.respawn_cursor = Some(*id);
        }
        let mut due: Vec<_> = self
            .events
            .restore_pending
            .iter()
            .take(128)
            .copied()
            .collect();
        for (id, at) in candidates {
            if due.len() >= 128 {
                break;
            }
            if !self.events.restore_pending.contains(&id)
                && self.simulation.section_due(id).unwrap_or(at) <= tick
            {
                due.push(id);
            }
        }
        // The clock can make geometry due while a body occupies its former
        // hole. Keep that original and all its parts intact until clear.
        // Occupancy holds stay on the round-robin deadline queue, not at the
        // front of restore_pending where they could starve unrelated work.
        due.retain(|id| {
            if self.simulation.damage_restore_occupied(*id) {
                self.events.restore_pending.remove(id);
                self.events.respawns.entry(*id).or_insert(tick);
                false
            } else {
                true
            }
        });
        for brick in &due {
            self.events.respawns.remove(brick);
        }
        self.respawn_bricks(&due)?;
        self.step_damage_support()?;
        let Some(mut world) = self.events.world.take() else {
            return Ok(());
        };
        let started = std::time::Instant::now();
        self.events.advancing = true;
        let report = ev::convert::world_tick_to_us(tick)
            .and_then(|now| world.advance(now, &mut EventHost { session: self }));
        self.events.advancing = false;
        let elapsed = started.elapsed();
        let result = report.map(|report| {
            self.events.last_work = EventWork {
                steps: report.steps,
                expanded: report.expanded,
                cost: report.cost,
                busiest_owner_cost: report.scopes.values().map(|s| s.cost).max().unwrap_or(0),
                pending: report.pending,
                due_pending: report.due_pending,
                installed,
                elapsed_us: elapsed.as_micros() as u64,
            };
            if elapsed > EVENT_WATCHDOG {
                let slow = &mut self.events.slow;
                slow.count += 1;
                if slow.worst.elapsed_us < self.events.last_work.elapsed_us {
                    slow.worst = self.events.last_work.clone();
                }
            }
            // Toggled rows are part of the brick's saved state.
            for program in &report.changed_programs {
                if let Some(rows) = world.program(*program).map(|p| p.rows.clone()) {
                    let _ = self.simulation.mutate(program.index, |b| {
                        for (row, updated) in b.events.iter_mut().zip(rows) {
                            row.enabled = updated.enabled;
                        }
                    });
                    self.dirty.insert(program.index);
                    // The next projectile contact already sees the change.
                    if let Some(brick) = self.simulation.state().bricks.get(&program.index) {
                        set_projectile_response(
                            &mut self.events.projectile_responses,
                            program.index,
                            &brick.events,
                        );
                    }
                }
            }
            for text in report.diagnostics {
                note(&mut self.events.diagnostics, text);
            }
            // A zero-delay loop spends the tick's event budget; the rest
            // waits its turn on later ticks rather than stalling the host.
            // Owners stopped at their share are noted by the runtime.
            if report.global_budget_limited || report.origins.values().any(|o| o.budget_limited) {
                note(
                    &mut self.events.diagnostics,
                    format!(
                        "tick budget reached ({} rows run); {} due rows wait for later ticks",
                        report.steps, report.due_pending
                    ),
                );
            }
        });
        self.events
            .projectile_activations
            .retain(|origin, _| world.pending_origin(*origin));
        self.events.world = Some(world);
        for (brick, input, player, extra) in std::mem::take(&mut self.events.deferred) {
            self.fire_input_with(brick, &input, player, extra);
        }
        result
    }
    /// Bring back every knocked-out brick of the builders whose bricks are
    /// `game`'s (an Add-On's reset: Slayer's `resetBricks`).
    pub(super) fn revive_game_bricks(&mut self, game: bri_minigames::GameId) -> Result<()> {
        let owners = self.minigames.brick_owners(game);
        let due: Vec<BrickId> = self
            .events
            .respawns
            .keys()
            .copied()
            .filter(|id| {
                self.simulation
                    .state()
                    .bricks
                    .get(id)
                    .is_some_and(|b| owners.contains(&bri_minigames::AccountId(b.owner)))
            })
            .collect();
        for brick in &due {
            self.events.respawns.remove(brick);
        }
        self.respawn_bricks(&due)
    }
    /// Bring knocked-out bricks back, all at once: a rocket's worth of
    /// bricks costs one collision refresh, not one per brick. Each then
    /// fires `onRespawn` in order.
    pub(super) fn respawn_bricks(&mut self, bricks: &[BrickId]) -> Result<()> {
        if bricks.is_empty() {
            return Ok(());
        }
        let tick = self.simulation.state().tick;
        let budget = self.events.restore_budget.get_or_insert((
            tick,
            2049,
            super::destruction::MUTATION_BYTES_PER_TICK,
        ));
        if budget.0 != tick {
            *budget = (tick, 2049, super::destruction::MUTATION_BYTES_PER_TICK);
        }
        let mut ready = Vec::new();
        for &id in bricks {
            let Some(brick) = self.simulation.state().bricks.get(&id) else {
                self.events.restore_pending.remove(&id);
                continue;
            };
            let cost = 1 + self.simulation.damage_family_part_count(id);
            let bytes = brick
                .stored_bound()
                .min(super::destruction::MUTATION_BYTES_PER_TICK);
            if cost <= budget.1 && bytes <= budget.2 {
                budget.1 -= cost;
                budget.2 -= bytes;
                ready.push(id);
                self.events.restore_pending.remove(&id);
            } else {
                self.events.restore_pending.insert(id);
                self.events.respawns.entry(id).or_insert(tick);
            }
        }
        let bricks = ready.as_slice();
        let families: BTreeSet<_> = bricks
            .iter()
            .copied()
            .filter(|id| self.simulation.damage_flags(*id).is_some())
            .collect();
        self.simulation.restore_damage_families(bricks)?;
        let bricks: Vec<_> = bricks
            .iter()
            .copied()
            .filter(|id| self.simulation.state().bricks.contains_key(id))
            .collect();
        self.simulation.damage_transaction(|sim| {
            sim.mutate_many(
                &bricks
                    .iter()
                    .copied()
                    .filter(|id| !families.contains(id))
                    .collect::<Vec<_>>(),
                |b| {
                    // Family restoration already restored its saved flags. Ordinary
                    // fake kills retain the existing all-on respawn contract.
                    if !b.visible && !b.raycast && !b.colliding {
                        b.visible = true;
                        b.raycast = true;
                        b.colliding = true;
                        b.damage_hidden = false;
                        b.damage_section = None;
                        b.damage_attachment = None;
                    }
                },
            )
        })?;
        self.sync_damage_lifecycle();
        for &brick in &bricks {
            self.dirty.insert(brick);
            self.fire_input(brick, "onRespawn", None);
        }
        Ok(())
    }
    /// An Add-On's input its rules fired: now, or once the event phase is
    /// done when an output of theirs fired it from inside one.
    pub(super) fn fire_package_input(
        &mut self,
        brick: BrickId,
        input: &str,
        player: Option<OwnerId>,
        extra: InputExtra,
    ) {
        if !self.events.advancing {
            self.fire_input_with(brick, input, player, extra);
        } else if self.events.deferred.len() < MAX_DEFERRED_INPUTS {
            self.events
                .deferred
                .push((brick, input.to_owned(), player, extra));
        } else {
            note(
                &mut self.events.diagnostics,
                format!("Brick {brick} {input}: too many inputs fired in one event phase"),
            );
        }
    }
    /// Fire a brick input from host tooling (admin commands, probes).
    pub fn fire_brick_input(&mut self, brick: BrickId, input: &str, player: Option<OwnerId>) {
        self.fire_input(brick, input, player);
    }
    /// What the last tick's event phase ran.
    pub fn last_event_work(&self) -> EventWork {
        self.events.last_work.clone()
    }
    /// Event phases that ran past `EVENT_WATCHDOG` since the last call, for
    /// the host's log. Informational: the budgets are counted, not timed.
    pub fn take_slow_event_ticks(&mut self) -> Option<SlowEventTicks> {
        let slow = std::mem::take(&mut self.events.slow);
        (slow.count > 0).then_some(slow)
    }
    /// The engine's per-tick event work limits, once a catalog is set.
    pub fn event_limits(&self) -> Option<ev::Limits> {
        self.events.world.as_ref().map(EventWorld::limits)
    }
    /// Event rows waiting in the engine (delayed and chained events).
    pub fn pending_events(&self) -> usize {
        self.events.world.as_ref().map_or(0, EventWorld::pending)
    }
    /// Explosions and heavy hits knock small bricks out under v20's brick
    /// damage rules (`fxDTSBrick::onBlownUp`). They come back after the
    /// minigame's brick respawn time.
    pub(super) fn blow_up_bricks(
        &mut self,
        source: OwnerId,
        target: Option<BrickId>,
        position: Vec3,
        impact: &bri_weapons::BrickImpact,
    ) -> Result<()> {
        self.queue_blast(source, target, position, impact);
        Ok(())
    }
    /// Of `bricks`, in order, those `source` may knock out with a hit that
    /// breaks bricks up to `max_volume`, each with its volume (studs x
    /// studs x plates): standing, not a baseplate or indestructible, and
    /// allowed by the minigame's brick damage or, outside minigames, the
    /// rocket's rules. A projectile's blast gives `max_floating_volume`
    /// and follows v20's `canExplode` (see [`Self::can_explode`]); without
    /// it only `max_volume` counts.
    pub(super) fn breakable_bricks(
        &self,
        source: OwnerId,
        bricks: &[BrickId],
        max_volume: f32,
        max_floating_volume: Option<f32>,
    ) -> Vec<(BrickId, f32)> {
        let mut out = Vec::new();
        let Some(scope) = self.damage_scope(source, Vec3::ZERO) else {
            return out;
        };
        for &brick in bricks {
            let Some(b) = self.simulation.state().bricks.get(&brick) else {
                continue;
            };
            let Ok(definition) = self.simulation.definitions.get(b) else {
                continue;
            };
            let mesh = &definition.mesh;
            let volume = (mesh.footprint_studs[0] * mesh.footprint_studs[1]) as f32
                * mesh.height_plates as f32;
            if self.fake_dead(brick)
                || !b.colliding
                || self.protected_foundation(brick)
                || definition.indestructible
                || !self.can_explode(brick, b, volume, max_volume, max_floating_volume)
            {
                continue;
            }
            if scope.allows(b) {
                out.push((brick, volume));
            }
        }
        out
    }
    /// `fxDTSBrick::canExplode(maxVolume, maxFloatingVolume)`
    /// (blocklandv20.exe 0x5381f0). The brick's volume, studs x studs x
    /// plates, counts a quarter (rounded down) when its paint's alpha is
    /// under 0.95. Within `max_volume` it breaks; beyond the larger of the
    /// two limits it never does; in between it breaks only when it is not
    /// held between a live brick below and a live brick above (0x534e80:
    /// a brick on the floor or with nothing on top counts as floating).
    pub(super) fn can_explode(
        &self,
        id: BrickId,
        brick: &bri_world::Brick,
        volume: f32,
        max_volume: f32,
        max_floating_volume: Option<f32>,
    ) -> bool {
        let Some(max_floating_volume) = max_floating_volume else {
            return volume <= max_volume;
        };
        let alpha = self
            .simulation
            .state()
            .palette
            .get(usize::from(brick.color))
            .map_or(1.0, |c| c[3]);
        let volume = if alpha < 0.95 {
            (volume * 0.25).floor()
        } else {
            volume
        };
        if volume <= max_volume {
            return true;
        }
        volume <= max_volume.max(max_floating_volume) && !self.held_above_and_below(id)
    }
    /// Whether a live (not knocked-out) brick joins `id` from below and
    /// another from above.
    fn held_above_and_below(&self, id: BrickId) -> bool {
        let Ok(joined) = self.simulation.connected_bricks(id) else {
            return false;
        };
        let own = self.simulation.index_bounds(id);
        let (top, bottom) = (own.min[1] + own.size[1], own.min[1]);
        let (mut below, mut above) = (false, false);
        for other in joined {
            if self.events.respawns.contains_key(&other) {
                continue;
            }
            let bounds = self.simulation.index_bounds(other);
            if bounds.min[1] >= top {
                above = true;
            } else if bounds.min[1] + bounds.size[1] <= bottom {
                below = true;
            }
        }
        below && above
    }
    /// Knock `kills` out together (one collision refresh) for the
    /// minigame's brick respawn time, then fire each one's `onBlownUp`.
    pub(super) fn knock_out_bricks(
        &mut self,
        source: OwnerId,
        kills: &[(BrickId, super::debris::BrickBlast)],
    ) -> Result<()> {
        self.queue_knockouts(source, kills);
        Ok(())
    }
    /// Bricks a player's touch (contact entry) reached this tick. Special
    /// bricks (checkpoints, teledoors) act first and may consume the touch.
    pub(super) fn fire_touches(&mut self, touches: Vec<(OwnerId, BrickId)>) {
        for (owner, brick) in touches {
            match self.special_touch(owner, brick) {
                Ok(true) => {}
                Ok(false) => self.fire_touch_events(owner, brick),
                Err(error) => note(
                    &mut self.events.diagnostics,
                    format!("Brick {brick} touch: {error:#}"),
                ),
            }
        }
    }
    pub(super) fn fire_touch_events(&mut self, owner: OwnerId, brick: BrickId) {
        // `fxDTSBrickData::onPlayerTouch` skips a player holding the admin
        // wand. Its two-second immunity after spawning
        // ($Game::OnTouchImmuneTime) is not applied: touches here fire once,
        // on contact, so a player spawned onto the brick would lose the
        // touch for good; `Armor::Damage`'s spawn protection still stops a
        // kill brick (see `player_op`).
        if self.holds_admin_tool(owner) {
            return;
        }
        let input = if self.is_bot(owner) {
            "onBotTouch"
        } else {
            "onPlayerTouch"
        };
        self.fire_input(brick, input, Some(owner));
    }
}

/// The first enabled zero-delay `onProjectileHit -> Projectile` row decides
/// what the weapon runtime does at the contact; without one the projectile
/// collides as usual (bounces, or explodes once armed).
fn set_projectile_response(
    responses: &mut BTreeMap<BrickId, bri_weapons::ContactResponse>,
    brick: BrickId,
    rows: &[ev::Row],
) {
    use bri_weapons::ContactResponse as R;
    let response = rows.iter().find_map(|row| {
        let immediate = row.enabled
            && row.preserved.is_none()
            && row.conditions.is_empty()
            && row.delay_ms == 0
            && row.input.eq_ignore_ascii_case("onProjectileHit")
            && row.target == ev::Target::Slot(Slot::Projectile);
        if !immediate {
            return None;
        }
        match (
            row.output.to_ascii_lowercase().as_str(),
            row.params.as_slice(),
        ) {
            ("explode", _) => Some(R::Explode),
            ("delete", _) => Some(R::Delete),
            ("bounce", [ev::Value::Float(f)]) => Some(R::Bounce(*f)),
            ("redirect", [ev::Value::Vector(v), ev::Value::Bool(n)]) => Some(R::Redirect {
                vector: *v,
                normalized: *n,
            }),
            _ => None,
        }
    });
    match response {
        Some(response) => responses.insert(brick, response),
        None => responses.remove(&brick),
    };
}

struct EventHost<'a> {
    session: &'a mut Session,
}

fn message(kind: MessageKind, text: String, seconds: u32) -> Notice {
    let seconds = seconds.clamp(1, 10) as f32;
    match kind {
        MessageKind::Chat => Notice::Chat(text),
        MessageKind::Center => Notice::Center { text, seconds },
        MessageKind::Bottom => Notice::Bottom {
            text,
            seconds,
            hide_bar: false,
        },
    }
}
fn direction_index(direction: ev::Direction) -> u8 {
    match direction {
        ev::Direction::Up => 0,
        ev::Direction::Down => 1,
        ev::Direction::North => 2,
        ev::Direction::East => 3,
        ev::Direction::South => 4,
        ev::Direction::West => 5,
    }
}
/// v20's `serverCmdAddEvent` raises every `fireRelay` row below 33 ms to
/// 33 ms, and its directional relays schedule their neighbour 33 ms out, so
/// a relay loop runs at most 30 hops a second. Players who are not
/// administrators keep that floor; administrators may relay faster.
pub(super) const MIN_RELAY_DELAY_MS: u32 = 33;
pub(super) fn clamp_relay_delays(rows: &mut [ev::Row]) {
    for row in rows {
        if row.output.to_ascii_lowercase().starts_with("firerelay") {
            row.delay_ms = row.delay_ms.max(MIN_RELAY_DELAY_MS);
        }
    }
}

impl EventHost<'_> {
    fn projectile_op(&mut self, d: &Dispatch, op: &ev::ProjectileOp) -> Result<Apply> {
        let Some(contact) = self
            .session
            .events
            .projectile_activations
            .get(&d.origin)
            .copied()
            .filter(|c| c.projectile == d.target.id.index)
        else {
            return Ok(Apply::Rejected(
                "missing original projectile contact".into(),
            ));
        };
        // The contact query already ran the zero-delay response. Work-budget
        // postponement must not reflect or delete that original twice.
        if d.delay_ms == 0 {
            return Ok(Apply::Applied);
        }
        use bri_weapons::ContactResponse as R;
        let response = match op {
            ev::ProjectileOp::Delete => R::Delete,
            ev::ProjectileOp::Explode => R::Explode,
            ev::ProjectileOp::Bounce(factor) => R::Bounce(*factor),
            ev::ProjectileOp::Redirect { vector, normalized } => R::Redirect {
                vector: *vector,
                normalized: *normalized,
            },
        };
        Ok(
            if self.session.weapons.respond_projectile(
                contact.projectile,
                contact.normal,
                response,
            )? {
                Apply::Applied
            } else {
                Apply::Rejected("original projectile has expired".into())
            },
        )
    }
    fn edit(&mut self, brick: BrickId, change: impl FnOnce(&mut Brick)) -> Result<()> {
        self.session.simulation.mutate(brick, change)?;
        self.session.dirty.insert(brick);
        Ok(())
    }
    /// Projectiles an event spawns belong to whoever set the event off,
    /// otherwise to the brick's owner.
    fn instigator(&self, d: &Dispatch) -> OwnerId {
        d.client
            .map(|c| c.id.index)
            .or_else(|| {
                self.session
                    .simulation
                    .state()
                    .bricks
                    .get(&d.source.index)
                    .map(|b| b.owner)
            })
            .unwrap_or(0)
    }
    fn spawn_projectile(
        &mut self,
        d: &Dispatch,
        projectile: &str,
        at: Vec3,
        velocity: Vec3,
        scale: f32,
    ) {
        // A chain event a bot fires carries no client and its brick may be
        // world-owned; then the actor performing it (the bot or player) is
        // the projectile's source, as in v20 - never nobody.
        let instigator = self.instigator(d);
        let source = ActorId(if instigator > 0 {
            instigator
        } else {
            d.target.id.index
        });
        let scale = scale.clamp(0.1, 10.0);
        let tick = self.session.simulation.state().tick;
        let spawned = &mut self.session.events.spawned_tick;
        if spawned.0 != tick {
            *spawned = (tick, 0);
        }
        if spawned.1 >= MAX_EVENT_PROJECTILES_PER_TICK {
            self.session.events.over_limit += 1;
            return;
        }
        spawned.1 += 1;
        match self
            .session
            .weapons
            .spawn(projectile, source, at, velocity, scale)
        {
            Ok(id) => {
                if let Some(owner) = self
                    .session
                    .simulation
                    .state()
                    .bricks
                    .get(&d.source.index)
                    .map(|b| b.owner)
                {
                    let spawned = self.session.events.spawned.entry(owner).or_default();
                    if spawned.len() == 256 {
                        spawned.pop_front();
                    }
                    spawned.push_back(id);
                }
            }
            Err(error) => note(
                &mut self.session.events.diagnostics,
                format!("Event projectile {projectile}: {error:#}"),
            ),
        }
    }
    /// `spawnExplosion`: explodes where it is made, as v20's `%p.explode()`.
    fn spawn_explosion(&mut self, d: &Dispatch, projectile: &str, at: Vec3, scale: f32) {
        // The actor performing the event is the explosion's source when no
        // client or brick owner stands behind it (see spawn_projectile).
        let instigator = self.instigator(d);
        let source = ActorId(if instigator > 0 {
            instigator
        } else {
            d.target.id.index
        });
        let scale = scale.clamp(0.1, 10.0);
        if let Err(error) = self
            .session
            .weapons
            .spawn_explosion(projectile, source, at, scale)
        {
            if self
                .session
                .weapons
                .pack
                .projectiles
                .contains_key(projectile)
            {
                self.session.events.over_limit += 1;
            } else {
                note(
                    &mut self.session.events.diagnostics,
                    format!("Event explosion {projectile}: {error:#}"),
                );
            }
        }
    }
    /// Owner of the brick whose event this is: its quota object.
    fn source_owner(&self, d: &Dispatch) -> Option<OwnerId> {
        let bricks = &self.session.simulation.state().bricks;
        bricks.get(&d.source.index).map(|b| b.owner)
    }
    fn quota_full(&self, d: &Dispatch, quota: Quota) -> bool {
        let Some(owner) = self.source_owner(d) else {
            return false;
        };
        let used = match quota {
            Quota::Environment => self.session.environment_used(owner),
            Quota::Items => self.session.items_used(owner),
            Quota::Projectiles => self.session.projectiles_used(owner),
            Quota::Schedules => return false,
        };
        used >= self.session.quota(quota)
    }
    fn has_light(&self, brick: BrickId) -> bool {
        let bricks = &self.session.simulation.state().bricks;
        bricks.get(&brick).is_some_and(|b| b.light.is_some())
    }
    fn has_emitter(&self, brick: BrickId) -> bool {
        let bricks = &self.session.simulation.state().bricks;
        bricks
            .get(&brick)
            .and_then(|b| b.emitter.as_ref())
            .is_some_and(|e| e.asset.is_some())
    }
    fn has_item(&self, brick: BrickId) -> bool {
        let bricks = &self.session.simulation.state().bricks;
        bricks
            .get(&brick)
            .is_some_and(|b| b.item_spawn.item.is_some())
    }
    fn random3(&mut self) -> [f32; 3] {
        let seed = &mut self.session.spawn_seed;
        std::array::from_fn(|_| {
            *seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (*seed >> 40) as f32 / (1u64 << 24) as f32
        })
    }
    fn brick_op(&mut self, d: &Dispatch, op: &BrickOp) -> Result<Apply> {
        let brick = d.target.id.index;
        let tick = self.session.simulation.state().tick;
        let Some((min, max)) = self.session.simulation.brick_box(brick) else {
            return Ok(Apply::Rejected("brick is gone".into()));
        };
        let center = (min + max) * 0.5;
        // `fxDTSBrick::spawnItem`, `spawnProjectile` and `spawnExplosion`
        // do nothing from a fake-killed brick, or one neither drawn nor
        // hit by rays (allGameScripts.cs:17514, 17600, 17660).
        let spawns = matches!(
            op,
            BrickOp::SpawnItem { .. }
                | BrickOp::SpawnProjectile { .. }
                | BrickOp::SpawnExplosion { .. }
        );
        if spawns {
            let fake_dead = self.session.fake_dead(brick);
            let b = &self.session.simulation.state().bricks[&brick];
            if !ev::semantics::brick_spawn_allowed(
                if fake_dead { u32::MAX } else { 0 },
                b.visible,
                b.raycast,
            ) {
                return Ok(Apply::Applied);
            }
        }
        match op {
            BrickOp::Color(c) => self.edit(brick, |b| b.color = *c)?,
            BrickOp::ColorFx(c) => self.edit(brick, |b| b.color_effect = (*c).min(6))?,
            BrickOp::ShapeFx(c) => self.edit(brick, |b| b.shape_effect = (*c).min(2))?,
            BrickOp::Colliding(v) => self.edit(brick, |b| b.colliding = *v)?,
            BrickOp::Rendering(v) => self.edit(brick, |b| b.visible = *v)?,
            BrickOp::RayCasting(v) => self.edit(brick, |b| b.raycast = *v)?,
            BrickOp::Presence {
                rendering,
                ray_casting,
                colliding,
                revive_fake_dead,
            } => {
                if *revive_fake_dead {
                    self.session.events.respawns.remove(&brick);
                }
                self.edit(brick, |b| {
                    b.visible = *rendering;
                    b.raycast = *ray_casting;
                    b.colliding = *colliding;
                })?
            }
            // The engine turns `disappear` into Presence changes.
            BrickOp::Disappear { .. } => {}
            BrickOp::FakeKill { velocity, seconds } => {
                // `fxDTSBrick::fakeKillBrick` (allGameScripts.cs:17459)
                // clamps the time to 0-300 s; 0 comes back on the next tick.
                let delay = u64::from((*seconds).min(300)) * TICKS_PER_SECOND;
                let blast = super::debris::BrickBlast::fake_kill(center, *velocity);
                self.session.fake_kill_brick(brick, blast, delay)?;
            }
            BrickOp::Respawn => {
                self.session.events.respawns.remove(&brick);
                self.session.respawn_bricks(&[brick])?;
            }
            BrickOp::Emitter(Some(_))
                if !self.has_emitter(brick) && self.quota_full(d, Quota::Environment) =>
            {
                return Ok(Apply::Rejected("environment quota is full".into()));
            }
            BrickOp::Light(Some(_))
                if !self.has_light(brick) && self.quota_full(d, Quota::Environment) =>
            {
                return Ok(Apply::Rejected("environment quota is full".into()));
            }
            BrickOp::Item(Some(_)) if !self.has_item(brick) && self.quota_full(d, Quota::Items) => {
                return Ok(Apply::Rejected("item quota is full".into()));
            }
            BrickOp::SpawnItem { item: Some(_), .. } if self.quota_full(d, Quota::Items) => {
                return Ok(Apply::Rejected("item quota is full".into()));
            }
            BrickOp::SpawnProjectile {
                projectile: Some(_),
                ..
            } if self.quota_full(d, Quota::Projectiles) => {
                return Ok(Apply::Rejected("projectile quota is full".into()));
            }
            BrickOp::Emitter(emitter) => self.edit(brick, |b| {
                let direction = b.emitter.as_ref().map_or(0, |e| e.direction);
                b.emitter = emitter.clone().map(|asset| {
                    Box::new(bri_world::Emitter {
                        asset: Some(bri_world::ContentRef::Resolved(asset)),
                        direction,
                    })
                });
            })?,
            BrickOp::EmitterDirection(direction) => {
                let direction = direction_index(*direction);
                self.edit(brick, |b| {
                    if let Some(e) = &mut b.emitter {
                        e.direction = direction;
                    }
                })?
            }
            BrickOp::Light(light) => self.edit(brick, |b| {
                b.light = light.clone().map(|asset| {
                    Box::new(bri_world::Light {
                        asset: bri_world::ContentRef::Resolved(asset),
                        enabled: true,
                    })
                })
            })?,
            BrickOp::Item(item) => {
                self.edit(brick, |b| {
                    b.item_spawn.item = item.clone().map(bri_world::ContentRef::Resolved)
                })?;
                if item.is_some() {
                    let tick = self.session.simulation.state().tick;
                    self.session.item_spawners.restock(brick, tick);
                }
            }
            BrickOp::ItemDirection(direction) => {
                let direction = direction_index(*direction).clamp(2, 5);
                self.edit(brick, |b| b.item_spawn.direction = direction)?
            }
            BrickOp::ItemPosition(direction) => {
                let position = direction_index(*direction);
                self.edit(brick, |b| b.item_spawn.position = position)?
            }
            BrickOp::Music(music) => self.edit(brick, |b| {
                b.sound = music.clone().map(bri_world::ContentRef::Resolved)
            })?,
            BrickOp::Vehicle(vehicle) => self.edit(brick, |b| {
                let recolor = b.vehicle.as_ref().is_some_and(|v| v.recolor);
                let team = b.vehicle.as_ref().and_then(|v| v.team);
                match vehicle.clone() {
                    Some(id) => {
                        b.vehicle = Some(Box::new(bri_world::VehicleSpawn {
                            vehicle: bri_world::ContentRef::Resolved(id),
                            recolor,
                            team,
                        }))
                    }
                    // A cleared brick keeps its paint and team on an inert
                    // placeholder (V21's `setVehicle -1`): nothing spawns from
                    // it, but the next vehicle set inherits the recolour.
                    None if recolor || team.is_some() => {
                        b.vehicle = Some(Box::new(bri_world::VehicleSpawn {
                            vehicle: bri_world::ContentRef::unresolved("v20", "none"),
                            recolor,
                            team,
                        }))
                    }
                    None => b.vehicle = None,
                }
            })?,
            BrickOp::RespawnVehicle => self.session.respawn_vehicle_brick(brick)?,
            BrickOp::RecoverVehicle => self.session.recover_vehicle_brick(brick)?,
            // `fxDTSBrick::playSound` is silent while the brick is fake-dead.
            BrickOp::PlaySound(sound) => {
                if let Some(profile) = sound.clone()
                    && !self.session.fake_dead(brick)
                {
                    self.session.cues.emit(
                        tick,
                        crate::presentation::CueKind::WeaponSound { profile },
                        center.to_array(),
                    );
                }
            }
            BrickOp::PrintDigit(digit) => {
                let print = format!("{DIGIT_PRINTS}{digit}");
                self.edit(brick, |b| {
                    b.print = Some(bri_world::ContentRef::Resolved(print))
                })?
            }
            BrickOp::SpawnProjectile {
                velocity,
                projectile,
                variance,
                scale,
            } => {
                if let Some(projectile) = projectile {
                    let random = self.random3();
                    let at = ev::semantics::brick_projectile_position(min, max, random);
                    let random = self.random3();
                    let velocity = ev::semantics::projectile_velocity(*velocity, *variance, random);
                    self.spawn_projectile(d, projectile, at, velocity, *scale);
                }
            }
            BrickOp::SpawnExplosion { projectile, scale } => {
                if let Some(projectile) = projectile {
                    self.spawn_explosion(d, projectile, center, *scale);
                }
            }
            BrickOp::SpawnItem { item, velocity } => {
                let Some(item) = item else {
                    return Ok(Apply::Applied);
                };
                let drop =
                    self.session
                        .spawn_event_item(item, center + Vec3::Y * 0.5, *velocity)?;
                if let Some(owner) = self.source_owner(d) {
                    let dropped = self.session.events.dropped.entry(owner).or_default();
                    if dropped.len() == 256 {
                        dropped.pop_front();
                    }
                    dropped.push_back(drop);
                }
            }
            BrickOp::RadiusImpulse {
                radius,
                force,
                vertical_force,
            } => self.radius_impulse(d, center, *radius, *force, *vertical_force),
            BrickOp::Bot(op) => self.session.control_brick_bot(brick, op)?,
        }
        Ok(Apply::Applied)
    }
    /// `fxDTSBrick::radiusImpulse` (allGameScripts.cs:17868-17926): every
    /// player, corpse, vehicle and item in reach gets a push away from the
    /// brick and one straight up, both fading with the square of the
    /// distance, divided by its mass as the engine's `applyImpulse` does.
    /// In a minigame it pushes what the activator may damage; outside one,
    /// internet servers push only the activator's own body (vehicles and
    /// items have no client), and LAN servers push everything in reach.
    fn radius_impulse(
        &mut self,
        d: &Dispatch,
        center: Vec3,
        radius: f32,
        force: f32,
        vertical: f32,
    ) {
        let instigator = d.client.map(|c| c.id.index);
        let game = instigator.and_then(|i| self.session.game_of(i)).is_some();
        let lan = self.session.lan_host;
        // Radial impulse at the target's point, vertical at the brick's.
        let split = |at: Vec3| {
            let factor = if radius > 0.0 {
                1.0 - at.distance_squared(center) / (radius * radius)
            } else {
                0.0
            };
            (factor > 0.0).then(|| {
                let factor = factor.min(1.0);
                (
                    (at - center).normalize_or_zero() * force * factor,
                    Vec3::Y * vertical * factor,
                )
            })
        };
        // Players and corpses.
        let bodies: Vec<_> = self
            .session
            .peers
            .keys()
            .copied()
            .filter(|&target| match instigator {
                Some(i) if game => self.session.can_damage_player(i, target, false),
                Some(i) if !lan => target == i,
                None if !lan => false,
                _ => true,
            })
            .collect();
        for owner in bodies {
            let Some(peer) = self.session.peers.get_mut(&owner) else {
                continue;
            };
            let body = Vec3::from(peer.player.state().feet) + Vec3::Y;
            if let Some((radial, up)) = split(body) {
                peer.player.push((radial + up) / super::combat::PLAYER_MASS);
            }
        }
        if !lan && !game {
            return;
        }
        // Vehicles, at their centre; the rigid body divides by its mass.
        let vehicles: Vec<(u64, Vec3)> = self
            .session
            .vehicles
            .world
            .as_ref()
            .map(|world| {
                world
                    .owners()
                    .filter(|(_, _, destroyed)| !destroyed)
                    .filter_map(|(id, _, _)| {
                        world
                            .vehicle_snapshot(&self.session.simulation.physics, id)
                            .map(|v| (id.0, Vec3::from(v.transform.position)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (vehicle, at) in vehicles {
            if game
                && instigator.and_then(|i| self.session.vehicle_damage_decision(i, vehicle))
                    != Some(true)
            {
                continue;
            }
            if let Some((radial, up)) = split(at) {
                self.session.blast_vehicle(vehicle, at, radial);
                self.session.blast_vehicle(vehicle, center, up);
            }
        }
        // Dropped items.
        let items: Vec<(u64, Vec3, OwnerId)> = self
            .session
            .weapons
            .drops()
            .map(|drop| (drop.id, drop.position, drop.source.0))
            .collect();
        for (item, at, dropped_by) in items {
            if game
                && instigator.and_then(|i| self.session.item_damage_decision(i, dropped_by))
                    != Some(true)
            {
                continue;
            }
            if let Some((radial, up)) = split(at) {
                self.session.weapons.push_drop(item, radial + up);
            }
        }
    }
    fn player_op(&mut self, d: &Dispatch, op: &PlayerOp) -> Result<Apply> {
        let owner = d.target.id.index;
        if !self.session.is_alive(owner) {
            return Ok(Apply::Rejected("player is not alive".into()));
        }
        // `Player::kill`, and `AddHealth`/`SetHealth` when they hurt, go
        // through `Armor::Damage` (allGameScripts.cs:9207), which spares a
        // player for 2.5 s after spawning unless they have fired.
        let hurts = match op {
            PlayerOp::Kill => true,
            PlayerOp::AddHealth(amount) => *amount < 0,
            PlayerOp::SetHealth(health) => *health == 0,
            _ => false,
        };
        if hurts && self.session.spawn_protected(owner) {
            return Ok(Apply::Applied);
        }
        match op {
            PlayerOp::Kill => self
                .session
                .kill(owner, None, combat::DamageKind::Event, None)?,
            PlayerOp::SetVelocity(v) => {
                let peer = self.session.peers.get_mut(&owner).unwrap();
                let current = Vec3::from(peer.player.state().velocity);
                peer.player.push(*v - current);
            }
            PlayerOp::AddVelocity(v) => self.session.peers.get_mut(&owner).unwrap().player.push(*v),
            PlayerOp::AddHealth(amount) => {
                let max = self.session.max_health(owner);
                let damage = max - self.session.peers[&owner].combat.health;
                let change = ev::semantics::add_health(max, damage, *amount);
                self.session.change_health(owner, change)?
            }
            PlayerOp::SetHealth(amount) => {
                let max = self.session.max_health(owner);
                let damage = max - self.session.peers[&owner].combat.health;
                let change = ev::semantics::set_health(max, damage, *amount);
                self.session.change_health(owner, change)?
            }
            PlayerOp::ClearTools => {
                self.session
                    .weapons
                    .set_inventory(ActorId(owner), &vec![None; TOOL_SLOTS])?;
            }
            PlayerOp::InstantRespawn => {
                let player = self.session.peers[&owner].combat.player;
                let effects = self
                    .session
                    .minigames
                    .event_respawn(player)
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                self.session.apply_minigame_effects(effects)?;
            }
            PlayerOp::Dismount => self.session.eject(owner),
            PlayerOp::SpawnProjectile {
                speed,
                projectile,
                variance,
                scale,
            } => {
                if let Some(projectile) = projectile {
                    let peer = &self.session.peers[&owner];
                    let eye = peer.player.eye();
                    let forward = peer.player.state().forward();
                    let random = self.random3();
                    let velocity =
                        ev::semantics::projectile_velocity(forward * *speed, *variance, random);
                    self.spawn_projectile(d, projectile, eye + forward, velocity, *scale);
                }
            }
            PlayerOp::SpawnExplosion { projectile, scale } => {
                if let Some(projectile) = projectile {
                    let at = self.session.explosion_point(owner)?;
                    self.spawn_explosion(d, projectile, at, *scale);
                }
            }
            // `Player::ChangeDataBlock`: unknown datablocks are ignored. Any
            // choosable body, v20's or an Add-On's, is the player's choice,
            // as `/body` is.
            PlayerOp::DataBlock(datablock) => {
                if let Some(body) = datablock
                    .as_deref()
                    .and_then(|d| self.session.archetypes.choice(d))
                {
                    self.session.player_chooses_body(owner, body)?;
                }
            }
            // `Player::BurnPlayer`/`clearBurn`: PlayerBurnImage flames for the
            // given seconds; clearing ends them at once.
            PlayerOp::Burn { seconds } => {
                self.burn(owner, *seconds as f32);
                self.session.burn_player(owner, *seconds as f32);
            }
            PlayerOp::ClearBurn => {
                self.burn(owner, 0.0);
                self.session.clear_burn(owner);
            }
            PlayerOp::Scale(scale) => self.session.set_player_scale(owner, *scale)?,
        }
        Ok(Apply::Applied)
    }
    fn burn(&mut self, owner: OwnerId, seconds: f32) {
        let tick = self.session.simulation.state().tick;
        let feet = self.session.peers[&owner].player.state().feet;
        self.session.emote_cue(
            tick,
            crate::presentation::CueKind::Burn {
                actor: owner,
                seconds: seconds.min(300.0),
            },
            feet,
        );
    }
    fn client_op(&mut self, d: &Dispatch, op: &ClientOp) -> Result<Apply> {
        let owner = d.target.id.index;
        let s = &mut *self.session;
        let Some(peer) = s.peers.get(&owner) else {
            return Ok(Apply::Rejected("client left".into()));
        };
        let player = peer.combat.player;
        match op {
            ClientOp::Message {
                kind,
                text,
                seconds,
            } => {
                let score = s.minigames.player(player).map_or(0, |p| p.score);
                let text = ev::semantics::client_message(
                    text,
                    &peer.name,
                    score,
                    *kind == MessageKind::Chat,
                );
                s.notify(owner, message(*kind, text, *seconds));
            }
            ClientOp::IncScore(amount) => {
                let amount = (*amount).clamp(-99_999, 99_999) as i32;
                let effects = s
                    .minigames
                    .event_score(player, amount, true)
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                s.apply_minigame_effects(effects)?;
            }
            // `GameConnection::playSound`: 2D, heard by this client only.
            ClientOp::PlaySound(sound) => {
                if let Some(profile) = sound.clone() {
                    s.notify(owner, Notice::Sound(profile));
                }
            }
        }
        Ok(Apply::Applied)
    }
    fn minigame_op(&mut self, d: &Dispatch, op: &MiniGameOp) -> Result<Apply> {
        let game = mg::GameId(d.target.id.index);
        let s = &mut *self.session;
        // Brick events act with the brick owner's authority over their game.
        let Some(owner) = s
            .simulation
            .state()
            .bricks
            .get(&d.source.index)
            .map(|b| b.owner)
        else {
            return Ok(Apply::Rejected("source brick no longer exists".into()));
        };
        let instigator = d
            .client
            .and_then(|c| s.peers.get(&c.id.index))
            .map(|p| p.combat.player);
        // `MiniGameSO::Reset` lets the game's owner reset it from any
        // brick; its other outputs need the owner's own brick.
        let owns_game = instigator.is_some_and(|p| {
            s.minigames.game(game).is_ok_and(|g| {
                g.owner == p.account && s.minigames.player(p).is_ok_and(|m| m.game == Some(game))
            })
        });
        let authority = match (instigator, s.peers.get(&owner)) {
            (Some(instigator), _) if owns_game && matches!(op, MiniGameOp::Reset) => {
                mg::EventAuthority::Owner(instigator)
            }
            (Some(instigator), _) => mg::EventAuthority::OwnerBrick {
                instigator,
                brick_owner: mg::AccountId(owner),
            },
            (None, Some(peer)) => mg::EventAuthority::Owner(peer.combat.player),
            (None, None) => mg::EventAuthority::AutonomousBrick {
                owner: mg::AccountId(owner),
            },
        };
        let command = match op {
            MiniGameOp::Message {
                kind,
                text,
                seconds,
            } => {
                let seconds = (*seconds).clamp(1, 10) as u8;
                mg::Command::Message {
                    game,
                    authority,
                    kind: match kind {
                        MessageKind::Chat => mg::MessageKind::Chat,
                        MessageKind::Center => mg::MessageKind::Center { seconds },
                        MessageKind::Bottom => mg::MessageKind::Bottom { seconds },
                    },
                    text: text.chars().take(200).collect(),
                }
            }
            MiniGameOp::Reset => mg::Command::Reset { game, authority },
            MiniGameOp::RespawnAll => mg::Command::RespawnAll { game, authority },
        };
        match s.minigames.execute(command) {
            Ok(effects) => {
                // `MiniGameSO::Reset` names the client that set it off.
                if matches!(op, MiniGameOp::Reset) {
                    let resetter = d.client.map_or(owner, |c| c.id.index);
                    if let Some(name) = s.peers.get(&resetter).map(|p| p.name.clone()) {
                        s.chat_game(
                            Some(game),
                            None,
                            format!("\u{E003}{name}\u{E005} reset the mini-game"),
                        );
                    }
                }
                s.apply_minigame_effects(effects)?;
                Ok(Apply::Applied)
            }
            Err(error) => Ok(Apply::Rejected(error.to_string())),
        }
    }
}

impl ev::Host for EventHost<'_> {
    fn query(
        &self,
        context: &Trigger,
        target: Entity,
        condition: &ev::rules::Condition,
    ) -> Option<ev::rules::Datum> {
        self.session.rule_query(context, target, condition)
    }
    fn condition_value_label(
        &self,
        context: &Trigger,
        target: Entity,
        condition: &ev::rules::Condition,
        value: &ev::rules::Datum,
    ) -> String {
        self.session
            .rule_condition_value_label(context, target, condition, value)
    }
    fn trace(&mut self, source: Id, row: u16, text: String) {
        self.session.rule_trace(source.index, row, text);
    }
    fn alive(&self, entity: Entity) -> bool {
        let s = &self.session;
        match entity.class {
            Class::Brick => s.simulation.state().bricks.contains_key(&entity.id.index),
            // The same body, alive: a respawned player is a new `Player`.
            Class::Player => {
                s.is_alive(entity.id.index)
                    && s.peers[&entity.id.index].combat.body == entity.id.generation
            }
            Class::Client => s.peers.contains_key(&entity.id.index),
            Class::MiniGame => s.minigames.game(mg::GameId(entity.id.index)).is_ok(),
            Class::Vehicle => s
                .object_centre(bri_package_runtime::ops::ObjectRef::Vehicle(
                    entity.id.index,
                ))
                .is_some(),
            Class::Projectile => s.weapons.projectile(entity.id.index).is_some(),
        }
    }
    fn permitted(&self, context: &Trigger, target: Entity, _output: &str) -> bool {
        let s = &self.session;
        let bricks = &s.simulation.state().bricks;
        let Some(owner) = bricks.get(&context.source.index).map(|b| b.owner) else {
            return false;
        };
        match target.class {
            Class::Brick => bricks
                .get(&target.id.index)
                .is_some_and(|b| b.owner == owner),
            // The Player and Client targets are whoever set the input off;
            // v20 runs every output on them, in or out of a minigame (a
            // "kill brick" is `Player::kill`, allGameScripts.cs:9527).
            Class::Player | Class::Client => true,
            // The minigame rules check the brick owner's authority.
            Class::MiniGame => true,
            // An object from the builder's spawn bricks, or from those of
            // someone who may edit the builder's events: the objects the
            // builder's regions see.
            Class::Vehicle => s
                .vehicle_spawn_brick(bri_vehicles::VehicleId(target.id.index))
                .and_then(|b| bricks.get(&b))
                .is_some_and(|b| s.may_edit_events_of(b.owner, owner)),
            Class::Projectile => {
                context.targets.get(&Slot::Projectile) == Some(&target)
                    && s.events
                        .projectile_activations
                        .get(&context.origin)
                        .is_some_and(|contact| contact.projectile == target.id.index)
            }
        }
    }
    fn relay_neighbors(
        &mut self,
        brick: Id,
        direction: ev::Direction,
        limit: usize,
    ) -> std::result::Result<Vec<Id>, String> {
        let simulation = &self.session.simulation;
        let (min, max) = simulation
            .brick_box(brick.index)
            .ok_or("relay brick is gone")?;
        let (center, size) = ev::semantics::relay_box(min, max, direction);
        let half = size * 0.5;
        let owner = simulation.state().bricks[&brick.index].owner;
        Ok(simulation
            .bricks_in_box(center - half, center + half)
            .into_iter()
            .filter(|b| *b != brick.index && simulation.state().bricks[b].owner == owner)
            .take(limit)
            .map(id)
            .collect())
    }
    fn apply(&mut self, dispatch: &Dispatch) -> Apply {
        let result = match &dispatch.intent {
            Intent::Rule(op) => self
                .session
                .apply_rule(dispatch, op)
                .map(|()| Apply::Applied),
            Intent::Brick(op) => self.brick_op(dispatch, op),
            Intent::Player(op) => self.player_op(dispatch, op),
            Intent::Client(op) => self.client_op(dispatch, op),
            Intent::MiniGame(op) => self.minigame_op(dispatch, op),
            Intent::Projectile(op) => self.projectile_op(dispatch, op),
            Intent::Package(call) => Ok(self.session.package_output(dispatch, call)),
        };
        result.unwrap_or_else(|error| Apply::Rejected(format!("{error:#}")))
    }
}

/// The digit a counter brick's print shows, as v20 `getPrintCount` reads it:
/// `Letters/4`, or the texture path older saves store for it. 0 otherwise.
fn print_digit(print: Option<&bri_world::ContentRef>) -> u8 {
    let name = match print {
        Some(bri_world::ContentRef::Resolved(print)) => {
            print.strip_prefix(DIGIT_PRINTS).map(str::to_owned)
        }
        Some(bri_world::ContentRef::Unresolved(u)) if u.namespace == "print" => {
            let alias = bri_content::brick_materials::legacy_print_alias(&u.name);
            alias
                .as_deref()
                .unwrap_or(&u.name)
                .strip_prefix("Letters/")
                .map(str::to_owned)
        }
        _ => None,
    };
    name.and_then(|d| d.parse::<u8>().ok())
        .filter(|d| *d < 10)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A loaded counter keeps counting from its digit, whichever way the
    /// save names it.
    #[test]
    fn counters_read_their_digit_from_any_print_name() {
        use bri_world::ContentRef;
        let print = |name: &str| ContentRef::unresolved("print", name);
        assert_eq!(print_digit(Some(&print("Letters/4"))), 4);
        assert_eq!(
            print_digit(Some(&print("base/data/prints/Letters/7.png"))),
            7
        );
        assert_eq!(
            print_digit(Some(&ContentRef::Resolved(format!("{DIGIT_PRINTS}9")))),
            9
        );
        for none in ["NOPRINT", "Letters/A", "base/data/prints/2x2/blank.png"] {
            assert_eq!(print_digit(Some(&print(none))), 0, "{none}");
        }
        assert_eq!(print_digit(None), 0);
    }
}
