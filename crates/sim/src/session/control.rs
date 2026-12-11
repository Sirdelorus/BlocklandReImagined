//! Control objects (`GameConnection::setControlObject`): a connection's moves
//! drive exactly one thing at a time. The body walks, or drives its vehicle
//! seat while mounted; an admin camera leaves the body standing still.
use super::{ActionAim, MoveInput, Peer, Session};
use anyhow::{Context, Result, ensure};
use bri_world::OwnerId;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

pub use bri_package_runtime::ops::{LockedView, OrbitBody};

/// What a connection's moves steer. Replicated in [`super::Vitals`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ControlObject {
    /// The player's own body, or the vehicle seat it occupies.
    #[default]
    Player,
    /// Admin free camera (`dropCameraAtPlayer`). Each client flies its own
    /// camera and reports its [`CameraView`]; the server parks the body,
    /// shows the orb to everyone else and drops the player there on F7.
    Camera,
    /// Admin `spy`: an orbit camera around another player.
    Spy(OwnerId),
    /// `Corpse` camera after death: orbits the player's own body until
    /// respawn, so the corpse takes no more input.
    Corpse,
    /// A ledge hang's climb camera (`start_hang`'s `camera`, v20
    /// Player_Fluidity's `setOrbitMode(%obj, %tra, 0, %dist, %dist,
    /// true)`): orbits the player's own body at a fixed `distance`
    /// with no zoom, while the body keeps its move keys and runs the
    /// hang. Only the climb ending — or the body dying — takes it back.
    Climb { distance: u8 },
    /// An Add-On's orbit camera around a player's body (`orbit_camera`,
    /// `watch`; v20's `%client.camera.setOrbitMode(%target, %xform, %min,
    /// %max, %cur)` then `setControlObject(%client.camera)`): `distance`
    /// units out, which the wheel zooms between `min` and `max`. The body
    /// takes no moves and the camera does not hand control back on a
    /// click; `body` says where the click goes ([`OrbitBody`]). Only the
    /// Add-On or the target leaving ends it.
    Orbit {
        target: OwnerId,
        min: u8,
        max: u8,
        distance: u8,
        body: OrbitBody,
    },
    /// A package entity (a kart, a drone, a second body) that a package
    /// handed this player (`control(player, entity)`). The player's moves
    /// drive that entity's body with its archetype's movement; the avatar
    /// stands where it was.
    Entity(u64),
    /// A rule's path camera (`follow_path`): the camera flies the path in
    /// [`super::Vitals::camera_path`] while the body stands still.
    Path,
    /// A rule's free camera (`free_camera`, `Camera::setMode("Observer")`
    /// for a spectator): flown and reported like the admin camera, without
    /// its orb or its drop.
    Observer,
    /// A rule's orbit around a point (`orbit_point`,
    /// `Camera::setOrbitPointMode`), at [`super::Vitals::camera_point`].
    Point,
    /// A rule's locked camera (`lock_camera`; V21 Event_Camera_Control):
    /// the eye sits at [`super::Vitals::camera_lock`] looking at its target,
    /// fixed - but as V21's `setCameraBrick` did, the body keeps its own
    /// control: it walks and drives while the view stays put. Only the
    /// Add-On taking it back ends it.
    Locked,
}

impl ControlObject {
    /// The cameras rules hand out and take back (`watch`, `follow_path`,
    /// `free_camera`, `orbit_point`) besides the body itself: the player's
    /// keys go to the rules (`on_observer`). An admin's cameras, a driven
    /// entity, an orbit whose body still acts and the locked view (whose
    /// body keeps its own control) are not among them.
    pub fn rules_camera(self) -> bool {
        matches!(
            self,
            Self::Corpse
                | Self::Path
                | Self::Observer
                | Self::Point
                | Self::Orbit {
                    body: OrbitBody::Frozen,
                    ..
                }
        )
    }
}

/// The point a [`ControlObject::Point`] camera circles, and how far out.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrbitPoint {
    pub at: [f32; 3],
    pub distance: f32,
    /// The object the point follows (`orbit_object`): `at` is its middle
    /// at each tick, and clients circle it where they draw it.
    #[serde(default)]
    pub object: Option<bri_package_runtime::ops::ObjectRef>,
}

impl OrbitPoint {
    /// Nearest and farthest a point camera sits from its point.
    pub const DISTANCES: std::ops::RangeInclusive<f32> = 0.5..=100.0;
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.at
                .iter()
                .all(|x| x.is_finite() && x.abs() < 1_000_000.0)
                && Self::DISTANCES.contains(&self.distance),
            "Invalid orbit point"
        );
        Ok(())
    }
}

