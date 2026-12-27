//! The stacks that lie in the world, drawn and heard ([`crate::lying`], ADR 0091): each item as the hand
//! holds it, by the same meshes ([`Drawn`]), upright, turning and going up and down over the ground, in as many
//! copies as its stack is large. What the packs say of all that is a [`LyingLook`]: `assets/ui/lying.ron`, and
//! `ground` in an item's own look.
//!
//! An entity for each stack drawn, the nearest first ([`LyingSettings`]), its copies under it.

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_content::item_looks::ItemDrawn;
use game_content::lying_looks::LyingLook;
use game_protocol::LyingId;
use game_sim::Items;
use game_voxel::ItemTypeId;

use super::super::light::ItemInWorld;
use super::shape::PICTURE_MIDDLE;
use super::{Drawn, ItemLooks, Workshop, place, put};
use crate::lying::{Lying, LyingDid, LyingSettings};
use crate::particles::Starts;
use crate::particles::pool::{Place, Start};
use crate::sounds::voices::{Play, Plays};

/// Where each copy is from the first, times how far apart they are.
const COPIES: [[f32; 3]; 8] = [
    [0.0, 0.0, 0.0],
    [0.9, 0.5, 0.6],
    [-0.8, 0.9, -0.5],
    [0.4, 1.3, -0.9],
    [-0.6, -0.2, 0.9],
    [1.0, 1.6, -0.2],
    [-1.0, 0.4, 0.3],
    [0.1, 1.9, 0.7],
];
/// The most stacks whose entities are made in a frame: many may come at once.
const IN_A_FRAME: usize = 24;
/// How small what flies to who takes it is as it gets there.
const TAKEN_SIZE: f32 = 0.35;

/// What draws one stack.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Of {
    Lies(LyingId),
    Flies(u32),
}

/// One stack as it was last drawn.
#[derive(Debug)]
struct Shown {
    root: Entity,
    kind: ItemTypeId,
    copies: usize,
}

/// The stacks drawn, and what each kind looks like on the ground.
#[derive(Resource, Default, Debug)]
pub(super) struct ShownLying {
    stacks: HashMap<Of, Shown>,
    looks: HashMap<ItemTypeId, OnTheGround>,
}

/// An item on the ground: what the packs say of it, and what it is drawn from.
#[derive(Clone, Debug)]
struct OnTheGround {
    look: LyingLook,
    drawn: DrawnAs,
}

/// What an item is drawn from, for where its middle is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DrawnAs {
    Upright,
    Block,
}

impl OnTheGround {
    fn new(kind: ItemTypeId, items: &Items, looks: &ItemLooks) -> Option<Self> {
        let item = items.0.get(kind)?;
        let look = looks.0.looks.get(&item.name);
        let drawn = match look.map(|look| &look.drawn) {
            Some(ItemDrawn::Model(_) | ItemDrawn::Picture(_)) => DrawnAs::Upright,
            Some(ItemDrawn::Block) | None => DrawnAs::Block,
        };
        let own = look.map(|look| &look.ground);
        Some(Self {
            look: looks.0.lying.of(own, drawn == DrawnAs::Block),
            drawn,
        })
    }

    fn size(&self) -> f32 {
        self.look.size.unwrap_or(0.5)
    }

    /// The copy `number` in the space of the stack, whose origin is the middle of the first one.
    fn copy(&self, number: usize) -> Transform {
        let apart = self.look.apart.unwrap_or(0.0);
        let beside = COPIES.get(number).copied().unwrap_or_default();
        let own = super::Held {
            turn: self.look.turn.unwrap_or_default(),
            offset: self.look.offset.unwrap_or_default(),
            size: self.size(),
        };
        let mut at = place(game_content::item_looks::HandPlace::default(), own);
        let middle = match self.drawn {
            DrawnAs::Upright => PICTURE_MIDDLE,
            DrawnAs::Block => Vec3::ZERO,
        };
        at.translation += Vec3::from(beside) * apart - at.rotation * (middle * at.scale);
        at
    }

    /// The stack on the ground at `feet`, `at_s` seconds after the start; `phase`: a share of a turn that
    /// differs from one stack to the next.
    fn root(&self, feet: Vec3, at_s: f32, phase: f32) -> Transform {
        let round = |every_s: Option<f32>| match every_s {
            Some(every_s) if every_s > 0.0 => (at_s / every_s + phase).fract(),
            _ => phase,
        };
        let turned = round(self.look.turn_s) * std::f32::consts::TAU;
        let bob = self.look.bob.unwrap_or(0.0);
        // From 0 up: it never goes into the ground.
        let risen = bob * (0.5 - 0.5 * (round(self.look.bob_s) * std::f32::consts::TAU).cos());
        let height = self.look.lift.unwrap_or(0.0) + self.size() / 2.0 + risen;
        Transform::from_translation(feet + Vec3::Y * height)
            .with_rotation(Quat::from_rotation_y(turned))
    }
}

