//! What is drawn of a player: its look, with what the items it wears put over it (ADR 0100), less what all of that
//! hides.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::{Look, MAX_DRAWN_LAYERS, MAX_DRAWN_PARTS, MAX_LOOK_NAME_BYTES, SkinsDef, added_by};

/// The most names each list of a [`WornLook`] has.
pub const MAX_WORN_NAMES: usize = 16;

/// What is seen of an item on the body of who wears it, from its look (`assets/items/<name>.ron`): skin layers and
/// parts of the character, those of its own file (`gloves/neon`) or that a pack adds in `player/wardrobes/`
/// (`mymod:gloves/neon`).
///
/// ```ron
/// worn: (layers: ["mymod:helmet"], parts: ["mymod:crest"], hides: ["hair", "head_overlay"])
/// ```
#[derive(Clone, PartialEq, Eq, Default, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WornLook {
    /// The layers it puts on the skin, each in the place of the one its wearer's look has in the same category. One laid
    /// out for another body than its wearer's is passed over: an item for several bodies names one layer for each.
    #[serde(default)]
    pub layers: Vec<String>,
    /// The parts it hangs from the body, each in the place of the one its wearer's look has in the same slot.
    #[serde(default)]
    pub parts: Vec<String>,
    /// Overlays of the body and categories of layers that are not drawn meanwhile, whoever wears them, but for the
    /// body's own.
    #[serde(default)]
    pub hides: Vec<String>,
}

impl WornLook {
    /// Whether nothing is seen of it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty() && self.parts.is_empty() && self.hides.is_empty()
    }

    /// Why it cannot be, whatever the character is.
    pub(crate) fn check(&self) -> Result<(), String> {
        for (field, names) in [
            ("layers", &self.layers),
            ("parts", &self.parts),
            ("hides", &self.hides),
        ] {
            if names.len() > MAX_WORN_NAMES {
                let many = names.len();
                return Err(format!("{many} `{field}`, at most {MAX_WORN_NAMES}"));
            }
            let is_name = |name: &&String| {
                let of_name = |byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'/' | b':');
                (1..=MAX_LOOK_NAME_BYTES).contains(&name.len()) && name.bytes().all(of_name)
            };
            if let Some(name) = names.iter().find(|name| !is_name(name)) {
                return Err(format!(
                    "`{field}`: `{name}` is not 1 to {MAX_LOOK_NAME_BYTES} bytes of [a-z0-9_/:]"
                ));
            }
        }
        Ok(())
    }
}

/// What is drawn of a player.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Dressed {
    /// Its layers and its parts, its own and those of what it wears. It may have more of them than a look a
    /// player declares ([`MAX_DRAWN_LAYERS`], [`MAX_DRAWN_PARTS`]).
    pub look: Look,
    /// What is hidden: overlays of its shape, and the categories already left out of the look.
    pub hidden: BTreeSet<String>,
}

impl SkinsDef {
    /// `look` with `worn` over it, what comes first of two that take one place being the one seen. The body stays
    /// whatever is worn, as whatever is declared (`BodyShape::body`). Names this character does not have
    /// are passed over ([`Self::unknown_to`] tells them).
    #[must_use]
    pub fn dressed<'a>(
        &self,
        look: &Look,
        worn: impl IntoIterator<Item = &'a WornLook>,
    ) -> Dressed {
        let none = BTreeMap::new();
        let body = (self.shapes.get(&look.shape)).map_or(&none, |shape| &shape.body);
        // The body first, then what is worn, then the look's own: past the most drawn, the last are left out.
        let mut layers: BTreeMap<String, String> = (look.layers.iter())
            .filter(|(category, _)| body.contains_key(*category))
            .map(|(category, id)| (category.clone(), id.clone()))
            .collect();
        let mut wear = |category: &String, id: &String| {
            if layers.len() < MAX_DRAWN_LAYERS && !layers.contains_key(category) {
                layers.insert(category.clone(), id.clone());
            }
        };
        let mut parts = BTreeSet::new();
        let mut slots = BTreeSet::new();
        let mut hang = |id: &String| {
            let slot = self.parts.get(id).map(|part| part.slot.as_str());
            if parts.len() < MAX_DRAWN_PARTS && slot.is_some_and(|slot| slots.insert(slot)) {
                parts.insert(id.clone());
            }
        };
        let mut hidden: BTreeSet<&str> = BTreeSet::new();
        let worn: Vec<&WornLook> = worn.into_iter().collect();
        for item in &worn {
            for id in &item.layers {
                if let Some(layer) = self.layers.get(id)
                    && layer.shape == look.shape
                    && !body.contains_key(&layer.category)
                {
                    wear(&layer.category, id);
                }
            }
            item.parts.iter().for_each(&mut hang);
            hidden.extend(item.hides.iter().map(String::as_str));
        }
        for (category, id) in &look.layers {
            wear(category, id);
        }
        look.parts.iter().for_each(&mut hang);
        let drawn = parts.iter().filter_map(|id| self.parts.get(id));
        hidden.extend(drawn.flat_map(|part| part.hides.iter().map(String::as_str)));
        layers.retain(|category, _| {
            body.contains_key(category) || !hidden.contains(category.as_str())
        });
        let hidden = hidden.into_iter().map(str::to_owned).collect();
        Dressed {
            look: Look {
                shape: look.shape.clone(),
                layers,
                colors: look.colors.clone(),
                parts,
            },
            hidden,
        }
    }

    /// What `worn` names that this character does not have, or that is never seen, a line each.
    #[must_use]
    pub fn unknown_to(&self, worn: &WornLook) -> Vec<String> {
        let mut said = Vec::new();
        for id in &worn.layers {
            match self.layers.get(id) {
                None => said.push(format!("no layer `{id}`")),
                Some(layer) => {
                    let category = &layer.category;
                    if worn.hides.contains(category) {
                        said.push(format!(
                            "its layer `{id}` is of `{category}`, which it hides"
                        ));
                    }
                    if (self.shapes.get(&layer.shape))
                        .is_some_and(|shape| shape.body.contains_key(category))
                    {
                        said.push(format!(
                            "its layer `{id}` is of `{category}`, where the body's own stays"
                        ));
                    }
                }
            }
        }
        let parts = worn.parts.iter().filter(|id| !self.parts.contains_key(*id));
        said.extend(parts.map(|id| format!("no part `{id}`")));
        let hidden = worn.hides.iter().filter(|name| {
            let mut overlays = self.shapes.values().flat_map(|shape| &shape.overlays);
            !self.categories.contains(name) && !overlays.any(|overlay| overlay == *name)
        });
        said.extend(hidden.map(|name| format!("hides `{name}`, no category nor overlay")));
        said
    }
}

/// The packs that `worn` names something of.
pub fn packs_of(worn: &WornLook) -> impl Iterator<Item = &str> {
    let names = worn.layers.iter().chain(&worn.parts).chain(&worn.hides);
    names.filter_map(|name| added_by(name))
}
