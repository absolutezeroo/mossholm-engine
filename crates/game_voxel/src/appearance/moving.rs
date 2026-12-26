//! What moves of a block's look (ADR 0059): parts of it, each a few boxes, turned, slid and
//! scaled as its state says and as time goes. Plain numbers, like the rest of a look: the mesher
//! only says which cells have such parts ([`MovingCell`](crate::mesher::MovingCell)), and the client puts
//! each box in place where it is drawn, so no mesh changes when a part moves.
//!
//! A part's boxes are stored turned as their state is, before its own moves; how it is held
//! ([`Pose`]) is written in the block's own frame, the state's turn beside it. Many states share
//! one pose and many blocks one box: both are numbered, each once.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::FaceTexture;
use crate::chunk::storage::BlockId;
use crate::shape::CellTurn;

/// Most moving parts of one block.
pub const MAX_MOVING_PARTS: usize = 8;
/// Most different moving boxes of one registry's looks: what a terrain vertex can number. The
/// states past it have no moving part.
pub const MAX_MOVING_BOXES: usize = 1 << 12;
/// Most different ways the moving parts of one registry's looks are held. The states past it have
/// no moving part.
pub const MAX_POSES: usize = 1 << 10;
/// Units in a block of the lengths of a moving part.
pub const MOVING_UNITS: i16 = 256;
/// How many places of a scattered clip the blocks share out between them.
pub const MOVING_PHASES: u8 = 16;
/// The farthest from the middle of its cell, in sixteenths of a block, that is in no cell but
/// it and the six beside it: nearer than their edges are.
const WITHIN_FACES: u16 = 11;

/// How a part is held, about its pivot: scaled, then turned, then slid.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Stance {
    /// Thousandths of a degree about x, y and z, each counter-clockwise seen from the axis'
    /// positive end: about z first, then x, then y.
    pub turn: [i32; 3],
    /// In [`MOVING_UNITS`]ths of a block.
    pub slide: [i32; 3],
    /// Thousandths of its size along each axis.
    pub scale: [i32; 3],
}

impl Stance {
    /// As its boxes are written.
    pub const STILL: Self = Self {
        turn: [0; 3],
        slide: [0; 3],
        scale: [1000; 3],
    };
}

impl Default for Stance {
    fn default() -> Self {
        Self::STILL
    }
}

/// How the way from one stance to another is covered.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub enum EaseCurve {
    /// At one speed.
    Linear,
    /// Ever faster.
    EaseIn,
    /// Ever slower.
    EaseOut,
    /// Faster, then slower: a pendulum's.
    #[default]
    EaseInOut,
    /// At once, at the end.
    Step,
    /// A little past the end, then back.
    Overshoot,
    /// Falling back from the end a few times.
    Bounce,
}

/// A stance at a time of a [`PoseClip`].
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct PoseKey {
    /// Milliseconds from the clip's start.
    pub at: u32,
    pub stance: Stance,
    /// The way to the next key's stance; the last one's leads to the first's, unless it is at the
    /// clip's very end.
    pub curve: EaseCurve,
}

/// A move that goes on again and again: what it adds to a part's stance (turns and slides are
/// added, scales multiplied).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct PoseClip {
    /// How long it lasts, at least 1.
    pub ms: u32,
    /// In the order of their times, none later than `ms`.
    pub keys: Vec<PoseKey>,
    /// How far into it the clip starts.
    pub ahead_ms: u32,
    /// Each block is ahead by its own share of it, by its position.
    pub scattered: bool,
}

/// How a part gets from one state's stance to the next one's.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Ease {
    /// 0: at once.
    pub ms: u32,
    pub curve: EaseCurve,
}

/// How a part of a block is held in a state, and how it moves there.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Pose {
    /// The pose of the part that carries it, a lower number; both have the same turn.
    pub carried_by: Option<u16>,
    /// What it turns and grows about, in [`MOVING_UNITS`]ths of a block from its cell's lowest
    /// corner, before the state's turn.
    pub pivot: [i16; 3],
    pub stance: Stance,
    pub clips: Vec<PoseClip>,
    pub ease: Ease,
    /// The turn of its state, and the sixteenths of a turn past it ([`FINE_TURNS`](super::FINE_TURNS)).
    pub turn: CellTurn,
    pub sixteenths: i8,
}

/// What a face of a moving box is drawn with.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub enum MovingRender {
    #[default]
    Opaque,
    /// With holes.
    Cutout,
    /// Blended with what lies behind it.
    Translucent,
}

