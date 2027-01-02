//! From named fields to the nodes of a [`FieldGraph`](super::FieldGraph): names followed, limits
//! checked, equal nodes merged, each node's bounds computed.

use super::{AxesBox, Builder, GraphNode, MOUTH_FAR};
use crate::ContentError;
use crate::worldgen::fields::shape::{ShapeName, ShapeOperation, ShapeSlot, changes_in_order};
use crate::worldgen::fields::{
    CourseValue, FIELD_COORDINATE_LIMIT, FieldNode, MAX_FIELD_DEPTH, MAX_FIELD_NODES,
    MAX_FIELD_VALUE, MAX_SPLINE_POINTS,
};
use crate::worldgen::validate::check_noise;
use crate::worldgen::{
    DEFAULT_NEAR, MAX_COURSE_WIDTH, NoiseSettings, ProvinceSettings, SplinePoint,
};

impl<'a> Builder<'a> {
    fn refuse(&mut self, at: String, expected: &'static str) {
        self.errors.push(ContentError::OutOfRange { at, expected });
    }

    /// A slot's field, kept within its range, which must lie within `limits`.
    pub(super) fn slot(
        &mut self,
        name: &str,
        slot: &'a ShapeSlot,
        limits: (f32, f32),
        expected: &'static str,
    ) -> Option<usize> {
        let at = format!("shape.{name}");
        let of = self.node(&slot.value, &format!("{at}.value"), None, 0);
        let (low, high) = slot.range;
        // Written so that a bound that is not a number is refused.
        if !(limits.0 <= low && low <= high && high <= limits.1) {
            self.refuse(format!("{at}.range"), expected);
            return None;
        }
        let of = of?;
        self.push(GraphNode::Clamp { of, low, high }, &at)
    }

    /// The slot `name`, worth the node `slot` so far, once what changes it beside the courses is applied, in
    /// the order of the packs' changes of the shape and kept within the same `range`.
    pub(super) fn changed(
        &mut self,
        name: ShapeName,
        slot: usize,
        range: (f32, f32),
    ) -> Option<usize> {
        let (low, high) = range;
        let mut so_far = slot;
        for kind in changes_in_order(self.fluid.relief, name, range) {
            let mut values = vec![so_far];
            for (i, change) in kind.changes {
                let at = |what: &str| format!("course_relief[{i}].{what}");
                let by = self.named(&change.by, &at("by"), 0);
                let value = match &change.mask {
                    None => by?,
                    Some(mask) => {
                        let mask = self.named(mask, &at("mask"), 0);
                        let from = self.push(GraphNode::Const(kind.neutral), &at("by"))?;
                        let (to, by) = (by?, mask?);
                        self.push(GraphNode::Mix { from, to, by }, &at("by"))?
                    }
                };
                values.push(value);
            }
            let node = match kind.how {
                ShapeOperation::Scale => GraphNode::Product(values),
                ShapeOperation::Add => GraphNode::Sum(values),
                ShapeOperation::Raise => GraphNode::Max(values),
                ShapeOperation::Lower => GraphNode::Min(values),
            };
            so_far = self.push(node, "course_relief")?;
        }
        if so_far == slot {
            return Some(slot);
        }
        let of = so_far;
        self.push(GraphNode::Clamp { of, low, high }, "course_relief")
    }

    /// The node of the field `name`, resolved once.
    pub(super) fn named(&mut self, name: &str, at: &str, depth: usize) -> Option<usize> {
        if let Some(&node) = self.names.get(name) {
            return Some(node);
        }
        let Some((name, node)) = self.fields.get_key_value(name) else {
            self.errors.push(ContentError::UnknownName {
                at: at.to_owned(),
                kind: "field",
                name: name.to_owned(),
            });
            return None;
        };
        if self.broken.contains(name.as_str()) {
            return None;
        }
        if let Some(start) = self.open.iter().position(|open| open == name) {
            let cycle = self.open.iter().skip(start).map(|&n| n.to_owned());
            self.errors
                .push(ContentError::FieldCycle(cycle.collect::<Vec<_>>()));
            return None;
        }
        self.open.push(name);
        let resolved = self.node(node, &format!("fields.\"{name}\""), Some(name), depth);
        self.open.pop();
        match resolved {
            Some(node) => {
                self.names.insert(name.clone(), node);
            }
            None => {
                self.broken.insert(name);
            }
        }
        resolved
    }

