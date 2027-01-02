//! The checked model as the mesher's plain numbers, for every state of a registry.

use std::collections::BTreeMap;

use game_voxel::{
    BlockId, BlockRegistry, Face,
    appearance::{
        BlockAppearance, FaceFlags, FaceTexture, MODEL_NORMAL_UNITS, MODEL_UNITS, ModelCorner,
        ModelFace, ModelLooks, ModelQuad, ModelState, Offset,
    },
    shape::{CellTurn, Ramp},
};

use super::{CORNERS, Corner, LinkedSide, ModelElement, box_corner, image_place, links_of};
use crate::appearance::layers::Layers;
use crate::appearance::pack::Drawn;
use crate::appearance::playing::meets;
use crate::appearance::turned::{file_name_of, state_values};
use crate::appearance::{AppearanceEntry, FaceName, PackAppearances};
use crate::blocks::Condition;

/// A checked [`Model`](super::Model), its textures as layers.
#[derive(Clone, PartialEq, Debug)]
pub(in crate::appearance) struct Placed {
    elements: Vec<PlacedElement>,
    until: Option<u16>,
}

// Compared as resolved from checked files: no NaN.
impl Eq for Placed {}

#[derive(Clone, PartialEq, Debug)]
struct PlacedElement {
    when: BTreeMap<String, Condition>,
    /// As written: a set of its own for each way its block is turned.
    linked: Vec<BTreeMap<FaceName, LinkedSide>>,
    faces: Vec<PlacedFace>,
    /// What its faces show, by the way they face before it is turned.
    paint: Drawn,
    both_sides: bool,
    shaded: bool,
}

#[derive(Clone, PartialEq, Debug)]
struct PlacedFace {
    /// `Face as usize`, before it is turned.
    face: usize,
    corners: [Corner; 4],
    /// The way its front looks, of length 1.
    normal: [f64; 3],
    /// The block's own texture, in each state; else the paint's.
    own: bool,
    tinted: Option<bool>,
}

/// The checked model of `entry`, if it has one.
pub(in crate::appearance) fn placed(
    entry: &AppearanceEntry,
    layers: &Layers<'_>,
) -> Option<Placed> {
    let elements = entry.model.as_ref()?.elements();
    Some(Placed {
        elements: elements
            .iter()
            .map(|element| element.placed(layers))
            .collect(),
        until: entry.until,
    })
}

impl ModelElement {
    fn placed(&self, layers: &Layers<'_>) -> PlacedElement {
        let mut whole = BlockAppearance::MISSING;
        let mut faces = Vec::new();
        for (name, written) in self.shown() {
            let face = name.face();
            let texture = written.texture.as_ref().or(self.texture.as_ref());
            if let Some(texture) = texture {
                let layer = layers.textures.get(texture.as_str()).copied();
                whole.faces[face as usize].layer = layer.unwrap_or_default();
            }
            faces.push(PlacedFace {
                face: face as usize,
                corners: self.corners(face, written.uv),
                normal: self.direction(face.offset().map(f64::from)),
                own: texture.is_none(),
                tinted: written.tinted,
            });
        }
        PlacedElement {
            when: self.when.clone(),
            linked: self.linked.clone(),
            faces,
            paint: Drawn {
                whole,
                parts: None,
                fluid: None,
                translucent: false,
            },
            both_sides: self.both_sides,
            shaded: self.shaded,
        }
    }
}

/// A block shaped as `ramp`, which no box shows, not turned: it rises to its back.
fn slope(ramp: Ramp) -> PlacedElement {
    let (from, to) = ramp.heights();
    let (from, to) = (f64::from(from), f64::from(to));
    let hull = [[0.0; 3], [16.0, to, 16.0]];
    let faces = Face::ALL
        .into_iter()
        // From the ground up, its front is a line.
        .filter(|&face| face != Face::NegZ || from > 0.0)
        .map(|face| PlacedFace {
            face: face as usize,
            corners: CORNERS.map(|corner| {
                let mut at = box_corner(hull, face, corner);
                let [_, height, depth] = &mut at;
                if *height > 0.0 && *depth == 0.0 {
                    *height = from;
                }
                (at, image_place(face, at))
            }),
            normal: if face == Face::PosY {
                let length = 16.0_f64.hypot(to - from);
                [0.0, 16.0 / length, (from - to) / length]
            } else {
                face.offset().map(f64::from)
            },
            own: true,
            tinted: None,
        });
    PlacedElement {
        when: BTreeMap::new(),
        linked: Vec::new(),
        faces: faces.collect(),
        paint: Drawn {
            whole: BlockAppearance::MISSING,
            parts: None,
            fluid: None,
            translucent: false,
        },
        both_sides: false,
        shaded: true,
    }
}