/// A box of a moving part, turned as its state is but not moved yet.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct MovingBox {
    /// In [`MOVING_UNITS`]ths of a block from the cell's lowest corner, `min <= max`: it may lie
    /// out of its cell, and be flat along one axis.
    pub min: [i16; 3],
    pub max: [i16; 3],
    /// From where it is to the place its textures are taken as if it stood in: a face shows of
    /// its image what one there would.
    pub painted: [i16; 3],
    /// Indexed by `Face as usize`.
    pub faces: [FaceTexture; 6],
    /// sRGB, of the faces flagged [`FaceFlags::TINTED`](super::FaceFlags::TINTED); white when
    /// none is.
    pub tint: [u8; 3],
    /// The faces drawn, a bit each (`1 << Face as u8`).
    pub shown: u8,
    pub render: MovingRender,
    /// Its part's place among its block's, below [`MAX_MOVING_PARTS`].
    pub part: u8,
    /// The part that carries its own, a lower place.
    pub on: Option<u8>,
    /// Its part's pose.
    pub pose: u16,
    /// `false`: each face is as bright as one that looks up, whichever way it looks.
    pub shaded: bool,
    /// The farthest it ever is from the middle of its cell, in sixteenths of a block.
    pub reach: u16,
}

/// What moves of one state's look.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct MovingState {
    pub boxes: Vec<MovingBox>,
    /// They are all there is to see of it: its shape is not drawn. Never of a block that hides
    /// its neighbours' faces.
    pub alone: bool,
}

/// A state's moving boxes, by number.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Numbered {
    boxes: Arc<[u16]>,
    alone: bool,
    /// None of them ever leaves its cell but through one of its faces.
    inner: bool,
}

/// The moving parts of a registry's looks.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct MovingLooks {
    boxes: Vec<MovingBox>,
    poses: Vec<Pose>,
    /// Indexed by `BlockId`, empty when no state has any.
    states: Vec<Option<Numbered>>,
    /// Some state had too many (`MAX_MOVING_BOXES`).
    crowded: bool,
}

impl MovingLooks {
    /// The boxes of `states[i]` for `BlockId(i)`, held as `poses` say: numbered, each once.
    /// `None` for a state whose poses there was no room for.
    #[must_use]
    pub fn new(poses: Vec<Pose>, states: Vec<Option<MovingState>>) -> Self {
        let mut looks = Self {
            poses,
            ..Self::default()
        };
        let mut numbers: BTreeMap<MovingBox, u16> = BTreeMap::new();
        looks.states = states
            .into_iter()
            .map(|state| {
                looks.crowded |= state.is_none();
                looks.number(&mut numbers, &state?)
            })
            .collect();
        if looks.states.iter().all(Option::is_none) {
            looks.states = Vec::new();
        }
        looks
    }

    /// The numbers of the boxes of `state`, new ones for those not seen yet; `None` for a state
    /// with nothing to say, or past the cap: its shape is then drawn as any.
    fn number(
        &mut self,
        numbers: &mut BTreeMap<MovingBox, u16>,
        state: &MovingState,
    ) -> Option<Numbered> {
        if state.boxes.is_empty() && !state.alone {
            return None;
        }
        // At most: a box twice in one state is counted twice.
        let new = state.boxes.iter().filter(|one| !numbers.contains_key(*one));
        if self.boxes.len() + new.count() > MAX_MOVING_BOXES {
            self.crowded = true;
            return None;
        }
        let boxes = state.boxes.iter().map(|&one| {
            *numbers.entry(one).or_insert_with(|| {
                self.boxes.push(one);
                // Below `MAX_MOVING_BOXES`.
                (self.boxes.len() - 1) as u16
            })
        });
        Some(Numbered {
            boxes: boxes.collect(),
            alone: state.alone,
            inner: state.boxes.iter().all(|one| one.reach <= WITHIN_FACES),
        })
    }

    #[inline]
    fn state(&self, id: BlockId) -> Option<&Numbered> {
        self.states.get(usize::from(id.0))?.as_ref()
    }

    /// The numbers of the moving boxes of `id`, none for most blocks.
    #[inline]
    #[must_use]
    pub fn of(&self, id: BlockId) -> &[u16] {
        self.state(id).map_or(&[], |state| &*state.boxes)
    }

    /// Whether the shape of `id` is not drawn, its moving parts being the whole of it.
    #[inline]
    #[must_use]
    pub fn is_alone(&self, id: BlockId) -> bool {
        self.state(id).is_some_and(|state| state.alone)
    }

