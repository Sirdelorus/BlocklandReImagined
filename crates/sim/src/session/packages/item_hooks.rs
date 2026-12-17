//! Add-On rules hearing about their own items and shots: `on_pickup`,
//! `on_drop` and `on_projectile_hit`, and the items they put in the world
//! (`drop_item`) or take back (`take_item`).
//!
//! A package hears only about content in its own namespace or one it
//! depends on, so a rule never sees another Add-On's guns.
use super::*;
use bri_weapons::{ActorId, ProjectileContact, TargetId};

/// Projectile contacts waiting for `on_projectile_hit`, oldest first.
const MAX_PENDING_HITS: usize = 256;
/// Explosions waiting for `on_explosion`, oldest first.
const MAX_PENDING_BLASTS: usize = 64;
/// Dropped items carrying what `on_drop` kept with them.
const MAX_DROP_DATA: usize = 1024;
/// Items one package may have lying in the world from `drop_item`.
const MAX_PACKAGE_DROPS: usize = 64;

struct PendingBlast {
    projectile: String,
    source: ActorId,
    position: Vec3,
    radius: f32,
    normal: Option<Vec3>,
    /// The projectile's `collision_radius`.
    body: f32,
}

/// What `on_pickup` decided for an item a player touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::session) enum Pickup {
    /// The usual pickup, if they have room.
    Take,
    /// Leave it where it is.
    Leave,
    /// The rules used it up: it goes, and nobody gets it.
    UseUp,
}

/// Add-On state a session keeps for these hooks.
#[derive(Default)]
pub(in crate::session) struct ItemHooks {
    /// Each with the part of the player it struck, measured as it struck.
    hits: VecDeque<(ProjectileContact, Option<&'static str>)>,
    /// Projectile explosions: the projectile, who fired it, where, how far.
    blasts: VecDeque<PendingBlast>,
    /// What `on_drop` returned, by drop id.
    drop_data: BTreeMap<u64, serde_json::Value>,
    /// The package that put each `drop_item` pickup in the world.
    pub(super) package_drops: BTreeMap<u64, String>,
}

/// Whether `package` may speak for `id` (`namespace:kind/name`): its own
/// content, a dependency's or an enabled optional dependency's. The base
/// game's content (`v20.kind.name`) belongs to the game itself, so any
/// running Add-On may use it - as every op but this gate already does.
pub(in crate::session) fn owns(catalog: &Catalog, package: &str, id: &str) -> bool {
    if id.starts_with("v20.") {
        return true;
    }
    catalog.uses(package, id.split(':').next().unwrap_or_default())
}

impl Session {
    /// Packages declaring a hook that own `id`, in catalog order.
    fn hooked(
        &self,
        declares: fn(&bri_package_runtime::content::Behaviour) -> bool,
        id: &str,
    ) -> Vec<String> {
        let Some(host) = self.packages.as_ref() else {
            return Vec::new();
        };
        host.catalog
            .behaviours()
            .filter(|(package, b)| declares(b) && owns(&host.catalog, package, id))
            .map(|(package, _)| package.clone())
            .collect()
    }

    /// A package's script decides what picking up `item` means: its rules
    /// may leave it, use it up or make it part of a game.
    pub(in crate::session) fn pickup_scripted(&self, item: &str) -> bool {
        !self.hooked(|b| b.on_pickup, item).is_empty()
    }