    /// The node of the field `name` that another section, at `written`, names; `at` is who reads it. One that does
    /// not exist is said once, where it is written, and not for each field that reads it.
    fn named_outside(
        &mut self,
        name: &'a str,
        written: &str,
        at: &str,
        depth: usize,
    ) -> Option<usize> {
        if !self.fields.contains_key(name) {
            if self.broken.insert(name) {
                self.errors.push(ContentError::UnknownName {
                    at: written.to_owned(),
                    kind: "field",
                    name: name.to_owned(),
                });
            }
            return None;
        }
        self.named(name, at, depth)
    }

    /// How far inside the province `name` a place is.
    fn province(&mut self, name: &str, at: &str, depth: usize) -> Option<GraphNode> {
        let Some(geology) = self.geology else {
            return Some(GraphNode::Const(-1.0));
        };
        let provinces = &geology.provinces;
        let Some(own) = provinces.iter().position(|province| province.name == name) else {
            self.errors.push(ContentError::UnknownName {
                at: at.to_owned(),
                kind: "province",
                name: name.to_owned(),
            });
            return None;
        };
        let (first, second) = &geology.axes;
        // Resolved first: an axis that reads a province is a cycle, told as one.
        let first = self.named_outside(first, "geology.axes.0", at, depth);
        let second = self.named_outside(second, "geology.axes.1", at, depth);
        let axes = [first?, second?];
        let boxes = provinces.iter().map(ProvinceSettings::in_axes);
        let mut others: Vec<_> = boxes.collect();
        let own = others.remove(own);
        if others.is_empty() {
            // The whole world.
            return Some(GraphNode::Const(1.0));
        }
        Some(GraphNode::Inside { axes, own, others })
    }

    /// The values that what the nearest fluid is like stays between.
    fn fluid_bounds(&mut self, value: CourseValue, at: &str, depth: usize) -> Option<(f32, f32)> {
        // One past its range has its own error.
        let sea_level = self.fluid.sea_level.clamp(-512, 512) as f32;
        let courses = self.fluid.courses;
        Some(match value {
            CourseValue::Distance => {
                let near = courses.map_or(DEFAULT_NEAR, |courses| courses.near);
                (0.0, near as f32)
            }
            CourseValue::Width => (0.0, MAX_COURSE_WIDTH),
            CourseValue::Mouth => (0.0, MOUTH_FAR),
            CourseValue::Level => {
                let Some(courses) = courses else {
                    return Some((sea_level, sea_level));
                };
                // Resolved first: a level that reads the fluid is a cycle, told as one.
                let level = self.named_outside(&courses.level, "courses.level", at, depth)?;
                let (low, high) = self.bounds.get(level).copied()?;
                let own = courses.heights();
                let low = low - own.cut;
                let high = if own.is_on_land {
                    high.max(self.highest)
                } else {
                    high
                };
                (low.min(sea_level), high.max(sea_level))
            }
        })
    }