/// One stack to draw in this frame.
struct Wanted {
    of: Of,
    kind: ItemTypeId,
    count: u16,
    feet: Vec3,
    /// How far it is on its way to who takes it, 0 to 1, and where that is.
    flies: Option<(f32, Vec3)>,
}

/// Draws the nearest stacks: makes and removes their entities, and places them.
pub(super) fn draw_lying(
    (time, settings, items): (
        Res<'_, Time>,
        Res<'_, LyingSettings>,
        Option<Res<'_, Items>>,
    ),
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    (mut lying, mut shown, mut drawn): (
        ResMut<'_, Lying>,
        ResMut<'_, ShownLying>,
        ResMut<'_, Drawn>,
    ),
    mut workshop: Workshop<'_>,
    mut places: Query<'_, '_, &mut Transform, With<ItemInWorld>>,
    mut commands: Commands<'_, '_>,
) {
    let shown = &mut *shown;
    let camera = cameras.iter().next().map(GlobalTransform::translation);
    // What they are drawn from is another: all again, once nothing of it is held.
    let (Some(items), Some(eye), 0) = (items, camera, drawn.emptied) else {
        shown.looks.clear();
        for (_, gone) in shown.stacks.drain() {
            commands.entity(gone.root).try_despawn();
        }
        return;
    };
    let looks = &mut shown.looks;
    let kinds = lying.drawn().map(|(_, lies, _)| lies.kind);
    let kinds = kinds.chain(lying.flying().map(|(_, flies)| flies.kind));
    for kind in kinds {
        if !looks.contains_key(&kind)
            && let Some(found) = OnTheGround::new(kind, &items, &workshop.looks)
        {
            looks.insert(kind, found);
        }
    }
    let taken_s = |kind| {
        let look = looks.get(&kind);
        look.and_then(|one| one.look.taken_s).unwrap_or(0.0)
    };
    lying.arrive(taken_s);
    let mut wanted: Vec<Wanted> = lying
        .drawn()
        .map(|(id, lies, feet)| Wanted {
            of: Of::Lies(id),
            kind: lies.kind,
            count: lies.count,
            feet,
            flies: None,
        })
        .chain(lying.flying().map(|(number, flies)| Wanted {
            of: Of::Flies(number),
            kind: flies.kind,
            count: flies.count,
            feet: flies.from,
            // Not there yet, so it takes some time.
            flies: Some((flies.since_s / taken_s(flies.kind), flies.to)),
        }))
        .filter(|one| one.feet.distance_squared(eye) <= settings.distance * settings.distance)
        .collect();
    if wanted.len() > settings.most {
        let far = |one: &Wanted| one.feet.distance_squared(eye);
        wanted.select_nth_unstable_by(settings.most, |one, other| far(one).total_cmp(&far(other)));
        wanted.truncate(settings.most);
    }

    let mut still: HashMap<Of, Shown> = HashMap::with_capacity(wanted.len());
    let mut made = 0;
    for one in wanted {
        let Some(ground) = looks.get(&one.kind) else {
            continue;
        };
        let copies = ground.look.copies_of(one.count);
        let mut root = ground.root(one.feet, time.elapsed_secs(), phase(one.of));
        if let Some((gone, to)) = one.flies {
            // Slowly at first.
            root.translation = root.translation.lerp(to, gone * gone);
            root.scale = Vec3::splat(1.0 + (TAKEN_SIZE - 1.0) * gone);
        }
        let before = shown.stacks.remove(&one.of);
        if let Some(before) = before {
            if before.kind == one.kind && before.copies == copies {
                // Not there yet in the frame after it is made.
                if let Ok(mut place) = places.get_mut(before.root) {
                    *place = root;
                }
                still.insert(one.of, before);
                continue;
            }
            commands.entity(before.root).try_despawn();
        }
        if made == IN_A_FRAME {
            continue;
        }
        let built = drawn.items.entry(one.kind).or_insert_with(|| {
            let built = workshop.build(one.kind);
            if built.is_none() {
                debug!("{:?} has no look: nothing is drawn of it", one.kind);
            }
            built
        });
        let Some((look, _)) = built.clone() else {
            continue;
        };
        made += 1;
        let entity = commands
            .spawn((root, Visibility::default(), ItemInWorld))
            .id();
        for number in 0..copies {
            put(
                &mut commands,
                entity,
                entity,
                look.clone(),
                ground.copy(number),
            );
        }
        let now = Shown {
            root: entity,
            kind: one.kind,
            copies,
        };
        still.insert(one.of, now);
    }
    for (_, gone) in std::mem::replace(&mut shown.stacks, still) {
        commands.entity(gone.root).try_despawn();
    }
}