    /// `on_pickup(player, item, info)` as a living player touches `item`,
    /// lying as world drop `drop` or on spawn brick `spawner`. The first
    /// package to answer `false` or `"take"` decides.
    pub(in crate::session) fn package_pickup(
        &mut self,
        owner: OwnerId,
        item: &str,
        drop: Option<u64>,
        spawner: Option<BrickId>,
    ) -> Pickup {
        let hooks = self.hooked(|b| b.on_pickup, item);
        if hooks.is_empty() {
            return Pickup::Take;
        }
        let data = drop
            .and_then(|d| self.packages.as_ref()?.item_hooks.drop_data.get(&d))
            .map_or(Dynamic::UNIT, |v| {
                bri_package_runtime::rhai::serde::to_dynamic(v).unwrap_or(Dynamic::UNIT)
            });
        let mut info = bri_package_runtime::rhai::Map::new();
        let id = |v: Option<u64>| v.map_or(Dynamic::UNIT, |v| Dynamic::from_int(v as i64));
        info.insert("drop".into(), id(drop));
        info.insert("spawner".into(), id(spawner));
        info.insert("data".into(), data);
        // A dropped gun's magazine, as it was thrown.
        let rounds = drop
            .and_then(|d| self.weapons.drops().find(|x| x.id == d)?.rounds)
            .map_or(Dynamic::UNIT, |r| Dynamic::from_int(i64::from(r)));
        info.insert("rounds".into(), rounds);
        for package in hooks {
            let answer = self.run_package(
                &package,
                "on_pickup",
                vec![
                    Dynamic::from_int(owner as i64),
                    item.into(),
                    Dynamic::from_map(info.clone()),
                ],
                Budget::Command,
                Some(owner),
                None,
                None,
            );
            self.charge_work(&package);
            let Ok(answer) = answer else {
                continue;
            };
            if answer.as_bool() == Ok(false) {
                return Pickup::Leave;
            }
            if answer
                .clone()
                .into_string()
                .is_ok_and(|s| s.eq_ignore_ascii_case("take"))
            {
                return Pickup::UseUp;
            }
            // `#{ rounds }`: what the dropped gun's magazine holds now (the
            // rules took some), whether or not it is then picked up.
            let rounds = answer
                .read_lock::<bri_package_runtime::rhai::Map>()
                .map(|m| m.get("rounds").and_then(|r| r.as_int().ok()));
            if let Some(rounds) = rounds {
                match (drop, rounds) {
                    (Some(d), Some(n)) => {
                        let n = u32::try_from(n.max(0)).unwrap_or(u32::MAX);
                        if let Err(error) = self.weapons.set_drop_rounds(d, n) {
                            self.hook_warning(&package, format!("on_pickup: {error:#}"));
                        }
                    }
                    _ => self.hook_warning(
                        &package,
                        "on_pickup's #{ rounds } is for a dropped gun's magazine".into(),
                    ),
                }
                continue;
            }
            if !(answer.is_unit() || answer.as_bool() == Ok(true)) {
                self.hook_warning(
                    &package,
                    format!(
                        "on_pickup must return (), true, false, \"take\" or #{{ rounds }}, not {}",
                        answer.type_name()
                    ),
                );
            }
        }
        Pickup::Take
    }

    /// `on_collected(player, item, info)` once `owner` has really taken
    /// `item`: from world drop `drop` or spawn brick `spawner`. The attempt
    /// was `on_pickup`; this is the confirmed result, after the item left
    /// the world, so it runs once per item taken.
    pub(in crate::session) fn package_collected(
        &mut self,
        owner: OwnerId,
        item: &str,
        drop: Option<u64>,
        spawner: Option<BrickId>,
    ) {
        let hooks = self.hooked(|b| b.on_collected, item);
        if hooks.is_empty() {
            return;
        }
        let id = |v: Option<u64>| v.map_or(Dynamic::UNIT, |v| Dynamic::from_int(v as i64));
        let mut info = bri_package_runtime::rhai::Map::new();
        info.insert("drop".into(), id(drop));
        info.insert("spawner".into(), id(spawner));
        for package in hooks {
            let _ = self.run_package(
                &package,
                "on_collected",
                vec![
                    Dynamic::from_int(owner as i64),
                    item.into(),
                    Dynamic::from_map(info.clone()),
                ],
                Budget::Command,
                Some(owner),
                None,
                None,
            );
            self.charge_work(&package);
        }
    }