    /// The node `written` at `at`; `whole` names the field it is the whole of.
    pub(super) fn node(
        &mut self,
        written: &'a FieldNode,
        at: &str,
        whole: Option<&str>,
        depth: usize,
    ) -> Option<usize> {
        if depth >= MAX_FIELD_DEPTH {
            self.refuse(at.to_owned(), "at most 32 nodes inside one another");
            return None;
        }
        let inner = depth + 1;
        let node = match written {
            FieldNode::Const(value) => {
                if !value.is_finite() {
                    self.refuse(at.to_owned(), "a finite number");
                    return None;
                }
                GraphNode::Const(*value)
            }
            FieldNode::Field(name) => return self.named(name, at, inner),
            FieldNode::X => GraphNode::X,
            FieldNode::Z => GraphNode::Z,
            FieldNode::Distance { x, z } => {
                let limit = FIELD_COORDINATE_LIMIT as f32;
                if !(x.abs() <= limit && z.abs() <= limit) {
                    self.refuse(at.to_owned(), "a column inside the world");
                    return None;
                }
                GraphNode::Distance { x: *x, z: *z }
            }
            FieldNode::Noise {
                salt,
                period,
                octaves,
                gain,
                lacunarity,
                fractal,
                basis,
                warp,
            } => {
                let salt = salt.as_deref().or(whole);
                if salt.is_none() {
                    self.refuse(
                        format!("{at}.salt"),
                        "a salt: only a noise that is a whole field may leave it out",
                    );
                }
                let noise = NoiseSettings {
                    salt: salt.unwrap_or_default().to_owned(),
                    period: *period,
                    octaves: *octaves,
                    gain: *gain,
                    lacunarity: *lacunarity,
                };
                let before = self.errors.len();
                check_noise(&mut self.errors, |what| format!("{at}.{what}"), &noise);
                let warp = match warp {
                    None => None,
                    Some(warp) => {
                        let x = self.node(&warp.x, &format!("{at}.warp.x"), None, inner);
                        let z = self.node(&warp.z, &format!("{at}.warp.z"), None, inner);
                        Some((x?, z?))
                    }
                };
                if salt.is_none() || self.errors.len() > before {
                    return None;
                }
                GraphNode::Noise {
                    noise,
                    fractal: *fractal,
                    basis: *basis,
                    warp,
                }
            }
            FieldNode::Sum(of) => GraphNode::Sum(self.list(of, at, inner)?),
            FieldNode::Product(of) => GraphNode::Product(self.list(of, at, inner)?),
            FieldNode::Min(of) => GraphNode::Min(self.list(of, at, inner)?),
            FieldNode::Max(of) => GraphNode::Max(self.list(of, at, inner)?),
            FieldNode::Abs(of) => GraphNode::Abs(self.node(of, at, None, inner)?),
            FieldNode::Clamp { of, low, high } => {
                let of = self.node(of, &format!("{at}.of"), None, inner);
                if !(low.is_finite() && high.is_finite() && low <= high) {
                    self.refuse(at.to_owned(), "finite numbers, `low` at most `high`");
                    return None;
                }
                GraphNode::Clamp {
                    of: of?,
                    low: *low,
                    high: *high,
                }
            }
            FieldNode::Spline { of, points } => {
                let of = self.node(of, &format!("{at}.of"), None, inner);
                if !self.points_hold(points, &format!("{at}.points")) {
                    return None;
                }
                GraphNode::Spline {
                    of: of?,
                    points: points.clone(),
                }
            }
            FieldNode::Biome { name, fade } => {
                // Written so that a fade that is not a number is refused.
                if !(0.01..=4.0).contains(fade) {
                    self.refuse(format!("{at}.fade"), "a number from 0.01 to 4");
                    return None;
                }
                let Some(biome) = self.biomes.iter().find(|biome| biome.name == *name) else {
                    self.errors.push(ContentError::UnknownName {
                        at: at.to_owned(),
                        kind: "biome",
                        name: name.clone(),
                    });
                    return None;
                };
                // How deep a column lies depends on the height, which may read this field.
                if !biome.is_of_the_land() {
                    self.refuse(
                        at.to_owned(),
                        "a biome of the land, without `depth` nor `place`",
                    );
                    return None;
                }
                let Some([temperature, humidity, erosion]) = self.climate else {
                    self.refuse(
                        at.to_owned(),
                        "no biome behind the climate, which biomes are chosen from",
                    );
                    return None;
                };
                let climate = biome.climate;
                let spread = climate.spread.unwrap_or_default();
                GraphNode::Near {
                    axes: [temperature?, humidity?, erosion?],
                    at: [climate.temperature, climate.humidity, climate.erosion],
                    spread: [spread.temperature, spread.humidity, spread.erosion],
                    fade: *fade,
                }
            }
            FieldNode::Province(name) => self.province(name, at, inner)?,
            FieldNode::Course(value) => {
                if self.climate.is_none() {
                    self.refuse(
                        at.to_owned(),
                        "no `course` behind the climate: where the fluid goes depends on it",
                    );
                    return None;
                }
                let (low, high) = self.fluid_bounds(*value, at, inner)?;
                GraphNode::Course {
                    value: *value,
                    low,
                    high,
                }
            }
            FieldNode::Mix { from, to, by } => {
                let from = self.node(from, &format!("{at}.from"), None, inner);
                let to = self.node(to, &format!("{at}.to"), None, inner);
                let by = self.node(by, &format!("{at}.by"), None, inner);
                GraphNode::Mix {
                    from: from?,
                    to: to?,
                    by: by?,
                }
            }
        };
        self.push(node, at)
    }

    /// Every node of a list, all of them checked before the first refusal returns.
    fn list(&mut self, of: &'a [FieldNode], at: &str, depth: usize) -> Option<Vec<usize>> {
        if of.is_empty() {
            self.errors.push(ContentError::EmptyTable(at.to_owned()));
            return None;
        }
        let nodes: Vec<Option<usize>> = of
            .iter()
            .enumerate()
            .map(|(i, node)| self.node(node, &format!("{at}[{i}]"), None, depth))
            .collect();
        nodes.into_iter().collect()
    }

