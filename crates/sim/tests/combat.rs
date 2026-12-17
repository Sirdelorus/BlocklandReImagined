//! Health, death, respawn, falling damage and minigame membership through the
//! authoritative session.
use bri_minigames::Settings;
use bri_sim::{
    definitions::Definitions,
    player::MoveInput,
    session::{Command, MiniGameRequest, Notice, Session},
    simulation::Simulation,
};
use bri_world::World;
use glam::Vec3;
use rapier3d::prelude::*;

fn session() -> Session {
    let mut s = Session::new(
        Simulation::new(
            World::new("Combat".into(), "test".into(), vec![[1.0; 4]]),
            Definitions::default(),
            vec![
                ColliderBuilder::cuboid(200.0, 0.5, 200.0).translation(Vector::new(0.0, -0.5, 0.0)),
            ],
        )
        .unwrap(),
    );
    s.set_spawn_points(vec![Vec3::new(0.0, 0.05, 0.0)]).unwrap();
    s
}
fn steps(s: &mut Session, n: usize) {
    for _ in 0..n {
        s.step().unwrap();
    }
}

#[test]
fn suicide_death_message_score_and_click_respawn() {
    let mut s = session();
    let a = s
        .join("Alpha".into(), Vec3::new(-3.0, 0.05, 0.0), false)
        .unwrap();
    let b = s
        .join("Bravo".into(), Vec3::new(3.0, 0.05, 0.0), false)
        .unwrap();
    s.command(
        a,
        1,
        Command::MiniGame(MiniGameRequest::Create {
            color: 0,
            // A suicide costs nothing by default; this game charges one.
            settings: Settings {
                points_kill_self: -1,
                ..Settings::default()
            },
        }),
    )
    .unwrap();
    let game = s.minigame_views()[0].id;
    s.command(b, 1, Command::MiniGame(MiniGameRequest::Join { game }))
        .unwrap();
    assert_eq!(s.minigame_views()[0].members.len(), 2);
    assert_eq!(s.vitals()[&b].minigame, Some(game));
    // The owner hears about the new member; the joiner does not.
    let notices = s.take_private_notices();
    assert!(notices.iter().any(|(o, n)| *o == a
        && matches!(n, Notice::Chat(t) if t.contains("Bravo joined the mini-game"))));

    s.command(b, 2, Command::Suicide).unwrap();
    let vitals = s.vitals();
    assert!(!vitals[&b].alive);
    assert_eq!(vitals[&b].health, 0.0);
    assert_eq!(vitals[&b].score, -1);
    // Minigame death messages go to members only. Icons come from the
    // weapon pack's damage types, which this core-only session lacks.
    let notices = s.take_private_notices();
    assert!(
        notices
            .iter()
            .any(|(o, n)| *o == a && matches!(n, Notice::Kill(k) if k.line == "Bravo"))
    );
    assert!(s.command(b, 3, Command::Suicide).is_err());
    assert!(s.command(b, 4, Command::Respawn).is_err(), "respawn delay");
    steps(&mut s, 125);
    s.command(b, 5, Command::Respawn).unwrap();
    let vitals = s.vitals();
    assert!(vitals[&b].alive);
    assert_eq!(vitals[&b].health, 100.0);
    // Respawn relocates to the map drop point.
    let feet = s
        .motion_states()
        .into_iter()
        .find(|(p, _)| p.owner == b)
        .unwrap()
        .0
        .feet;
    assert!(Vec3::from(feet).distance(Vec3::new(0.0, 0.05, 0.0)) < 0.5);
}

