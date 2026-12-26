//! The terrain's shape as a pack writes it: its slots, the ranges that bound them, and the
//! changes the other packs make to them.

use serde::Deserialize;

use super::FieldNode;
use crate::worldgen::NoiseSettings;

/// The terrain's shape: a block at height `y` is solid where
/// `height - y + 0.5 + amplitude × overhang > 0`, `overhang` from -1 to 1.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeSettings {
    /// The surface, in blocks.
    pub height: ShapeSlot,
    /// How far the overhangs move the surface, in blocks; its range starts at 0 or more.
    pub amplitude: ShapeSlot,
    /// The noise that makes the overhangs.
    pub overhang: OverhangSettings,
}

/// A field and the values the generator keeps it between, whatever the packs add to it.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeSlot {
    /// The field itself, a value for each block column.
    pub value: FieldNode,
    /// Lowest and highest.
    pub range: (f32, f32),
}

/// One change a pack makes to the terrain's shape (a fragment's `shape`), by a field of its own
/// or of a pack it knows. Every pack's changes to a slot are applied together: all `scale` first,
/// then `add`, `raise` and `lower`, each kind in the fields' name order, so the packs' load order
/// never changes a world.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeChange {
    /// The part of the shape it changes.
    pub slot: ShapeName,
    /// What it does with the field: `add`, `scale`, `raise` or `lower`.
    pub how: ShapeOperation,
    /// The field it is changed by.
    pub by: String,
    /// The field saying where: nowhere at 0 or less, wholly at 1 or more, everywhere when left
    /// out. In between, a `raise` climbs from the slot's lowest value to `by` (a `lower` comes
    /// down from its highest), so it shows only once past the ground: a slope, never a step.
    #[serde(default)]
    pub mask: Option<String>,
}

/// A slot of the shape a pack may change.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeName {
    Height,
    Amplitude,
}

/// What a change does to its slot.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeOperation {
    /// Multiplied.
    Scale,
    /// Added, in blocks.
    Add,
    /// At least this.
    Raise,
    /// At most this.
    Lower,
}

/// Wider ranges a pack asks for the shape's slots: each end only ever moves outwards.
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeRanges {
    #[serde(default)]
    pub height: Option<(f32, f32)>,
    #[serde(default)]
    pub amplitude: Option<(f32, f32)>,
}

impl ShapeRanges {
    /// `shape` with its ranges widened to hold these. A number that is not finite is kept, for
    /// [`FieldGraph::new`](super::FieldGraph::new) to refuse.
    pub(crate) fn widen(&self, shape: &mut ShapeSettings) {
        for (slot, asked) in [
            (&mut shape.height, self.height),
            (&mut shape.amplitude, self.amplitude),
        ] {
            if let Some((low, high)) = asked {
                let range = &mut slot.range;
                range.0 = if range.0 <= low { range.0 } else { low };
                range.1 = if range.1 >= high { range.1 } else { high };
            }
        }
    }
}

/// `shape` with every change applied ([`ShapeChange`]'s order); without any, unchanged.
pub(crate) fn apply_changes(shape: &mut ShapeSettings, mut changes: Vec<ShapeChange>) {
    changes.sort();
    for name in [ShapeName::Height, ShapeName::Amplitude] {
        let slot = match name {
            ShapeName::Height => &mut shape.height,
            ShapeName::Amplitude => &mut shape.amplitude,
        };
        let (low, high) = slot.range;
        // Each kind with the value that changes nothing: what a mask at 0 gives.
        for (how, neutral) in [
            (ShapeOperation::Scale, 1.0),
            (ShapeOperation::Add, 0.0),
            (ShapeOperation::Raise, low),
            (ShapeOperation::Lower, high),
        ] {
            let mut values: Vec<FieldNode> = changes
                .iter()
                .filter(|change| change.slot == name && change.how == how)
                .map(|change| {
                    let by = FieldNode::Field(change.by.clone());
                    match &change.mask {
                        None => by,
                        Some(mask) => FieldNode::Mix {
                            from: Box::new(FieldNode::Const(neutral)),
                            to: Box::new(by),
                            by: Box::new(FieldNode::Field(mask.clone())),
                        },
                    }
                })
                .collect();
            if values.is_empty() {
                continue;
            }
            values.insert(0, slot.value.clone());
            slot.value = match how {
                ShapeOperation::Scale => FieldNode::Product(values),
                ShapeOperation::Add => FieldNode::Sum(values),
                ShapeOperation::Raise => FieldNode::Max(values),
                ShapeOperation::Lower => FieldNode::Min(values),
            };
        }
    }
}

/// The one 3D noise of the terrain: overhangs and small cliffs.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverhangSettings {
    /// Read in three dimensions: its `period` is the size of the overhangs.
    pub noise: NoiseSettings,
    /// y is multiplied by this before the noise is read (0.5 stretches it vertically), 0.25 to 4;
    /// a power of two keeps the product exact.
    pub y_scale: f32,
}