    /// Whether nothing is seen of the moving parts of `id` where the six cells beside it hide
    /// all that is behind them.
    #[inline]
    #[must_use]
    pub(crate) fn is_inner(&self, id: BlockId) -> bool {
        self.state(id).is_some_and(|state| state.inner)
    }

    /// Every box, by number.
    #[must_use]
    pub fn boxes(&self) -> &[MovingBox] {
        &self.boxes
    }

    /// Every pose, by number.
    #[must_use]
    pub fn poses(&self) -> &[Pose] {
        &self.poses
    }

    /// Whether no block has anything to say of moving parts.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    /// Whether some state has none of its moving parts, the looks having too many.
    #[must_use]
    pub fn is_crowded(&self) -> bool {
        self.crowded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::{BlockAppearance, BlockAppearances};

    fn one(part: u8, max_x: i16) -> MovingBox {
        MovingBox {
            min: [0; 3],
            max: [max_x, 256, 16],
            painted: [0; 3],
            faces: [FaceTexture::default(); 6],
            tint: [255; 3],
            shown: crate::shape::ALL_FACES,
            render: MovingRender::Opaque,
            part,
            on: None,
            pose: 0,
            shaded: true,
            reach: 20,
        }
    }

    fn state(boxes: Vec<MovingBox>) -> Option<MovingState> {
        Some(MovingState {
            boxes,
            alone: false,
        })
    }

    #[test]
    fn equal_boxes_share_a_number() {
        let looks = MovingLooks::new(
            Vec::new(),
            vec![
                state(Vec::new()),
                state(vec![one(0, 16), one(1, 32)]),
                state(vec![one(1, 32)]),
                state(vec![one(1, 48)]),
                Some(MovingState {
                    boxes: Vec::new(),
                    alone: true,
                }),
            ],
        );
        assert_eq!(looks.of(BlockId(0)), &[] as &[u16]);
        assert_eq!(looks.of(BlockId(1)), &[0, 1]);
        assert_eq!(looks.of(BlockId(2)), &[1]);
        assert_eq!(looks.of(BlockId(3)), &[2]);
        assert_eq!(looks.of(BlockId(9)), &[] as &[u16], "past the registry");
        assert_eq!(looks.boxes().len(), 3);
        assert!(!looks.is_empty() && !looks.is_crowded());
        assert!(!looks.is_alone(BlockId(1)));
        assert!(
            looks.is_alone(BlockId(4)),
            "nothing at all is drawn of that one"
        );
        assert!(MovingLooks::new(Vec::new(), vec![state(Vec::new()); 3]).is_empty());
    }

    /// A moving box's tint has its number after the blocks', the same one when a block has it.
    #[test]
    fn tints_are_numbered_with_the_blocks() {
        let tinted = |max_x, tint| MovingBox {
            tint,
            ..one(0, max_x)
        };
        let boxes = vec![
            tinted(16, [7; 3]),
            tinted(32, [1, 2, 3]),
            tinted(48, [7; 3]),
            tinted(64, [255; 3]),
        ];
        let block = BlockAppearance {
            tint: [1, 2, 3],
            ..BlockAppearance::MISSING
        };
        let looks = BlockAppearances::new(vec![BlockAppearance::MISSING, block]);
        let looks = looks.with_moving(MovingLooks::new(Vec::new(), vec![None, state(boxes)]));
        assert_eq!(looks.tints(), [[255; 3], [1, 2, 3], [7; 3]]);
        assert_eq!(
            [0, 1, 2, 3, 99].map(|number| looks.moving_tint_number(number)),
            [2, 1, 2, 0, 0]
        );
        assert_eq!(looks.tint_number(BlockId(1)), 1);
    }

    #[test]
    fn a_state_past_the_cap_has_no_moving_part() {
        let mut states: Vec<Option<MovingState>> = (0..MAX_MOVING_BOXES as i16 - 1)
            .map(|x| state(vec![one(0, x)]))
            .collect();
        states.push(Some(MovingState {
            boxes: vec![one(1, 0), one(2, 0)],
            alone: true,
        }));
        states.push(state(vec![one(1, 0)]));
        let last = states.len() - 1;
        let looks = MovingLooks::new(Vec::new(), states);
        assert!(looks.is_crowded());
        let lost = BlockId(last as u16 - 1);
        assert!(looks.of(lost).is_empty());
        assert!(!looks.is_alone(lost), "its shape shows instead");
        assert_eq!(looks.of(BlockId(last as u16)), &[4095]);
        // No room for its poses.
        assert!(MovingLooks::new(Vec::new(), vec![None]).is_crowded());
    }
}
