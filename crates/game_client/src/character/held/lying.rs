//! The stacks that lie in the world, drawn and heard ([`crate::lying`], ADR 0091): each item as the hand
//! holds it, by the same meshes ([`Drawn`]), upright, turning and going up and down over the ground, in as many
//! copies as its stack is large. What the packs say of all that is a [`LyingLook`]: `assets/ui/lying.ron`, and
//! `ground` in an item's own look. What flies ([`crate::flying`], ADR 0106) is drawn the same way, its head where it goes,
//! and so is a stack stuck in a block.
//!
//! An entity for each stack drawn, the nearest first ([`LyingSettings`]), its copies under it.

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_content::item_looks::ItemDrawn;
use game_content::lying_looks::LyingLook;
use game_protocol::{FlightId, LyingId};
use game_sim::{Items, LYING_HALF};
use game_voxel::{ItemTypeId, SUB_BLOCK_UNITS};

use super::super::light::ItemInWorld;
use super::moments::Moments;
use super::shape::PICTURE_MIDDLE;
use super::{Drawn, ItemLooks, Stage, Workshop, place, put};
use crate::flying::Flights;
use crate::lying::{Flies, Lying, LyingDid, LyingSettings};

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
    Flight(FlightId),
}

/// One stack as it was last drawn.
#[derive(Debug)]
struct Shown {
    root: Entity,
    kind: ItemTypeId,
    stage: Stage,
    copies: usize,
    /// It points somewhere: drawn by itself, its head ahead.
    points: bool,
}

/// The stacks drawn, and what each kind looks like on the ground.
#[derive(Resource, Default, Debug)]
pub(super) struct ShownLying {
    stacks: HashMap<Of, Shown>,
    looks: HashMap<(ItemTypeId, Stage), OnTheGround>,
}