/// A camera a rule hands a player besides `watch` and `follow_path`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RulesCamera {
    /// Fly freely from where the camera is now.
    Free,
    /// Circle a point.
    Point(OrbitPoint),
}

/// `%client.Camera`'s transform: the eye it sits at and where it looks. The
/// client flies or orbits it and reports it with its moves; the server keeps
/// the last report, so `dropPlayerAtCamera` lands where the camera was left.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraView {
    pub eye: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
}

/// The seat a client's moves are made for: from move `since` on, it knows
/// it sits in `seat` of `vehicle` and shapes its moves for that seat (a
/// driver's mouse turn, a passenger's turn on the seat, a gunner's look along
/// the turret). Sent with its moves; the host reads a move by the seat it was
/// made for, so moves still in flight from the seat a rider just left never
/// steer, turn or aim anything in the new one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatSince {
    pub vehicle: u64,
    pub seat: u8,
    pub since: u64,
}
impl SeatSince {
    /// The report to send with move `next` by a client that now knows it
    /// sits in `seat` (vehicle, seat index), or is on foot: `report`, the
    /// last one sent, while the seat is the same, else a new one from `next`.
    pub fn follow(report: Option<Self>, seat: Option<(u64, u8)>, next: u64) -> Option<Self> {
        let (vehicle, seat) = seat?;
        match report {
            Some(report) if (report.vehicle, report.seat) == (vehicle, seat) => Some(report),
            _ => Some(Self {
                vehicle,
                seat,
                since: next,
            }),
        }
    }
}

impl CameraView {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.eye
                .iter()
                .all(|x| x.is_finite() && x.abs() < 1_000_000.0)
                && self.yaw.is_finite()
                && self.pitch.is_finite()
                && self.pitch.abs() <= std::f32::consts::FRAC_PI_2,
            "Invalid camera view"
        );
        Ok(())
    }
    /// `Camera::getTransform`: heading, then pitch (`zRot * xRot`).
    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_y(-self.yaw) * Quat::from_rotation_x(self.pitch)
    }
    pub fn eye(&self) -> Vec3 {
        Vec3::from(self.eye)
    }
}

impl Peer {
    /// Latest ordinary action direction; control yaw/pitch can instead steer a
    /// mounted vehicle. Explicit click aim still owns the click's first shot.
    pub(super) fn action_direction(&self) -> Vec3 {
        self.input
            .action_look
            .map_or_else(|| self.player.state().forward(), ActionAim::direction)
    }
    /// The motor input for this tick: controls only while the body is in
    /// control - a locked view keeps its body (V21's `setCameraBrick`), and
    /// a hang's climb camera orbits it without taking its move keys, so
    /// both count. Otherwise it idles and keeps its own aim, so neither a
    /// corpse nor a camera operator turns the blockhead.
    pub(super) fn body_input(&self, input: MoveInput) -> MoveInput {
        if self.control == ControlObject::Player
            || self.control == ControlObject::Locked
            || matches!(self.control, ControlObject::Climb { .. })
        {
            input
        } else {
            let state = self.player.state();
            MoveInput {
                yaw: state.yaw,
                pitch: state.pitch,
                ..Default::default()
            }
        }
    }
}

