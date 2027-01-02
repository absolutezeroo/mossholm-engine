//! The `where` of a pack's file: the places where a field is above 0. Whatever a pack may put in some
//! places only says so with one, and what an unknown field means is decided here alone.

use game_content::worldgen::FieldGraph;

use super::Program;

/// Where something may be.
pub(crate) enum Mask {
    Everywhere,
    /// There where the field is above 0.
    Where(Program<1>),
    /// The field does not exist. A validated file names none such.
    Nowhere,
}

/// Whether the field of a mask, worth `value` in some place, holds it.
pub(crate) fn holds(value: f32) -> bool {
    value > 0.0
}

impl Mask {
    /// The mask that names `field`; everywhere for one that names none.
    pub(crate) fn new(seed: u64, graph: &FieldGraph, field: Option<&str>) -> Self {
        match field.map(|name| graph.field(name)) {
            None => Self::Everywhere,
            Some(Some(node)) => Self::Where(Program::new(seed, graph, [node])),
            Some(None) => Self::Nowhere,
        }
    }

    /// Whether it holds the place where `value` gives what its field is worth: asked only when there is one.
    pub(crate) fn is_in(&self, value: impl FnOnce(&Program<1>) -> f32) -> bool {
        match self {
            Self::Everywhere => true,
            Self::Where(field) => holds(value(field)),
            Self::Nowhere => false,
        }
    }

    /// Whether it holds the block column `(x, z)`, by a field that reads no fluid.
    pub(crate) fn is_at(&self, x: i32, z: i32) -> bool {
        self.is_in(|field| {
            let [value] = field.at(x, z);
            value
        })
    }

    /// Keeps the items whose place, given by `place`, it holds, by a field that reads no fluid.
    pub(crate) fn retain<T>(&self, items: &mut Vec<T>, place: impl Fn(&T) -> (i32, i32)) {
        match self {
            Self::Everywhere => {}
            Self::Where(field) => {
                let places: Vec<(i32, i32)> = items.iter().map(place).collect();
                let mut values = field.over(&places).into_iter();
                items.retain(|_| values.next().is_some_and(|[value]| holds(value)));
            }
            Self::Nowhere => items.clear(),
        }
    }
}

#[cfg(test)]
mod tests;