/// A share of a turn for `of`: stacks side by side do not turn together.
fn phase(of: Of) -> f32 {
    let (Of::Lies(LyingId(number)) | Of::Flies(number)) = of;
    // Its bits spread by the golden ratio, then one of 65,536 shares.
    let spread = number.wrapping_mul(0x9E37_79B9) >> 16;
    spread as f32 / 65_536.0
}

/// Starts the sounds and the particles of what happened to stacks.
pub(super) fn give(
    lying: Res<'_, Lying>,
    shown: Res<'_, ShownLying>,
    (sounds, particles): (
        Res<'_, crate::sounds::looks::Looks>,
        Res<'_, crate::particles::looks::Looks>,
    ),
    (mut plays, mut starts): (ResMut<'_, Plays>, ResMut<'_, Starts>),
) {
    for one in &lying.happened {
        let Some(ground) = shown.looks.get(&one.kind) else {
            continue;
        };
        let look = &ground.look;
        let moment = match one.did {
            LyingDid::Comes => &look.comes,
            LyingDid::Lands => &look.lands,
            LyingDid::Taken => &look.taken,
            LyingDid::Destroyed => &look.destroyed,
        };
        let Some(moment) = moment else { continue };
        for name in &moment.sounds {
            match sounds.0.sounds.get(name) {
                Some(sound) => plays.push(Play::at(sound, one.at)),
                None => {
                    debug!("a stack on the ground asks for the sound `{name}`, which is not here");
                }
            }
        }
        for name in &moment.particles {
            match particles.particles.effects.get(name) {
                Some(effect) => starts.push(Start::new(effect, Place::point(one.at), None)),
                None => debug!("a stack on the ground asks for `{name}`, which is not here"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ground(drawn: DrawnAs, look: LyingLook) -> OnTheGround {
        OnTheGround { look, drawn }
    }

    /// Whatever way it is turned, the middle of what is drawn is over the middle of the stack.
    #[test]
    fn it_turns_about_its_own_middle() {
        for (drawn, middle) in [
            (DrawnAs::Upright, PICTURE_MIDDLE),
            (DrawnAs::Block, Vec3::ZERO),
        ] {
            for turn in [[0.0; 3], [45.0, 0.0, 0.0], [10.0, 200.0, -70.0]] {
                let look = LyingLook {
                    turn: Some(turn),
                    size: Some(0.4),
                    ..LyingLook::default()
                };
                let at = ground(drawn, look).copy(0).transform_point(middle);
                assert!(at.length() < 1e-5, "{drawn:?} {turn:?}: {at}");
            }
        }
    }

    /// The shipped turn stands a picture straight: its right and its top are level and up.
    #[test]
    fn a_picture_stands_straight() {
        let look = LyingLook {
            turn: Some([45.0, 0.0, 0.0]),
            ..LyingLook::default()
        };
        let copy = ground(DrawnAs::Upright, look).copy(0);
        // As `shape::of_picture` places what is up in a picture.
        let half = std::f32::consts::FRAC_1_SQRT_2;
        let up = copy.rotation * Vec3::new(0.0, half, -half);
        assert!((up - Vec3::Y).length() < 1e-5, "{up}");
    }

    /// It never goes into the ground, and goes no higher than what the packs say.
    #[test]
    fn it_stays_over_the_ground() {
        let look = LyingLook {
            size: Some(0.5),
            lift: Some(0.1),
            bob: Some(0.2),
            bob_s: Some(2.0),
            turn_s: Some(0.0),
            ..LyingLook::default()
        };
        let one = ground(DrawnAs::Block, look);
        for step in 0_u8..100 {
            let height = one
                .root(Vec3::ZERO, f32::from(step) * 0.1, 0.3)
                .translation
                .y;
            assert!((0.349..=0.551).contains(&height), "{height}");
        }
        let still = [0.0, 7.0].map(|at_s| one.root(Vec3::ZERO, at_s, 0.3).rotation);
        assert_eq!(still[0], still[1]);
    }
}