    /// `on_drop(player, item, slot)` as `owner` drops `item` from `slot` as
    /// world drop `drop`; what the hook returns is kept with the drop.
    pub(in crate::session) fn package_drop(
        &mut self,
        owner: OwnerId,
        item: &str,
        slot: usize,
        drop: u64,
    ) {
        for package in self.hooked(|b| b.on_drop, item) {
            let answer = self.run_package(
                &package,
                "on_drop",
                vec![
                    Dynamic::from_int(owner as i64),
                    item.into(),
                    Dynamic::from_int(slot as i64),
                ],
                Budget::Command,
                Some(owner),
                None,
                None,
            );
            self.charge_work(&package);
            let Ok(answer) = answer else {
                continue;
            };
            if answer.is_unit() {
                continue;
            }
            let kept = bri_package_runtime::rhai::serde::from_dynamic::<serde_json::Value>(&answer)
                .map_err(|e| anyhow::anyhow!("{e}"))
                .and_then(|v| state::check_value(&v).map(|()| v));
            let host = self.packages.as_mut().expect("hooked packages run");
            match kept {
                Ok(value) if host.item_hooks.drop_data.len() < MAX_DROP_DATA => {
                    host.item_hooks.drop_data.insert(drop, value);
                }
                Ok(_) => self.hook_warning(&package, "too many dropped items carry data".into()),
                Err(error) => {
                    self.hook_warning(&package, format!("on_drop kept nothing: {error:#}"));
                }
            }
        }
    }

    /// A world drop is gone (picked up, used up, popped): forget what was
    /// kept with it.
    pub(in crate::session) fn forget_drop(&mut self, drop: u64) {
        if let Some(host) = self.packages.as_mut() {
            host.item_hooks.drop_data.remove(&drop);
            host.item_hooks.package_drops.remove(&drop);
        }
    }

    /// A projectile struck something: packages owning it hear of it next
    /// tick.
    pub(in crate::session) fn package_hit(&mut self, impact: &ProjectileContact) {
        if self
            .hooked(|b| b.on_projectile_hit, &impact.definition)
            .is_empty()
        {
            return;
        }
        let host = self.packages.as_mut().expect("hooked packages run");
        if host.item_hooks.hits.len() == MAX_PENDING_HITS {
            note(
                host,
                Diagnostic::warning(
                    "hook.dropped",
                    "Too many projectile hits in one tick for on_projectile_hit",
                ),
            );
            return;
        }
        let region = match impact.target {
            TargetId::Actor(a) => self.region_of(a.0, impact.position),
            _ => None,
        };
        let host = self.packages.as_mut().expect("hooked packages run");
        host.item_hooks.hits.push_back((impact.clone(), region));
    }

    /// A projectile exploded: packages owning it hear of it next tick.
    pub(in crate::session) fn package_blast(
        &mut self,
        source: ActorId,
        projectile: String,
        position: Vec3,
        radius: f32,
        normal: Option<Vec3>,
    ) {
        if self.hooked(|b| b.on_explosion, &projectile).is_empty() {
            return;
        }
        let host = self.packages.as_mut().expect("hooked packages run");
        if host.item_hooks.blasts.len() == MAX_PENDING_BLASTS {
            note(
                host,
                Diagnostic::warning(
                    "hook.dropped",
                    "Too many explosions in one tick for on_explosion",
                ),
            );
            return;
        }
        let body = self
            .weapons
            .pack
            .projectiles
            .get(&projectile)
            .map_or(0.0, |def| def.collision_radius);
        let host = self.packages.as_mut().expect("hooked packages run");
        host.item_hooks.blasts.push_back(PendingBlast {
            body,
            projectile,
            source,
            position,
            radius,
            normal,
        });
    }

    /// `on_explosion(blast)` for each explosion since the last tick, in
    /// order: `#{ projectile, by, x, y, z, radius, body, nx, ny, nz }`.
    /// Normal components are `()` when there was no collision.
    pub(super) fn deliver_blasts(&mut self) {
        let Some(host) = self.packages.as_mut() else {
            return;
        };
        let blasts = std::mem::take(&mut host.item_hooks.blasts);
        for PendingBlast {
            projectile,
            source,
            position,
            radius,
            normal,
            body,
        } in blasts
        {
            let by = Some(source.0).filter(|o| self.peers.contains_key(o));
            let mut m = bri_package_runtime::rhai::Map::new();
            m.insert("projectile".into(), projectile.clone().into());
            m.insert(
                "by".into(),
                by.map_or(Dynamic::UNIT, |o| Dynamic::from_int(o as i64)),
            );
            for (key, v) in ["x", "y", "z"].into_iter().zip(position.to_array()) {
                m.insert(key.into(), Dynamic::from_float(f64::from(v)));
            }
            m.insert("radius".into(), Dynamic::from_float(f64::from(radius)));
            m.insert("body".into(), Dynamic::from_float(f64::from(body)));
            for (axis, key) in ["nx", "ny", "nz"].into_iter().enumerate() {
                m.insert(
                    key.into(),
                    normal.map_or(Dynamic::UNIT, |n| Dynamic::from_float(f64::from(n[axis]))),
                );
            }
            let map = Dynamic::from_map(m);
            for package in self.hooked(|b| b.on_explosion, &projectile) {
                let _ = self.run_package(
                    &package,
                    "on_explosion",
                    vec![map.clone()],
                    Budget::Command,
                    by,
                    None,
                    None,
                );
                self.charge_work(&package);
            }
        }
    }