/// How a state turns its block's model: by quarters, then a little more about the vertical.
struct Turned {
    turn: CellTurn,
    cos: f64,
    sin: f64,
}

impl Turned {
    fn about_y(&self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        [x * self.cos + z * self.sin, y, z * self.cos - x * self.sin]
    }

    /// `at`, a place in the cell in sixteenths of a block.
    fn place(&self, at: [f64; 3]) -> [f64; 3] {
        let from_middle = self.direction(at.map(|along| along - 8.0));
        from_middle.map(|along| along + 8.0)
    }

    fn direction(&self, of: [f64; 3]) -> [f64; 3] {
        self.about_y(self.turn.axes().map(|(from, mirrored)| {
            let along = of[usize::from(from)];
            if mirrored { -along } else { along }
        }))
    }

    fn quad(&self, face: &PlacedFace, shaded: bool) -> ModelQuad {
        // Checked: a cell's few sixteenths, and an image's.
        let units = |sixteenths: f64| (sixteenths * f64::from(MODEL_UNITS) / 16.0).round() as i16;
        let mut corners = face.corners.map(|(at, uv)| ModelCorner {
            at: self.place(at).map(units),
            uv: uv.map(units),
        });
        let front = self.direction(face.normal);
        let normal = if shaded { front } else { [0.0, 1.0, 0.0] };
        let quad = |corners| ModelQuad {
            corners,
            normal: normal.map(|along| (along * f64::from(MODEL_NORMAL_UNITS)).round() as i16),
        };
        // A block hung upside down is mirrored, and its faces with it.
        let across = quad(corners).across();
        let along: f64 = across
            .iter()
            .zip(front)
            .map(|(&across, front)| across as f64 * front)
            .sum();
        if along < 0.0 {
            corners.reverse();
        }
        quad(corners)
    }
}

impl PackAppearances {
    /// The model of each state's look, from its block's file, and the slope of one shaped as a ramp.
    pub(in crate::appearance) fn models(&self, registry: &BlockRegistry) -> ModelLooks {
        ModelLooks::new(
            registry
                .ids()
                .map(|id| self.model_of(registry, id))
                .collect(),
        )
    }

    fn model_of(&self, registry: &BlockRegistry, id: BlockId) -> Option<ModelState> {
        let look = self.by_name.get(file_name_of(registry, id))?;
        // A server's block may be another than the one the file draws.
        if registry.fluid(id).is_some() {
            return None;
        }
        let model = look.model.as_ref();
        let ramp = registry.selection(id).ramp().filter(|_| look.body);
        let slope = ramp.map(slope);
        if model.is_none() && slope.is_none() {
            return None;
        }
        let own = self.look_of(registry, id)?.whole;
        let values = state_values(registry, id);
        let sixteenths = if Offset::suits(registry, id) {
            crate::blocks::fine_turn_of(&values)
        } else {
            0
        };
        let (sin, cos) = (f64::from(sixteenths) * std::f64::consts::TAU / 16.0).sin_cos();
        let turned = Turned {
            turn: crate::blocks::turn_of(&values),
            cos,
            sin,
        };
        let surface = registry.drawn_along(id).unwrap_or(Face::NegY);
        let mut faces = Vec::new();
        let own_elements = model.map_or(&[][..], |model| &model.elements);
        let elements = own_elements.iter().chain(&slope);
        for element in elements.filter(|element| meets(&element.when, &values)) {
            let paint = self.played(look, element.paint, &values).whole;
            let linked = links_of(&element.linked, turned.turn, surface);
            faces.extend(element.faces.iter().map(|face| {
                let shown = if face.own { own } else { paint };
                let FaceTexture { layer, flags } = shown.faces[face.face];
                let tinted = face
                    .tinted
                    .unwrap_or_else(|| flags.contains(FaceFlags::TINTED));
                let others = FaceFlags(flags.0 & !FaceFlags::TINTED.0);
                ModelFace {
                    quad: turned.quad(face, element.shaded),
                    texture: FaceTexture {
                        layer,
                        flags: if tinted {
                            others.union(FaceFlags::TINTED)
                        } else {
                            others
                        },
                    },
                    both_sides: element.both_sides,
                    linked,
                }
            }));
        }
        Some(ModelState {
            faces,
            // A slope covers what it hides of its neighbours.
            alone: slope.is_some() || (!look.body && registry.occluded_faces(id) == 0),
            until: model
                .filter(|_| slope.is_none())
                .and_then(|model| model.until),
        })
    }
}