impl Session {
    pub fn control(&self, owner: OwnerId) -> Option<ControlObject> {
        self.peers.get(&owner).map(|p| p.control)
    }
    /// The seat the client's moves are made for, reported with the moves
    /// up to `newest`; `None` is on foot. A report older than one already
    /// heard (a reordered datagram) is ignored. See [`SeatSince`].
    pub fn seat_report(
        &mut self,
        owner: OwnerId,
        newest: u64,
        seat: Option<SeatSince>,
    ) -> Result<()> {
        let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
        if peer.seat_since.is_none_or(|(heard, _)| newest >= heard) {
            peer.seat_since = Some((newest, seat));
        }
        Ok(())
    }
    /// The client's latest camera view, reported alongside its moves while a
    /// camera has control. Reports from the body are ignored.
    pub fn camera_report(&mut self, owner: OwnerId, view: CameraView) -> Result<()> {
        view.validate()?;
        let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
        if peer.control != ControlObject::Player {
            peer.camera = Some(view);
        }
        Ok(())
    }
    /// Where a connection sees the world from: its free camera while one has
    /// control, the player it spies on, else its own body. None for control
    /// objects that could be anywhere (a package entity), and for unknown
    /// connections.
    pub fn viewpoint(&self, owner: OwnerId) -> Option<[f32; 3]> {
        let peer = self.peers.get(&owner)?;
        match peer.control {
            ControlObject::Player | ControlObject::Corpse => Some(peer.player.state().feet),
            // A hang's climb camera circles the body itself.
            ControlObject::Climb { .. } => Some(peer.player.state().feet),
            // A rule's path and free cameras report their view as the
            // admin camera does.
            ControlObject::Camera | ControlObject::Observer | ControlObject::Path => peer
                .camera
                .map(|c| c.eye)
                .or(Some(peer.player.state().feet)),
            ControlObject::Point => peer.orbit.map(|o| o.at).or(Some(peer.player.state().feet)),
            ControlObject::Locked => peer.locked.map(|v| v.at).or(Some(peer.player.state().feet)),
            ControlObject::Spy(target) | ControlObject::Orbit { target, .. } => {
                Some(self.peers.get(&target)?.player.state().feet)
            }
            ControlObject::Entity(_) => None,
        }
    }
    /// Where each admin's free camera is, for the `cameraImage` orb others
    /// see (`Observer` mode only: `Corpse` mode unmounts the image).
    pub fn camera_orbs(&self) -> Vec<(OwnerId, [f32; 3])> {
        self.peers
            .iter()
            .filter(|(_, p)| p.control == ControlObject::Camera)
            .filter_map(|(owner, p)| Some((*owner, p.camera?.eye)))
            .collect()
    }
    /// `serverCmdDropCameraAtPlayer`: the camera starts at the body's eye,
    /// looking where the body looks.
    pub(super) fn drop_camera_at_player(&mut self, owner: OwnerId) -> Result<()> {
        let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
        if peer.combat.alive || !peer.combat.corpse_cleared {
            let state = peer.player.state();
            peer.camera = Some(CameraView {
                eye: peer.player.eye().to_array(),
                yaw: state.yaw,
                pitch: state.pitch,
            });
        }
        peer.control = ControlObject::Camera;
        Ok(())
    }
    /// Grant an admin camera; callers own the administrator check.
    pub(super) fn set_control(&mut self, owner: OwnerId, control: ControlObject) -> Result<()> {
        if let ControlObject::Spy(target) = control {
            ensure!(target != owner, "You cannot spy on yourself");
            ensure!(self.peers.contains_key(&target), "Unknown player");
        }
        self.peers
            .get_mut(&owner)
            .context("Unknown connection")?
            .control = control;
        Ok(())
    }
    /// `setControlObject(player)`, or back to the corpse camera while dead.
    pub(super) fn return_to_body(&mut self, owner: OwnerId) -> Result<()> {
        let peer = self.peers.get_mut(&owner).context("Unknown connection")?;
        peer.control = if peer.combat.alive {
            ControlObject::Player
        } else {
            ControlObject::Corpse
        };
        Ok(())
    }
    /// A rule's `free_camera` or `orbit_point`. Taken only from the body or
    /// another rules camera, as `watch`'s frozen orbit is.
    pub(super) fn rules_camera(&mut self, owner: OwnerId, camera: RulesCamera) -> Result<()> {
        let peer = self.peers.get(&owner).context("No such player")?;
        ensure!(
            peer.control.rules_camera() || peer.control == ControlObject::Player,
            "That player is controlling something else"
        );
        let view = self.control_view(peer);
        let peer = self.peers.get_mut(&owner).context("No such player")?;
        match camera {
            RulesCamera::Free => {
                peer.camera = Some(view);
                peer.control = ControlObject::Observer;
            }
            RulesCamera::Point(point) => {
                point.validate()?;
                peer.orbit = Some(point);
                peer.control = ControlObject::Point;
            }
        }
        Ok(())
    }
    /// Keep each point camera that follows an object on that object's
    /// middle. One whose object left the world stays where it was last.
    pub(super) fn step_object_cameras(&mut self) {
        let follows: Vec<(OwnerId, bri_package_runtime::ops::ObjectRef)> = self
            .peers
            .iter()
            .filter(|(_, p)| p.control == ControlObject::Point)
            .filter_map(|(o, p)| Some((*o, p.orbit?.object?)))
            .collect();
        for (owner, object) in follows {
            let Some(at) = self.object_centre(object) else {
                continue;
            };
            if let Some(orbit) = self.peers.get_mut(&owner).and_then(|p| p.orbit.as_mut()) {
                orbit.at = at.to_array();
            }
        }
    }
    /// Whether the body has handed its moves to a camera while it can still
    /// act (a rules camera, an admin's spy): a body in that state takes no
    /// actions.
    pub(super) fn watching(&self, owner: OwnerId) -> bool {
        self.peers.get(&owner).is_some_and(|p| {
            p.combat.alive
                && (p.control.rules_camera() || matches!(p.control, ControlObject::Spy(_)))
        })
    }
    /// An Add-On's `orbit_camera` (and a rule's `watch`, its frozen kind):
    /// `owner` orbits `orbit.target`'s body, or (`None`) has their body
    /// back from the kind of camera `body` names. See [`OrbitBody`] for
    /// who may be given each kind; an admin camera or a driven entity
    /// always keeps control.
    pub(super) fn orbit_camera(
        &mut self,
        owner: OwnerId,
        body: OrbitBody,
        orbit: Option<bri_package_runtime::ops::Orbit>,
    ) -> Result<()> {
        let peer = self.peers.get(&owner).context("No such player")?;
        let acting = |c: ControlObject| {
            matches!(
                c,
                ControlObject::Orbit {
                    body: OrbitBody::Acts,
                    ..
                }
            )
        };
        let Some(orbit) = orbit else {
            let ends = match body {
                OrbitBody::Acts => acting(peer.control),
                OrbitBody::Frozen => peer.control.rules_camera(),
            };
            if ends {
                self.return_to_body(owner)?;
            }
            return Ok(());
        };
        let target = orbit.target;
        ensure!(orbit.valid(), "Invalid orbit distances");
        ensure!(self.peers.contains_key(&target), "No such player to orbit");
        let control = match body {
            OrbitBody::Acts => {
                ensure!(
                    peer.combat.alive,
                    "Only living players are given an orbit camera"
                );
                ensure!(
                    peer.control == ControlObject::Player || acting(peer.control),
                    "That player's camera is in other hands"
                );
                ensure!(target != owner, "A player cannot orbit themselves");
                ControlObject::Orbit {
                    target,
                    min: orbit.min,
                    max: orbit.max,
                    distance: orbit.distance,
                    body,
                }
            }
            OrbitBody::Frozen => {
                ensure!(
                    peer.control.rules_camera() || peer.control == ControlObject::Player,
                    "That player is controlling something else"
                );
                if target == owner && !peer.combat.alive {
                    ControlObject::Corpse
                } else {
                    ControlObject::Orbit {
                        target,
                        min: orbit.min,
                        max: orbit.max,
                        distance: orbit.distance,
                        body,
                    }
                }
            }
        };
        self.peers.get_mut(&owner).expect("checked").control = control;
        Ok(())
    }
    /// A rule's `lock_camera`: fix the player's camera at `view` looking at
    /// its target, or (`None`) hand it back to their body. Taken only from
    /// the body, another rules camera or a locked view (which keeps its
    /// source for re-locking and release); an admin camera or a driven
    /// entity always keeps control.
    pub(super) fn locked_camera(&mut self, owner: OwnerId, view: Option<LockedView>) -> Result<()> {
        let peer = self.peers.get(&owner).context("No such player")?;
        ensure!(
            peer.control.rules_camera()
                || matches!(peer.control, ControlObject::Player | ControlObject::Locked),
            "That player is controlling something else"
        );
        if let Some(view) = view {
            ensure!(view.valid(), "Invalid locked camera");
        }
        let peer = self.peers.get_mut(&owner).context("No such player")?;
        peer.control = match view {
            None => {
                peer.locked = None;
                if peer.combat.alive {
                    ControlObject::Player
                } else {
                    ControlObject::Corpse
                }
            }
            Some(view) => {
                peer.locked = Some(view);
                ControlObject::Locked
            }
        };
        Ok(())
    }
    /// Whoever watched `target` (an admin spy, an Add-On orbit) has their
    /// body back.
    pub(super) fn release_spies(&mut self, target: OwnerId) {
        let spies: Vec<_> = self
            .peers
            .iter()
            .filter(|(_, p)| {
                p.control == ControlObject::Spy(target)
                    || matches!(p.control, ControlObject::Orbit { target: t, .. } if t == target)
            })
            .map(|(owner, _)| *owner)
            .collect();
        for spy in spies {
            let _ = self.return_to_body(spy);
        }
    }
}