    fn points_hold(&mut self, points: &[SplinePoint], at: &str) -> bool {
        let before = self.errors.len();
        if points.is_empty() {
            self.errors.push(ContentError::EmptyTable(at.to_owned()));
        }
        if points.len() > MAX_SPLINE_POINTS {
            self.refuse(at.to_owned(), "at most 64 points");
        }
        let limit = |v: f32| v.abs() <= MAX_FIELD_VALUE;
        if !points.iter().all(|p| limit(p.x) && limit(p.y)) {
            self.refuse(at.to_owned(), "numbers from -1,000,000 to 1,000,000");
        }
        if let Some(i) = points.windows(2).position(|w| w[0].x >= w[1].x) {
            self.errors.push(ContentError::SplineNotIncreasing {
                at: at.to_owned(),
                index: i + 1,
            });
        }
        self.errors.len() == before
    }

    /// Adds `node`, or finds the equal one already there.
    fn push(&mut self, node: GraphNode, at: &str) -> Option<usize> {
        if let Some(i) = self.nodes.iter().position(|known| *known == node) {
            return Some(i);
        }
        let (low, high) = node_bounds(&node, &self.bounds);
        if !(low.abs() <= MAX_FIELD_VALUE && high.abs() <= MAX_FIELD_VALUE) {
            self.refuse(
                at.to_owned(),
                "values that stay between -1,000,000 and 1,000,000",
            );
            return None;
        }
        if self.nodes.len() == MAX_FIELD_NODES {
            self.refuse("fields".into(), "at most 512 nodes in all");
            return None;
        }
        self.nodes.push(node);
        self.bounds.push((low, high));
        Some(self.nodes.len() - 1)
    }
}

/// The bounds of `node` from those of the nodes before it. The operations are the evaluation's,
/// in the same order: rounding is monotone, so a bound computed as the value is holds for it.
fn node_bounds(node: &GraphNode, known: &[(f32, f32)]) -> (f32, f32) {
    let of = |i: &usize| known.get(*i).copied().unwrap_or((f32::NAN, f32::NAN));
    let fold = |list: &[usize], join: fn((f32, f32), (f32, f32)) -> (f32, f32)| {
        list.iter()
            .map(of)
            .reduce(join)
            .unwrap_or((f32::NAN, f32::NAN))
    };
    let limit = FIELD_COORDINATE_LIMIT as f32;
    match node {
        GraphNode::Const(value) => (*value, *value),
        GraphNode::X | GraphNode::Z => (-limit, limit),
        GraphNode::Distance { x, z } => {
            let (dx, dz) = (limit + x.abs(), limit + z.abs());
            (0.0, (dx * dx + dz * dz).sqrt())
        }
        GraphNode::Noise { .. } => (-1.0, 1.0),
        GraphNode::Near { .. } => (0.0, 1.0),
        GraphNode::Inside { axes, own, others } => {
            // The farthest a place may be from a box; the nearest is in it.
            let farthest = |(middle, half): &AxesBox| {
                let axes = axes.iter().map(of).zip(middle.iter().zip(half));
                let past = axes.map(|((low, high), (middle, half))| {
                    let past = (low - middle).abs().max((high - middle).abs()) - half;
                    past.max(0.0)
                });
                past.fold(0.0, |all: f32, past| all + past * past).sqrt()
            };
            let others = others.iter().map(farthest).fold(f32::INFINITY, f32::min);
            (-farthest(own), others)
        }
        GraphNode::Course { low, high, .. } => (*low, *high),
        GraphNode::Sum(list) => fold(list, |a, b| (a.0 + b.0, a.1 + b.1)),
        GraphNode::Product(list) => fold(list, |a, b| {
            let corners = [a.0 * b.0, a.0 * b.1, a.1 * b.0, a.1 * b.1];
            corners
                .into_iter()
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), c| {
                    (lo.min(c), hi.max(c))
                })
        }),
        GraphNode::Min(list) => fold(list, |a, b| (a.0.min(b.0), a.1.min(b.1))),
        GraphNode::Max(list) => fold(list, |a, b| (a.0.max(b.0), a.1.max(b.1))),
        GraphNode::Abs(i) => {
            let (low, high) = of(i);
            if low >= 0.0 {
                (low, high)
            } else if high <= 0.0 {
                (-high, -low)
            } else {
                (0.0, high.max(-low))
            }
        }
        GraphNode::Clamp { of: i, low, high } => {
            let (lo, hi) = of(i);
            (lo.max(*low).min(*high), hi.max(*low).min(*high))
        }
        GraphNode::Spline { points, .. } => points
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p.y), hi.max(p.y))
            }),
        // Kept between its two ends whatever `by` is.
        GraphNode::Mix { from, to, .. } => {
            let (a, b) = (of(from), of(to));
            (a.0.min(b.0), a.1.max(b.1))
        }
    }
}
