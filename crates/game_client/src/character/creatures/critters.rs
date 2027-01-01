//! The critters near the player, drawn ([`crate::critters`], ADR 0103) by the looks of creatures, from the same kits: one
//! without a look, or whose model does not load, is not drawn at all.

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_content::critters::CRAWL;
use game_protocol::{ActName, MoveInput};
use game_sim::{BodyState, PlayerState};
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};

use super::gives::Gives;
use super::{CreatureInWorld, IN_A_FRAME, Kit, ShownCreatures, Workshop, dress};
use crate::character::animation::{CreatureMoves, OneOfAKind};
use crate::critters::{Critters, Shown};
use crate::units::BLOCKS_PER_SECOND_PER_UNIT;

/// How far from where it is held its light is taken, on the side it is on, in blocks.
const LIT_BY: f32 = 0.1;
/// The smallest one is drawn, as a share of itself: nothing has no sides to light.
const SMALLEST: f32 = 0.02;

/// Its body as the clips are picked from it: a critter has none of its own.
fn moves(one: &Shown<'_>) -> CreatureMoves {
    // A float past the range saturates.
    let units = |v: Vec3, by: f32| {
        let [x, y, z] = (v * by).to_array().map(|part| part as i32);
        SubBlockPos::new(x, y, z)
    };
    let mut state = PlayerState {
        pos: units(one.at, SUB_BLOCK_UNITS as f32),
        ..PlayerState::default()
    };
    if one.flies {
        state.vel = units(one.vel, 1.0 / BLOCKS_PER_SECOND_PER_UNIT);
        state.movement.prev_buttons |= MoveInput::FLY;
    } else {
        // It crawls slower than any walk: an act, not steps.
        state.movement.on_ground = true;
    }
    CreatureMoves {
        state,
        body: BodyState::default(),
        act: one.crawls.then(|| ActName::new(CRAWL)).flatten(),
        faces: None,
    }
}

fn place(one: &Shown<'_>) -> Transform {
    Transform {
        translation: one.at,
        rotation: Quat::from_rotation_y(one.yaw),
        scale: Vec3::splat(one.size.max(SMALLEST)),
    }
}

/// Makes and removes their entities, places and turns them.
pub(super) fn draw(
    critters: Res<'_, Critters>,
    mut shown: ResMut<'_, ShownCreatures>,
    mut workshop: Workshop<'_>,
    mut places: Query<'_, '_, (&mut Transform, &mut CreatureMoves), With<CreatureInWorld>>,
    mut commands: Commands<'_, '_>,
) {
    let ShownCreatures {
        kits,
        imported,
        critters: all,
        emptied,
        ..
    } = &mut *shown;
    // Counted down by those that live.
    if *emptied > 0 {
        return;
    }
    let mut still = HashMap::with_capacity(all.len());
    let mut made = 0;
    for one in critters.shown() {
        if let Some(root) = all.remove(&one.id) {
            // Not there yet in the frame after it is made.
            if let Ok((mut placed, mut moved)) = places.get_mut(root) {
                *placed = place(&one);
                *moved = moves(&one);
            }
            still.insert(one.id, root);
            continue;
        }
        if made == IN_A_FRAME {
            continue;
        }
        let kit = workshop.kit((one.look, BodyState::default()), kits, imported);
        if !matches!(kit, Kit::Model(..)) {
            continue;
        }
        made += 1;
        let look = workshop.looks.0.get(one.look.as_str());
        let size = look.map_or(1.0, |look| look.size(one.own));
        let coat = look.and_then(|look| look.coat(one.own));
        let eyes = if one.hangs { -LIT_BY } else { LIT_BY };
        let root = commands
            .spawn((
                place(&one),
                Visibility::default(),
                CreatureInWorld { eyes },
                moves(&one),
                Gives::new(one.look.clone(), size),
            ))
            .id();
        let like = OneOfAKind { own: one.own, size };
        dress(&mut commands, (root, root), kit, (one.look, coat, like));
        still.insert(one.id, root);
    }
    for (_, gone) in std::mem::replace(all, still) {
        commands.entity(gone).try_despawn();
    }
}

#[cfg(test)]
mod tests {
    use game_protocol::CreatureName;

    use super::*;

    /// What it does is told to the clips by a body that flies, crawls or rests.
    #[test]
    fn its_clips_follow_what_it_does() {
        let look = CreatureName::new("t:it").unwrap();
        let rests = Shown {
            id: 1,
            own: 0,
            look: &look,
            at: Vec3::new(1.0, 2.0, 3.0),
            vel: Vec3::X * 2.0,
            yaw: 0.0,
            size: 0.0,
            flies: false,
            crawls: false,
            hangs: false,
        };
        assert!(place(&rests).scale.x > 0.0);
        let still = moves(&rests);
        assert!(still.state.movement.on_ground && still.act.is_none());
        assert_eq!(still.state.vel, SubBlockPos::default());
        let crawls = Shown {
            crawls: true,
            ..rests
        };
        assert_eq!(moves(&crawls).act.unwrap().as_str(), CRAWL);
        let flies = Shown {
            flies: true,
            ..rests
        };
        let flown = moves(&flies);
        assert!(!flown.state.movement.on_ground && flown.state.movement.flying());
        // Two blocks a second.
        assert_eq!(flown.state.vel.x, 2 * SUB_BLOCK_UNITS / 30);
    }
}
