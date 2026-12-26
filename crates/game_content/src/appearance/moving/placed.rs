//! The checked parts as the mesher's plain numbers, for every state of a registry.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{
    BlockFlags, BlockId, BlockRegistry, Face,
    appearance::{
        Ease, MAX_POSES, MOVING_UNITS, MovingBox, MovingLooks, MovingRender, MovingState, Offset,
        Pose, PoseClip, Stance,
    },
    shape::CellTurn,
};

use super::{MAX_PART_REACH, MovingPart, PartBox, PartRender, carrier, farthest, units};
use crate::appearance::layers::Layers;
use crate::appearance::pack::{Drawn, resolve};
use crate::appearance::playing::meets;
use crate::appearance::states::{Drawing, Extras};
use crate::appearance::turned::{file_name_of, state_values};
use crate::appearance::{AppearanceEntry, PackAppearances};
use crate::blocks::Condition;

/// A checked [`MovingPart`], its textures as layers.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(in crate::appearance) struct Part {
    when: BTreeMap<String, Condition>,
    boxes: Vec<PlacedBox>,
    render: Option<MovingRender>,
    pivot: [i16; 3],
    own: Stance,
    poses: Vec<(BTreeMap<String, Condition>, Stance)>,
    ease: Ease,
    clips: Vec<(BTreeMap<String, Condition>, PoseClip)>,
    /// Its carrier's place among the parts, a lower one.
    on: Option<usize>,
    oriented: bool,
    shaded: bool,
    reach: u16,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct PlacedBox {
    min: [i16; 3],
    max: [i16; 3],
    painted_min: [i16; 3],
    /// `None`: the block's own, in each state.
    paint: Option<Drawn>,
    /// The local faces drawn, a bit each (`1 << Face as u8`).
    shown: u8,
}

/// The checked parts of `entry`, in order.
pub(in crate::appearance) fn parts(entry: &AppearanceEntry, layers: &Layers<'_>) -> Vec<Part> {
    let parts = &entry.moving;
    let mut resolved: Vec<Part> = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        let on = carrier(parts, i);
        let oriented = on
            .and_then(|on| resolved.get(on))
            .map_or(part.oriented, |carrying| carrying.oriented);
        resolved.push(Part {
            when: part.when.clone(),
            boxes: part
                .boxes
                .iter()
                .map(|one| one.placed(part, layers))
                .collect(),
            render: part.render.map(PartRender::render),
            pivot: part.pivot.map(units),
            own: part.own().stance(),
            poses: part
                .poses
                .iter()
                .map(|pose| (pose.when.clone(), part.posed(pose).stance()))
                .collect(),
            ease: Ease {
                ms: part.ease.ms,
                curve: part.ease.curve.curve(),
            },
            clips: part
                .motions
                .iter()
                .map(|motion| (motion.when.clone(), motion.clip()))
                .collect(),
            on,
            oriented,
            shaded: part.shaded,
            // Checked: at most `MAX_PART_REACH`.
            reach: farthest(parts, i).ceil().min(MAX_PART_REACH) as u16,
        });
    }
    resolved
}

impl PartBox {
    fn placed(&self, part: &MovingPart, layers: &Layers<'_>) -> PlacedBox {
        let paint = self.shows(part).map(|textures| {
            let look = Drawing {
                textures,
                extras: Extras {
                    tint: self.tint.as_ref(),
                    ..Extras::NONE
                },
                translucent: false,
            };
            Drawn {
                whole: resolve(look, textures, layers),
                parts: None,
                fluid: None,
                translucent: false,
            }
        });
        let shown = match &self.faces {
            Some(faces) => faces
                .iter()
                .fold(0, |bits, face| bits | 1 << face.face() as u8),
            None => 0b11_1111,
        };
        PlacedBox {
            min: self.from.map(units),
            max: self.to.map(units),
            painted_min: self.painted_from.unwrap_or(self.from).map(units),
            paint,
            shown,
        }
    }
}

impl Part {
    /// The layers it draws blended, on a block whose own looks are `looks`.
    pub(in crate::appearance) fn blended(&self, looks: &[Drawn]) -> BTreeSet<u16> {
        let blends = match self.render {
            Some(render) => render == MovingRender::Translucent,
            None => looks.iter().any(|look| look.translucent),
        };
        let own = looks.iter().copied();
        self.boxes
            .iter()
            .filter(|_| blends)
            .flat_map(|one| match one.paint {
                Some(paint) => vec![paint],
                None => own.clone().collect(),
            })
            .flat_map(|paint| paint.whole.faces.map(|face| face.layer))
            .collect()
    }