#[test]
fn players_outside_minigames_cannot_be_hurt_and_falls_follow_rules() {
    let mut s = session();
    let a = s
        .join("Alpha".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    // Outside a minigame, a long fall is harmless (sandbox falling damage off).
    s.set_spawn_points(vec![Vec3::new(0.0, 80.0, 0.0)]).unwrap();
    s.command(
        a,
        1,
        Command::MiniGame(MiniGameRequest::Create {
            color: 3,
            settings: Settings::default(),
        }),
    )
    .unwrap();
    // Creating the game respawned Alpha at the high drop point. Feed idle
    // inputs so the motor runs every tick like a connected client.
    for sequence in 1..=600 {
        s.movement(a, sequence, MoveInput::default()).unwrap();
        s.step().unwrap();
        if !s.is_alive(a) {
            break;
        }
    }
    assert!(!s.is_alive(a), "an 80 unit fall kills inside a minigame");
    let chat = s.take_private_notices();
    assert!(
        chat.iter()
            .any(|(_, n)| matches!(n, Notice::Kill(k) if k.line == "Alpha"))
    );

    // Outside a mini-game the host's Falling Damage decides; with it off,
    // leaving the minigame (after respawning) makes the same fall harmless.
    s.set_server_settings(bri_admin::ServerSettings {
        falling_damage: false,
        ..Default::default()
    })
    .unwrap();
    steps(&mut s, 130);
    s.command(a, 2, Command::Respawn).unwrap();
    s.take_private_notices();
    s.command(a, 3, Command::MiniGame(MiniGameRequest::End))
        .unwrap();
    assert!(s.minigame_views().is_empty());
    assert!(s.take_private_notices().iter().any(
        |(o, n)| *o == a && matches!(n, Notice::Chat(t) if t.ends_with("The mini-game ended."))
    ));
    let mut sequence = 1000;
    for _ in 0..600 {
        sequence += 1;
        s.movement(a, sequence, MoveInput::default()).unwrap();
        s.step().unwrap();
    }
    assert!(s.is_alive(a));
    assert_eq!(s.vitals()[&a].health, 100.0);
}

#[test]
fn falls_outside_minigames_follow_the_hosts_falling_damage() {
    // v20's server/defaults.cs turns $Pref::Server::FallingDamage on.
    for (on, survives) in [(true, false), (false, true)] {
        let mut s = session();
        s.set_server_settings(bri_admin::ServerSettings {
            falling_damage: on,
            ..Default::default()
        })
        .unwrap();
        let a = s
            .join("Alpha".into(), Vec3::new(0.0, 80.0, 0.0), false)
            .unwrap();
        for sequence in 1..=600 {
            s.movement(a, sequence, MoveInput::default()).unwrap();
            s.step().unwrap();
        }
        assert_eq!(s.is_alive(a), survives, "Falling Damage {on}");
    }
}

#[test]
fn horses_take_no_falling_damage_below_their_min_impact_speed() {
    // HorseArmor's `minImpactSpeed` is 250, so the engine never raises
    // `onImpact` for a fall that kills a Standard Player.
    let mut s = session();
    let a = s
        .join("Alpha".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    s.set_spawn_points(vec![Vec3::new(0.0, 80.0, 0.0)]).unwrap();
    let settings = Settings {
        player_type: bri_sim::player_types::PlayerType::Horse.id().into(),
        ..Settings::default()
    };
    s.command(
        a,
        1,
        Command::MiniGame(MiniGameRequest::Create { color: 3, settings }),
    )
    .unwrap();
    for sequence in 1..=600 {
        s.movement(a, sequence, MoveInput::default()).unwrap();
        s.step().unwrap();
    }
    assert!(s.is_alive(a));
    assert_eq!(s.vitals()[&a].health, 250.0);
}

#[test]
fn minigame_owner_controls_and_invitations() {
    let mut s = session();
    let a = s
        .join("Alpha".into(), Vec3::new(-3.0, 0.05, 0.0), false)
        .unwrap();
    let b = s
        .join("Bravo".into(), Vec3::new(3.0, 0.05, 0.0), false)
        .unwrap();
    let settings = Settings {
        invite_only: true,
        ..Settings::default()
    };
    s.command(
        a,
        1,
        Command::MiniGame(MiniGameRequest::Create { color: 1, settings }),
    )
    .unwrap();
    let game = s.minigame_views()[0].id;
    let err = s
        .command(b, 1, Command::MiniGame(MiniGameRequest::Join { game }))
        .unwrap_err();
    assert!(err.to_string().contains("invite only"));
    s.command(
        a,
        2,
        Command::MiniGame(MiniGameRequest::Invite { target: b }),
    )
    .unwrap();
    assert_eq!(s.vitals()[&b].invite, Some(game));
    assert!(
        s.take_private_notices().iter().any(|(o, n)| *o == b
            && matches!(n, Notice::Invite { owner_name, .. } if owner_name == "Alpha"))
    );
    s.command(b, 2, Command::MiniGame(MiniGameRequest::Accept { game }))
        .unwrap();
    assert_eq!(s.minigame_views()[0].members.len(), 2);
    // Only the owner can reset; the member cannot.
    assert!(
        s.command(b, 3, Command::MiniGame(MiniGameRequest::Reset))
            .is_err()
    );
    s.command(a, 3, Command::MiniGame(MiniGameRequest::Kick { target: b }))
        .unwrap();
    assert_eq!(s.vitals()[&b].minigame, None);
    s.command(a, 4, Command::ToggleLight).unwrap();
    assert!(s.vitals()[&a].light);
    s.command(a, 5, Command::Emote("love".into())).unwrap();
    assert!(s.command(a, 6, Command::Emote("dance".into())).is_err());
}

/// `Player::emote`'s spam check: emotes under a second apart count, more
/// than five counted are dropped, and only ten quiet seconds forgive
/// them. Sitting is not an emote image and is never dropped.
#[test]
fn quick_emotes_past_five_are_dropped_until_ten_quiet_seconds() {
    use bri_sim::presentation::CueKind;
    let mut s = session();
    let a = s
        .join("Alpha".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    steps(&mut s, 5);
    let mut seq = 0;
    let mut emote = |s: &mut Session, times: usize| {
        s.take_cues();
        for _ in 0..times {
            seq += 1;
            s.command(a, seq, Command::Emote("love".into())).unwrap();
        }
        s.take_cues()
            .iter()
            .filter(|c| matches!(&c.kind, CueKind::Emote { actor, name } if *actor == a && name == "love"))
            .count()
    };
    assert_eq!(emote(&mut s, 8), 6);
    // Five seconds on the count still stands; the dropped ones did not
    // move the last emote's time on.
    steps(&mut s, 600);
    assert_eq!(emote(&mut s, 1), 0);
    steps(&mut s, 700);
    assert_eq!(emote(&mut s, 1), 1);
}

#[test]
fn minigame_loadout_may_repeat_an_item_like_v20() {
    let mut s = session();
    let a = s
        .join("Alpha".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    let hammer = Some("v20.weapon.hammeritem".to_string());
    let settings = Settings {
        loadout: [hammer.clone(), hammer.clone(), None, None, None],
        ..Settings::default()
    };
    s.command(
        a,
        1,
        Command::MiniGame(MiniGameRequest::Create { color: 0, settings }),
    )
    .unwrap();
    s.command(a, 2, Command::Suicide).unwrap();
    steps(&mut s, 200);
    s.command(a, 3, Command::Respawn).unwrap();
    assert!(s.vitals()[&a].alive);
    let slots = &s.tool_inventories()[&a].slots;
    assert_eq!(slots[0], hammer);
    assert_eq!(slots[1], hammer);
}

#[test]
fn add_on_blasts_obey_the_minigame_like_weapon_blasts() {
    let mut s = session();
    let a = s
        .join("Alpha".into(), Vec3::new(0.0, 0.05, 0.0), true)
        .unwrap();
    let b = s
        .join("Bravo".into(), Vec3::new(20.0, 0.05, 0.0), true)
        .unwrap();
    steps(&mut s, 30);
    s.command(
        a,
        1,
        Command::MiniGame(MiniGameRequest::Create {
            color: 0,
            settings: Settings::default(),
        }),
    )
    .unwrap();
    // Past spawn protection.
    steps(&mut s, 320);
    let at = |s: &Session, owner| {
        let (state, _) = s
            .motion_states()
            .into_iter()
            .find(|(p, _)| p.owner == owner)
            .unwrap();
        Vec3::from(state.feet) + Vec3::Y
    };
    // Alpha's minigame keeps Bravo, outside it, out of Alpha's blasts.
    s.explode(at(&s, b), 4.0, 50.0, 0.0, None, 0.0, None, "test", Some(a))
        .unwrap();
    assert_eq!(s.vitals()[&b].health, 100.0);
    // A blast nobody set off still hurts.
    s.explode(at(&s, b), 4.0, 50.0, 0.0, None, 0.0, None, "test", None)
        .unwrap();
    assert!(s.vitals()[&b].health < 100.0);
}

#[test]
fn admin_drop_at_camera_costs_a_point_and_respawns_at_once_in_minigames() {
    let mut s = session();
    let a = s
        .join("Admin".into(), Vec3::new(0.0, 0.05, 0.0), true)
        .unwrap();
    s.command(
        a,
        1,
        Command::MiniGame(MiniGameRequest::Create {
            color: 0,
            settings: Settings::default(),
        }),
    )
    .unwrap();
    steps(&mut s, 10);
    s.command(a, 2, Command::DropPlayerAtCamera(None)).unwrap();
    assert_eq!(
        s.vitals()[&a].score,
        -1,
        "serverCmdDropPlayerAtCamera: incScore(-1)"
    );
    s.command(a, 3, Command::Suicide).unwrap();
    assert!(!s.is_alive(a));
    // `spawnPlayer` directly: no waiting out the minigame respawn time, and
    // no point lost for the respawn itself.
    let score = s.vitals()[&a].score;
    s.command(a, 4, Command::DropPlayerAtCamera(None)).unwrap();
    assert!(s.is_alive(a));
    assert_eq!(s.vitals()[&a].score, score);
}

#[test]
fn anyone_may_ask_for_the_brick_count() {
    let mut s = session();
    let a = s
        .join("Alpha".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    s.take_private_notices();
    // `/brickCount` names no Add-On and no Add-On declares it.
    let typed = Command::Package(bri_sim::session::PackageCommand {
        package: String::new(),
        command: "brickCount".into(),
        args: vec![],
    });
    s.command(a, 1, typed).unwrap();
    let told = s.take_private_notices();
    assert!(
        told.iter()
            .any(|(o, n)| *o == a && matches!(n, Notice::Chat(t) if t == "0 bricks")),
        "{told:?}"
    );
}

/// `serverCmdLight` mounts its fxLight on the player object, and a corpse is
/// that object: the respawned body starts without a light.
#[test]
fn a_respawned_body_starts_without_its_light() {
    let mut s = session();
    let a = s
        .join("Alpha".into(), Vec3::new(0.0, 0.05, 0.0), false)
        .unwrap();
    s.command(a, 1, Command::ToggleLight).unwrap();
    assert!(s.vitals()[&a].light);
    s.command(a, 2, Command::Suicide).unwrap();
    steps(&mut s, 200);
    s.command(a, 3, Command::Respawn).unwrap();
    assert!(s.vitals()[&a].alive);
    assert!(!s.vitals()[&a].light);
}

#[test]
fn fall_harm_predicts_the_fall_rule_without_hurting() {
    // The harm a bot reads for a landing is the fall rule step_combat
    // applies: too soft hurts nothing, a hard landing hurts by its speed,
    // and with the host's Falling Damage off nothing hurts.
    for on in [true, false] {
        let mut s = session();
        s.set_server_settings(bri_admin::ServerSettings {
            falling_damage: on,
            ..Default::default()
        })
        .unwrap();
        let a = s
            .join("Alpha".into(), Vec3::new(0.0, 0.05, 0.0), false)
            .unwrap();
        assert_eq!(s.fall_harm(a, Vec3::new(0.0, -1.0, 0.0)), 0.0);
        let hard = s.fall_harm(a, Vec3::new(0.0, -40.0, 0.0));
        if on {
            assert!(hard > 0.0, "a 40 unit/s landing hurts");
        } else {
            assert_eq!(hard, 0.0, "Falling Damage off");
        }
        assert_eq!(s.vitals()[&a].health, 100.0, "asking hurts nobody");
    }
}

/// A game's spawn protection spares a new body from harm for its time; a
/// game can turn it off.
#[test]
fn spawn_protection_follows_the_game_and_can_be_off() {
    for (protection_ms, spared) in [(2500, true), (0, false)] {
        let mut s = session();
        let a = s
            .join("Alpha".into(), Vec3::new(0.0, 0.05, 0.0), true)
            .unwrap();
        steps(&mut s, 30);
        let settings = Settings {
            spawn_protection_ms: protection_ms,
            ..Settings::default()
        };
        s.command(
            a,
            1,
            Command::MiniGame(MiniGameRequest::Create { color: 0, settings }),
        )
        .unwrap();
        steps(&mut s, 2);
        let (state, _) = s
            .motion_states()
            .into_iter()
            .find(|(p, _)| p.owner == a)
            .unwrap();
        let at = Vec3::from(state.feet) + Vec3::Y;
        s.explode(at, 4.0, 50.0, 0.0, None, 0.0, None, "test", None)
            .unwrap();
        assert_eq!(s.vitals()[&a].health == 100.0, spared, "{protection_ms} ms");
    }
}

/// A death in a game reaches its members as a kill-feed line naming the
/// victim, and leaves a death pose (an undirected blast names no side).
#[test]
fn a_game_death_is_a_kill_notice_with_its_side() {
    let mut s = session();
    let a = s
        .join("Alpha".into(), Vec3::new(0.0, 0.05, 0.0), true)
        .unwrap();
    steps(&mut s, 30);
    let settings = Settings {
        spawn_protection_ms: 0,
        ..Settings::default()
    };
    s.command(
        a,
        1,
        Command::MiniGame(MiniGameRequest::Create { color: 0, settings }),
    )
    .unwrap();
    steps(&mut s, 2);
    s.take_private_notices();
    let (state, _) = s
        .motion_states()
        .into_iter()
        .find(|(p, _)| p.owner == a)
        .unwrap();
    let at = Vec3::from(state.feet) + Vec3::Y;
    s.explode(at, 4.0, 500.0, 0.0, None, 0.0, None, "test", None)
        .unwrap();
    steps(&mut s, 1);
    assert!(!s.vitals()[&a].alive);
    let kills: Vec<_> = s
        .take_private_notices()
        .into_iter()
        .filter_map(|(o, n)| match n {
            Notice::Kill(k) if o == a => Some(k),
            _ => None,
        })
        .collect();
    assert_eq!(kills.len(), 1, "{kills:?}");
    assert_eq!(
        (kills[0].victim, kills[0].victim_name.as_str()),
        (a, "Alpha")
    );
    let death = s.vitals()[&a].death.expect("a death pose");
    assert_eq!(death.from, None);
}

/// A blast with a cone hurts only what lies in it: the back-blast behind
/// a launcher hurts the one standing behind, not the one in front.
#[test]
fn a_blast_with_a_cone_hurts_only_what_is_inside_it() {
    let mut s = session();
    let behind = s
        .join("Behind".into(), Vec3::new(-10.0, 0.05, 0.0), true)
        .unwrap();
    let ahead = s
        .join("Ahead".into(), Vec3::new(10.0, 0.05, 0.0), true)
        .unwrap();
    // Past spawn protection.
    steps(&mut s, 320);
    let centre = Vec3::new(0.0, 1.05, 0.0);
    s.explode(
        centre,
        20.0,
        50.0,
        0.0,
        None,
        0.0,
        Some((Vec3::NEG_X, 0.85)),
        "test",
        None,
    )
    .unwrap();
    assert!(s.vitals()[&behind].health < 100.0, "inside the cone");
    assert_eq!(s.vitals()[&ahead].health, 100.0, "outside the cone");
}

/// A killing blow hitting for at least twice the body's max health rides
/// `Vitals::gib` — the Add-On ragdoll comes apart — while health alone
/// cannot tell the story (a 250 on 20 and a 20 on 20 both arrive as 20 to
/// 0). A lesser killing blow leaves the body lying whole, and a respawn
/// starts clean.
#[test]
fn a_killing_blow_of_at_least_twice_the_max_health_rides_vitals_gib() {
    let mut s = session();
    let a = s
        .join("Alpha".into(), Vec3::new(0.0, 0.05, 0.0), true)
        .unwrap();
    // Past spawn protection.
    steps(&mut s, 320);
    let feet = |s: &Session, owner| {
        let (state, _) = s
            .motion_states()
            .into_iter()
            .find(|(p, _)| p.owner == owner)
            .unwrap();
        Vec3::from(state.feet) + Vec3::Y
    };
    assert!(!s.vitals()[&a].gib, "a living body carries no verdict");
    // Point blank a blast lands full damage: 150 finishes 100 health but
    // stays under twice it — the ragdoll lies down whole.
    s.explode(feet(&s, a), 4.0, 150.0, 0.0, None, 0.0, None, "test", None)
        .unwrap();
    assert!(!s.vitals()[&a].alive);
    assert!(!s.vitals()[&a].gib, "150 on 100 is not twice the max");
    // The respawn starts clean, and a blow over twice the max takes the
    // body apart.
    steps(&mut s, 125);
    s.command(a, 1, Command::Respawn).unwrap();
    let vitals = s.vitals();
    assert!(vitals[&a].alive);
    assert!(!vitals[&a].gib, "a respawn starts clean");
    // Clear the respawn's spawn protection (2.5 s ≈ 300 ticks at 120 Hz)
    // so the next blow can kill.
    steps(&mut s, 320);
    s.explode(feet(&s, a), 4.0, 500.0, 0.0, None, 0.0, None, "test", None)
        .unwrap();
    let vitals = s.vitals();
    assert!(!vitals[&a].alive);
    assert!(vitals[&a].gib, "500 on 100 takes the body apart");
}