    /// `on_projectile_hit(hit)` for each hit since the last tick, in order.
    /// Hits the hooks' own shots cause are delivered next tick.
    pub(super) fn deliver_hits(&mut self) {
        let Some(host) = self.packages.as_mut() else {
            return;
        };
        let hits = std::mem::take(&mut host.item_hooks.hits);
        for (hit, region) in hits {
            let map = self.hit_map(&hit, region);
            // The shooter is the caller: their shot may paint for them.
            let by = Some(hit.source.0).filter(|o| self.peers.contains_key(o));
            for package in self.hooked(|b| b.on_projectile_hit, &hit.definition) {
                let _ = self.run_package(
                    &package,
                    "on_projectile_hit",
                    vec![map.clone()],
                    Budget::Command,
                    by,
                    None,
                    None,
                );
                self.charge_work(&package);
            }
        }
    }

    fn hit_map(&self, hit: &ProjectileContact, region: Option<&'static str>) -> Dynamic {
        let int = |v: u64| Dynamic::from_int(v as i64);
        let (kind, id, object) = match hit.target {
            TargetId::Actor(a) => ("player", int(a.0), Some(ObjectRef::Player(a.0))),
            TargetId::Vehicle(v) => ("vehicle", int(v), Some(ObjectRef::Vehicle(v))),
            TargetId::Entity(e) => ("entity", int(e), Some(ObjectRef::Entity(e))),
            TargetId::Brick(b) => ("brick", int(b), None),
            TargetId::Map(_) | TargetId::Shape(_) => ("map", Dynamic::UNIT, None),
        };
        let by = Some(hit.source.0).filter(|o| self.peers.contains_key(o));
        let mut m = bri_package_runtime::rhai::Map::new();
        m.insert("projectile".into(), hit.definition.clone().into());
        m.insert("by".into(), by.map_or(Dynamic::UNIT, int));
        m.insert("kind".into(), kind.into());
        m.insert("id".into(), id);
        if let Some(region) = region {
            m.insert("region".into(), region.into());
        }
        m.insert(
            "ref".into(),
            object.map_or(Dynamic::UNIT, |o| o.to_string().into()),
        );
        for (keys, v) in [
            (["x", "y", "z"], hit.position),
            (["nx", "ny", "nz"], hit.normal),
            (["vx", "vy", "vz"], hit.velocity),
        ] {
            for (key, value) in keys.into_iter().zip(v.to_array()) {
                m.insert(key.into(), Dynamic::from_float(f64::from(value)));
            }
        }
        Dynamic::from_map(m)
    }

    /// `take_item(player, item)`.
    pub(super) fn package_take_item(&mut self, player: OwnerId, item: &str) -> Result<()> {
        ensure!(self.peers.contains_key(&player), "No such player");
        let was = self.weapons.actor(ActorId(player)).and_then(|a| a.selected);
        let taken = self.weapons.take_item(ActorId(player), item)?;
        if taken.is_some() && taken == was {
            self.peers.get_mut(&player).expect("checked").inspection = None;
        }
        Ok(())
    }

