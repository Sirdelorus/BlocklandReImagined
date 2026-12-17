// A Blockhead-shaped skeleton for Ragdoll tests, shared with the client
// crate's (`crates/client/src/addon_physics.rs`, through `include!`).
use bri_client_sandbox::world::{Rig, Skeleton};
use std::sync::Arc;

/// A Blockhead-shaped test rig standing at `feet`: a root at the feet, a
/// hip, torso, head, arms with hands and legs, each part on its own node.
pub fn blockhead(feet: [f32; 3]) -> Skeleton {
    blockhead_with(feet, false)
}

/// The same rig wearing a hat: a `Hat` node over the head carrying a
/// box, declared as the `helmet` part and as the Skeleton's hat — for
/// tests of a ragdoll taking the hat off the head as it comes apart.
pub fn blockhead_hatted(feet: [f32; 3]) -> Skeleton {
    blockhead_with(feet, true)
}

fn blockhead_with(feet: [f32; 3], hatted: bool) -> Skeleton {
    let nodes = [
        ("Root", -1, [0.0, 0.0, 0.0], None),
        (
            "Hip",
            0,
            [0.0, 1.0, 0.0],
            Some(([-0.5, -0.3, -0.25], [0.5, 0.2, 0.25])),
        ),
        (
            "Torso",
            1,
            [0.0, 0.3, 0.0],
            Some(([-0.5, 0.0, -0.25], [0.5, 1.0, 0.25])),
        ),
        (
            "Head",
            2,
            [0.0, 1.0, 0.0],
            Some(([-0.4, 0.0, -0.4], [0.4, 0.8, 0.4])),
        ),
        (
            "RightArm",
            2,
            [0.6, 0.9, 0.0],
            Some(([-0.1, -0.8, -0.2], [0.2, 0.1, 0.2])),
        ),
        (
            "LeftArm",
            2,
            [-0.6, 0.9, 0.0],
            Some(([-0.2, -0.8, -0.2], [0.1, 0.1, 0.2])),
        ),
        (
            "RightHand",
            4,
            [0.0, -0.8, 0.0],
            Some(([-0.1, -0.3, -0.1], [0.1, 0.0, 0.1])),
        ),
        (
            "LeftHand",
            5,
            [0.0, -0.8, 0.0],
            Some(([-0.1, -0.3, -0.1], [0.1, 0.0, 0.1])),
        ),
        (
            "RightLeg",
            1,
            [0.25, -0.3, 0.0],
            Some(([-0.2, -0.7, -0.25], [0.2, 0.0, 0.25])),
        ),
        (
            "LeftLeg",
            1,
            [-0.25, -0.3, 0.0],
            Some(([-0.2, -0.7, -0.25], [0.2, 0.0, 0.25])),
        ),
        ("Eye", 3, [0.0, 0.5, -0.3], None),
    ];
    let mut parts: Vec<(&str, u32)> = vec![
        ("pants", 1),
        ("chest", 2),
        ("femchest", 2),
        ("headskin", 3),
        ("rarm", 4),
        ("larm", 5),
        ("rhand", 6),
        ("lhand", 7),
        ("rshoe", 8),
        ("lshoe", 9),
    ];
    // A rig node as written below: name, parent (-1 at the root), the
    // node's offset from its parent, and what is drawn on it.
    type Node = (&'static str, i32, [f32; 3], Option<([f32; 3], [f32; 3])>);
    let mut all: Vec<Node> = nodes.to_vec();
    // The hat box over the head on its own node, a part like any other.
    let hat = hatted.then(|| {
        let node = all.len();
        all.push((
            "Hat",
            3,
            [0.0, 0.9, 0.0],
            Some(([-0.45, -0.1, -0.45], [0.45, 0.3, 0.45])),
        ));
        parts.push(("helmet", node as u32));
        node
    });
    let mut world = Vec::new();
    for (_, parent, local, _) in &all {
        let base = if *parent < 0 {
            glam::Vec3::from(feet)
        } else {
            world[*parent as usize]
        };
        world.push(base + glam::Vec3::from(*local));
    }
    Skeleton {
        rig: Arc::new(Rig {
            names: all.iter().map(|n| n.0.to_string()).collect(),
            parents: all.iter().map(|n| n.1).collect(),
            parts: parts.iter().map(|(n, i)| (n.to_string(), *i)).collect(),
        }),
        nodes: world
            .iter()
            .map(|p| glam::Mat4::from_translation(*p).to_cols_array())
            .collect(),
        bounds: Arc::new(all.iter().map(|n| n.3.map(|(a, b)| [a, b])).collect()),
        hat,
    }
}
