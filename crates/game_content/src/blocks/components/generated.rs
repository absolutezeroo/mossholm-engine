//! What the traits generate: a block's whole list of properties, and their defaults.

use std::collections::BTreeMap;

use super::{Component, Family, multi_cell, pushes};
use crate::blocks::BlockEntry;
use crate::blocks::properties::PropertyKind;

impl Component {
    /// The property a trait generates: its name, values in canonical order and default.
    fn generated(&self) -> Option<(&'static str, PropertyKind, &'static str)> {
        let values = |values: &[&str]| {
            PropertyKind::Enum(values.iter().map(|value| (*value).to_owned()).collect())
        };
        match self {
            Self::Orientable {
                family: Family::Horizontal,
            } => Some((
                "facing",
                values(&["north", "east", "south", "west"]),
                "north",
            )),
            Self::Orientable {
                family: Family::Facing,
            } => Some((
                "facing",
                values(&["down", "up", "north", "east", "south", "west"]),
                "north",
            )),
            Self::Orientable {
                family: Family::Axis,
            } => Some(("axis", values(&["x", "y", "z"]), "y")),
            // The same value is the same way in both, so a block may go from eight to sixteen.
            Self::Orientable {
                family: Family::EightWay,
            } => Some((
                "rotation",
                values(&["0", "2", "4", "6", "8", "10", "12", "14"]),
                "0",
            )),
            Self::Orientable {
                family: Family::SixteenWay,
            } => Some(("rotation", PropertyKind::Int(0, 15), "0")),
            Self::Half => Some(("half", values(&["bottom", "top"]), "bottom")),
            Self::Mount => Some((
                super::MOUNT,
                values(&["behind", "below", "above"]),
                "behind",
            )),
            // Vertical halves (ADR 0036 amendment of 2026-12-18) after the first three,
            // so the keys a world already holds keep their meaning.
            Self::HalfCell => Some((
                "half_cell",
                values(&["bottom", "top", "double", "north", "south", "east", "west"]),
                "bottom",
            )),
            // Thin to thick, so a world's stored keys keep their meaning if a later version
            // ever widens the range; the full cube is what a player would hold.
            Self::Branching { .. } => Some((
                "radius",
                PropertyKind::Int(1, game_voxel::shape::MAX_BRANCH_RADIUS),
                "8",
            )),
            Self::Placed => Some(("placed", PropertyKind::Bool, "false")),
            Self::MultiCell { cells, .. } => Some(multi_cell::generated(cells)),
            Self::Pushes { reach, .. } => Some(pushes::generated(*reach)),
            Self::Replaceable
            | Self::RequiresSupport { .. }
            | Self::Connects { .. }
            | Self::Shape { .. }
            | Self::Support { .. }
            | Self::Corners
            | Self::Swing { .. }
            | Self::Interact { .. }
            | Self::Joins { .. }
            | Self::Connected { .. }
            | Self::Tapered { .. }
            | Self::Light { .. }
            | Self::Surface { .. }
            | Self::Climbable { .. }
            | Self::Drag { .. }
            | Self::Carries { .. }
            | Self::Lift { .. }
            | Self::Field { .. }
            | Self::SkyCap { .. }
            | Self::Dampens { .. }
            | Self::Collapse { .. }
            | Self::Fluid { .. }
            | Self::HoldsFluid
            | Self::Falls { .. }
            | Self::Floodable { .. }
            | Self::Becomes { .. }
            | Self::Push { .. }
            | Self::Responds { .. }
            | Self::Timed { .. }
            | Self::Spreads { .. }
            | Self::Signal { .. }
            | Self::Senses { .. }
            | Self::Matches { .. }
            | Self::Network { .. }
            | Self::Hurts { .. }
            | Self::Cushions { .. }
            | Self::DestroysItems { .. }
            | Self::LeadsTo { .. }
            | Self::Script { .. }
            | Self::Container { .. }
            | Self::Opens { .. }
            | Self::KeepsData
            | Self::Works { .. }
            | Self::Gathers { .. }
            | Self::Throws { .. }
            | Self::Reservoir { .. }
            | Self::Draws { .. }
            | Self::Drains { .. }
            | Self::Worked { .. } => None,
        }
    }

    /// Every property the component generates: a trait's one, or a fluid's two (ADR 0047:
    /// `fluid_level` from a source to its thinnest, and `fluid_falling`).
    pub(super) fn generated_all(&self) -> Vec<(&'static str, PropertyKind, &'static str)> {
        match self {
            Self::Fluid { .. } => vec![
                (
                    game_voxel::fluid::FLUID_LEVEL,
                    PropertyKind::Int(0, game_voxel::fluid::MAX_FLUID_LEVEL),
                    "0",
                ),
                (
                    game_voxel::fluid::FLUID_FALLING,
                    PropertyKind::Bool,
                    "false",
                ),
            ],
            other => other.generated().into_iter().collect(),
        }
    }
}

/// The block's properties: those its file declares and those its traits generate.
pub(in crate::blocks) fn all_properties(block: &BlockEntry) -> BTreeMap<String, PropertyKind> {
    let mut properties = block.properties.clone();
    for (name, kind, _) in block
        .components
        .iter()
        .flat_map(|placed| placed.component.generated_all())
    {
        properties.entry(name.to_owned()).or_insert(kind);
    }
    properties
}

/// The block's default values: its traits' defaults, then those its file declares.
pub(in crate::blocks) fn all_defaults(block: &BlockEntry) -> BTreeMap<String, String> {
    let mut defaults: BTreeMap<String, String> = block
        .components
        .iter()
        .flat_map(|placed| placed.component.generated_all())
        .map(|(name, _, default)| (name.to_owned(), default.to_owned()))
        .collect();
    defaults.extend(block.default.clone());
    defaults
}