    /// Whether `drop_item` would put the item in the world now: the server
    /// has the item, `package` has room for another lying about, and its
    /// data fits. Shared by the check and the drop itself.
    pub(super) fn package_check_drop_item(
        &self,
        package: &str,
        item: &str,
        data: Option<&serde_json::Value>,
    ) -> Result<()> {
        ensure!(
            self.weapons.contains_item(item),
            "`{item}` is not an item of this server"
        );
        let host = self.packages.as_ref().context("No packages are enabled")?;
        let lying = host
            .item_hooks
            .package_drops
            .values()
            .filter(|p| *p == package)
            .count();
        ensure!(
            lying < MAX_PACKAGE_DROPS,
            "`{package}` already has {MAX_PACKAGE_DROPS} items lying in the world"
        );
        if let Some(data) = data {
            state::check_value(data)?;
            ensure!(
                host.item_hooks.drop_data.len() < MAX_DROP_DATA,
                "too many dropped items carry data"
            );
        }
        Ok(())
    }

    /// `drop_item(item, x, y, z, vx, vy, vz)`: a pickup anyone may take at
    /// once, popping after ten seconds.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn package_drop_item(
        &mut self,
        package: &str,
        item: &str,
        position: [f32; 3],
        velocity: [f32; 3],
        paint: Option<u8>,
        data: Option<serde_json::Value>,
        seconds: Option<u32>,
    ) -> Result<u64> {
        self.package_check_drop_item(package, item, data.as_ref())?;
        let look = bri_weapons::DropLook {
            paint,
            lifetime: seconds.map_or(bri_weapons::DropLook::default().lifetime, |s| {
                u64::from(s) * u64::from(bri_weapons::TICK_HZ)
            }),
        };
        let drop =
            self.weapons
                .spawn_drop_with(item, Vec3::from(position), Vec3::from(velocity), look)?;
        let hooks = &mut self.packages.as_mut().expect("checked").item_hooks;
        hooks.package_drops.insert(drop, package.to_string());
        if let Some(data) = data {
            hooks.drop_data.insert(drop, data);
        }
        Ok(drop)
    }

    /// Whether `drop` is an item `package` put in the world and that still
    /// lies there (`remove_drop`, `name_drop`).
    pub(super) fn package_check_drop(&self, package: &str, drop: u64) -> Result<()> {
        let host = self.packages.as_ref().context("No packages are enabled")?;
        ensure!(
            host.item_hooks.package_drops.get(&drop).map(String::as_str) == Some(package),
            "Item {drop} is not one `{package}` put in the world"
        );
        Ok(())
    }

    /// `remove_drop`: take back an item this package put in the world.
    pub(super) fn package_remove_drop(&mut self, package: &str, drop: u64) -> Result<()> {
        self.package_check_drop(package, drop)?;
        self.weapons.remove_drop(drop);
        self.forget_drop(drop);
        Ok(())
    }

    /// `renew_drop`: keep one owned item alive without respawning it.
    pub(super) fn package_renew_drop(
        &mut self,
        package: &str,
        drop: u64,
        seconds: u32,
    ) -> Result<()> {
        self.package_check_drop(package, drop)?;
        self.weapons
            .renew_drop(drop, u64::from(seconds) * u64::from(bri_weapons::TICK_HZ))
    }

    /// `name_drop`: text over an item `package` put in the world.
    pub(super) fn package_name_drop(
        &mut self,
        package: &str,
        drop: u64,
        text: Option<String>,
        color: u8,
    ) -> Result<()> {
        self.package_check_drop(package, drop)?;
        self.weapons
            .set_drop_name(drop, text.map(|text| bri_weapons::DropName { text, color }))
    }

    /// The items `package` put in the world that still lie there.
    pub(in crate::session) fn package_drop_views(
        &self,
        package: &str,
    ) -> Vec<bri_package_runtime::script::DropView> {
        let Some(host) = self.packages.as_ref() else {
            return Vec::new();
        };
        self.weapons
            .drops()
            .filter(|d| {
                host.item_hooks.package_drops.get(&d.id).map(String::as_str) == Some(package)
            })
            .map(|d| bri_package_runtime::script::DropView {
                id: d.id,
                item: d.item.clone(),
                position: d.position.to_array(),
                data: host.item_hooks.drop_data.get(&d.id).cloned(),
            })
            .collect()
    }

    pub(in crate::session) fn hook_warning(&mut self, package: &str, message: String) {
        if let Some(host) = self.packages.as_mut() {
            note(
                host,
                Diagnostic::warning("hook.answer", message).at(package.to_string()),
            );
        }
    }
}