impl ShownLying {
    /// What `kind` sounds like, improved or not: as the one of them that was last there.
    fn of(&self, kind: ItemTypeId) -> Option<&OnTheGround> {
        let of = |stage| self.looks.get(&(kind, stage));
        of(Stage::Plain).or_else(|| of(Stage::Improved))
    }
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
    fn new((kind, stage): (ItemTypeId, Stage), items: &Items, looks: &ItemLooks) -> Option<Self> {
        let item = items.0.get(kind)?;
        let look = looks.0.looks.get(&item.name);
        let drawn = match look.map(|look| &look.drawn) {
            // A picture, whatever it is drawn from otherwise.
            _ if stage != Stage::Plain => DrawnAs::Upright,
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
        at.translation += Vec3::from(beside) * apart - at.rotation * (self.middle() * at.scale);
        at
    }

    /// The one copy that is drawn of what points somewhere, in the space of its middle.
    fn pointed(&self) -> Transform {
        let flies = &self.look.flies;
        let own = super::Held {
            turn: flies.turn.unwrap_or_default(),
            offset: [0.0; 3],
            size: flies.size.unwrap_or(self.size()),
        };
        let mut at = place(game_content::item_looks::HandPlace::default(), own);
        at.translation = -(at.rotation * (self.middle() * at.scale));
        at
    }

    /// What flies at `at`, the way `ahead`, since `since_s` seconds; or what is stuck there, without them.
    fn pointing(&self, at: Vec3, ahead: Vec3, since_s: Option<f32>) -> Transform {
        let flies = &self.look.flies;
        let size = flies.size.unwrap_or(self.size());
        let back = ahead * (flies.back.unwrap_or(0.0) * size);
        // Its right side stays level: it never rolls as its way bends.
        let level = Vec3::Y.cross(-ahead).normalize_or(Vec3::X);
        let over = Quat::from_mat3(&Mat3::from_cols(level, ahead, level.cross(ahead)));
        let every_s = flies.turn_s.filter(|every_s| *every_s > 0.0);
        let turned = since_s.zip(every_s).map_or(0.0, |(since_s, every_s)| {
            (since_s / every_s).fract() * std::f32::consts::TAU
        });
        Transform::from_translation(at - back).with_rotation(over * Quat::from_rotation_x(-turned))
    }

    /// The middle of what it is drawn from.
    fn middle(&self) -> Vec3 {
        match self.drawn {
            DrawnAs::Upright => PICTURE_MIDDLE,
            DrawnAs::Block => Vec3::ZERO,
        }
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
    stage: Stage,
    count: u16,
    /// The middle of its bottom; of what points somewhere, its middle.
    at: Vec3,
    way: Way,
}

/// How a stack is where it is.
#[derive(Clone, Copy)]
enum Way {
    Lies,
    /// How far it is on its way to who takes it, 0 to 1, and where that is.
    Taken(f32, Vec3),
    /// Where it points, and for how many seconds it has flown; `None`: it is stuck.
    Points(Vec3, Option<f32>),
}

/// Draws the nearest stacks: makes and removes their entities, and places them.
pub(super) fn draw_lying(
    (time, settings, items): (
        Res<'_, Time>,
        Res<'_, LyingSettings>,
        Option<Res<'_, Items>>,
    ),
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    (mut lying, flights, mut shown, mut drawn): (
        ResMut<'_, Lying>,
        Res<'_, Flights>,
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
    // Those improved that look so; the others are as any.
    let stage = |kind, improved| {
        if improved {
            workshop.stage(kind, None, true)
        } else {
            Stage::Plain
        }
    };
    let kinds = lying.drawn().map(|(_, lies, _)| (lies.kind, lies.improved));
    let kinds = kinds.chain((lying.flying()).map(|(_, flies)| (flies.kind, flies.improved)));
    let kinds = kinds.chain((flights.drawn()).map(|(_, flies)| (flies.kind, flies.improved)));
    for (kind, improved) in kinds {
        let of = (kind, stage(kind, improved));
        if !looks.contains_key(&of)
            && let Some(found) = OnTheGround::new(of, &items, &workshop.looks)
        {
            looks.insert(of, found);
        }
    }
    let taken_s = |flies: &Flies| {
        let look = looks.get(&(flies.kind, stage(flies.kind, flies.improved)));
        look.and_then(|one| one.look.taken_s).unwrap_or(0.0)
    };
    lying.arrive(taken_s);
    let half = LYING_HALF as f32 / SUB_BLOCK_UNITS as f32;
    let mut wanted: Vec<Wanted> = lying
        .drawn()
        .map(|(id, lies, feet)| Wanted {
            of: Of::Lies(id),
            kind: lies.kind,
            stage: stage(lies.kind, lies.improved),
            count: lies.count,
            // Its box is beside the block it is stuck in, whose side it reaches.
            at: feet + (lies.points).map_or(Vec3::ZERO, |points| (Vec3::Y + points) * half),
            way: (lies.points).map_or(Way::Lies, |points| Way::Points(points, None)),
        })
        .chain(lying.flying().map(|(number, flies)| Wanted {
            of: Of::Flies(number),
            kind: flies.kind,
            stage: stage(flies.kind, flies.improved),
            count: flies.count,
            at: flies.from,
            // Not there yet, so it takes some time.
            way: Way::Taken(flies.since_s / taken_s(flies), flies.to),
        }))
        .chain(flights.drawn().map(|(id, flies)| Wanted {
            of: Of::Flight(id),
            kind: flies.kind,
            stage: stage(flies.kind, flies.improved),
            count: 1,
            at: flies.at,
            way: Way::Points(flies.ahead, Some(flies.since_s)),
        }))
        .filter(|one| one.at.distance_squared(eye) <= settings.distance * settings.distance)
        .collect();
    if wanted.len() > settings.most {
        let far = |one: &Wanted| one.at.distance_squared(eye);
        wanted.select_nth_unstable_by(settings.most, |one, other| far(one).total_cmp(&far(other)));
        wanted.truncate(settings.most);
    }

    let mut still: HashMap<Of, Shown> = HashMap::with_capacity(wanted.len());
    let mut made = 0;
    for one in wanted {
        let Some(ground) = looks.get(&(one.kind, one.stage)) else {
            continue;
        };
        let points = matches!(one.way, Way::Points(..));
        let copies = if points {
            1
        } else {
            ground.look.copies_of(one.count)
        };
        let lies = || ground.root(one.at, time.elapsed_secs(), phase(one.of));
        let root = match one.way {
            Way::Lies => lies(),
            Way::Taken(gone, to) => {
                let mut root = lies();
                // Slowly at first.
                root.translation = root.translation.lerp(to, gone * gone);
                root.scale = Vec3::splat(1.0 + (TAKEN_SIZE - 1.0) * gone);
                root
            }
            Way::Points(ahead, since_s) => ground.pointing(one.at, ahead, since_s),
        };
        let before = shown.stacks.remove(&one.of);
        if let Some(before) = before {
            let was = (before.kind, before.stage, before.copies, before.points);
            if was == (one.kind, one.stage, copies, points) {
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
        let built = drawn.items.entry((one.kind, one.stage)).or_insert_with(|| {
            let built = workshop.build(one.kind, one.stage);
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
            let place = if points {
                ground.pointed()
            } else {
                ground.copy(number)
            };
            put(&mut commands, entity, entity, look.clone(), place);
        }
        let now = Shown {
            root: entity,
            kind: one.kind,
            stage: one.stage,
            copies,
            points,
        };
        still.insert(one.of, now);
    }
    for (_, gone) in std::mem::replace(&mut shown.stacks, still) {
        commands.entity(gone.root).try_despawn();
    }
}

/// A share of a turn for `of`: stacks side by side do not turn together.
fn phase(of: Of) -> f32 {
    let (Of::Lies(LyingId(number)) | Of::Flies(number) | Of::Flight(FlightId(number))) = of;
    // Its bits spread by the golden ratio, then one of 65,536 shares.
    let spread = number.wrapping_mul(0x9E37_79B9) >> 16;
    spread as f32 / 65_536.0
}

/// Starts the sounds and the particles of what happened to stacks, and of what leaves to fly.
pub(super) fn give(
    (lying, flights): (Res<'_, Lying>, Res<'_, Flights>),
    shown: Res<'_, ShownLying>,
    mut moments: Moments<'_>,
) {
    for (kind, at) in &flights.left {
        let look = shown.of(*kind).map(|ground| &ground.look);
        if let Some(moment) = look.and_then(|look| look.flies.leaves.as_ref()) {
            moments.start(moment, *at);
        }
    }
    for one in &lying.happened {
        let Some(ground) = shown.of(one.kind) else {
            continue;
        };
        let look = &ground.look;
        let moment = match one.did {
            LyingDid::Comes => &look.comes,
            LyingDid::Lands => &look.lands,
            LyingDid::Taken => &look.taken,
            LyingDid::Destroyed => &look.destroyed,
        };
        if let Some(moment) = moment {
            moments.start(moment, one.at);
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

    /// Its head goes where it does, whatever the way: a picture's corner is just ahead of the place where it is.
    #[test]
    fn what_flies_has_its_head_ahead() {
        let look = LyingLook {
            size: Some(0.5),
            flies: game_content::lying_looks::FliesLook {
                back: Some(0.5),
                ..Default::default()
            },
            ..LyingLook::default()
        };
        let one = ground(DrawnAs::Upright, look);
        let at = Vec3::new(3.0, 4.0, 5.0);
        for ahead in [
            Vec3::X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::NEG_Z,
            Vec3::new(1.0, -2.0, 0.5).normalize(),
        ] {
            let root = one.pointing(at, ahead, Some(1.0));
            assert!(root.is_finite() && (root.rotation * Vec3::Y - ahead).length() < 1e-5);
            let head = PICTURE_MIDDLE + Vec3::Y * 0.5;
            let head = (root * one.pointed()).transform_point(head);
            assert!((head - at).length() < 1e-5, "{ahead}: {head}");
        }
    }

    /// Turning over, it does so about its own middle.
    #[test]
    fn what_turns_over_does_so_about_its_middle() {
        let look = LyingLook {
            flies: game_content::lying_looks::FliesLook {
                turn_s: Some(1.0),
                ..Default::default()
            },
            ..LyingLook::default()
        };
        let one = ground(DrawnAs::Upright, look);
        let [first, later] =
            [0.0, 0.25].map(|since_s| one.pointing(Vec3::ONE, Vec3::X, Some(since_s)));
        for root in [first, later] {
            let middle = (root * one.pointed()).transform_point(PICTURE_MIDDLE);
            assert!((middle - Vec3::ONE).length() < 1e-5, "{middle}");
        }
        assert!((later.rotation * Vec3::Y).dot(Vec3::X).abs() < 1e-5);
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