    /// How it is held in the state whose values are `values`, `carried_by` that pose.
    fn pose(
        &self,
        values: &BTreeMap<&str, &str>,
        carried_by: Option<u16>,
        (turn, sixteenths): (CellTurn, i8),
    ) -> Pose {
        let stance = self.poses.iter().find(|(when, _)| meets(when, values));
        let clips = self.clips.iter().filter(|(when, _)| meets(when, values));
        Pose {
            carried_by,
            pivot: self.pivot,
            stance: stance.map_or(self.own, |&(_, stance)| stance),
            clips: clips.map(|(_, clip)| clip.clone()).collect(),
            ease: self.ease,
            turn,
            sixteenths,
        }
    }
}

/// The different poses of every state, each once.
#[derive(Default)]
struct PoseTable {
    poses: Vec<Pose>,
    numbers: BTreeMap<Pose, u16>,
}

impl PoseTable {
    /// The number of `pose`; `None` past [`MAX_POSES`].
    fn number(&mut self, pose: Pose) -> Option<u16> {
        if let Some(&number) = self.numbers.get(&pose) {
            return Some(number);
        }
        if self.poses.len() >= MAX_POSES {
            return None;
        }
        // Below `MAX_POSES`.
        let number = self.poses.len() as u16;
        self.numbers.insert(pose.clone(), number);
        self.poses.push(pose);
        Some(number)
    }
}

impl PackAppearances {
    /// What moves of each state's look, from its block's file.
    pub(in crate::appearance) fn moving(&self, registry: &BlockRegistry) -> MovingLooks {
        let mut poses = PoseTable::default();
        let states = registry
            .ids()
            .map(|id| self.moving_of(registry, id, &mut poses))
            .collect();
        MovingLooks::new(poses.poses, states)
    }

    /// What moves of the look of `id`; `None` when there is no room left for its poses.
    fn moving_of(
        &self,
        registry: &BlockRegistry,
        id: BlockId,
        poses: &mut PoseTable,
    ) -> Option<MovingState> {
        let look = self
            .by_name
            .get(file_name_of(registry, id))
            .filter(|look| !look.moving.is_empty() && registry.fluid(id).is_none());
        let (Some(look), Some(own)) = (look, self.look_of(registry, id)) else {
            return Some(MovingState::default());
        };
        let values = state_values(registry, id);
        let drawn_as_block = if registry.is(id, BlockFlags::CUTOUT) {
            MovingRender::Cutout
        } else if own.translucent {
            MovingRender::Translucent
        } else {
            MovingRender::Opaque
        };
        let sixteenths = if Offset::suits(registry, id) {
            crate::blocks::fine_turn_of(&values)
        } else {
            0
        };
        let turned = crate::blocks::turn_of(&values);
        let image_turn = crate::blocks::orientation_of(&values);
        let mut boxes = Vec::new();
        // The pose of each part, `None` for one this state does not have.
        let mut held: Vec<Option<u16>> = Vec::with_capacity(look.moving.len());
        for (place, part) in (0_u8..).zip(&look.moving) {
            let carried_by = part.on.map(|on| held.get(on).copied().flatten());
            // On a part that is not there, or not there itself.
            if carried_by == Some(None) || !meets(&part.when, &values) {
                held.push(None);
                continue;
            }
            let (turn, image_turn, sixteenths) = if part.oriented {
                (turned, image_turn, sixteenths)
            } else {
                (CellTurn::IDENTITY, CellTurn::IDENTITY, 0)
            };
            let pose = part.pose(&values, carried_by.flatten(), (turn, sixteenths));
            let pose = poses.number(pose)?;
            held.push(Some(pose));
            boxes.extend(part.boxes.iter().map(|one| {
                let paint = one
                    .paint
                    .map_or(own, |paint| self.played(look, paint, &values));
                let [min, max] = turn.spread([one.min, one.max], MOVING_UNITS);
                let size: [i16; 3] = std::array::from_fn(|axis| one.max[axis] - one.min[axis]);
                let painted_max = std::array::from_fn(|axis| one.painted_min[axis] + size[axis]);
                let [painted, _] = turn.spread([one.painted_min, painted_max], MOVING_UNITS);
                let drawn = paint.whole.turned(turn, image_turn);
                MovingBox {
                    min,
                    max,
                    painted: std::array::from_fn(|axis| painted[axis] - min[axis]),
                    faces: drawn.faces,
                    tint: drawn.tint,
                    shown: Face::ALL
                        .into_iter()
                        .filter(|&local| one.shown & 1 << local as u8 != 0)
                        .fold(0, |bits, local| bits | 1 << turn.face(local) as u8),
                    render: part.render.unwrap_or(drawn_as_block),
                    part: place,
                    // A lower place: at most `MAX_MOVING_PARTS`.
                    on: part.on.and_then(|on| u8::try_from(on).ok()),
                    pose,
                    shaded: part.shaded,
                    reach: part.reach,
                }
            }));
        }
        Some(MovingState {
            boxes,
            // A server's block may be another than the one the file draws.
            alone: !look.body && registry.occluded_faces(id) == 0,
        })
    }
}
