//! The packs' appearances resolved into the mesher's tables, for every state of a registry.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use game_voxel::{
    BlockFlags, BlockId, BlockRegistry,
    appearance::{BlockAppearance, BlockAppearances, FaceFlags, FaceTexture, FluidLook, Offset},
    tiles::{Joins, Tiled},
};

use super::entry::{AppearanceEntry, Connect, ConnectWith, OffsetEntry, Textures};
use super::files::PackTextures;
use super::layers::{Layers, OverlaidLayer, TiledTexture, UsedLayers};
use super::playing::{BlockAnimation, BlockGlow, GlowTexture, OWN_SPEED, Replay, meets, replay_of};
use super::states::Drawing;
use super::turned::{
    file_name_of, fine_turns, lying_looks, missing_tinted, oriented, part_variants, state_values,
    takes_filled_afar, takes_offset, takes_translucent,
};
use super::{PackLooks, model, moving};
use crate::texture_meta::TextureAnimation;
use crate::{
    blocks::{BlockTag, Condition},
    parse_hex_color,
};

/// The engine pack's appearances, checked on their own and turned into texture layers, before
/// any registry (ADR 0012 amendment of 2026-12-12, decision D11): a networked
/// client reads them at start-up, builds its texture array from [`textures`](Self::textures),
/// and gives each block of the registry the server sends its appearance by name
/// ([`resolve`](Self::resolve)). A block the client has no file for still plays with the
/// server's flags; a file no block of that registry names is ignored.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackAppearances {
    /// Texture names in layer order, starting at layer 1 (layer 0 is the missing texture):
    /// every texture an appearance file uses, sorted by name.
    pub textures: Vec<String>,
    /// The overlaid layers, after the textures (layer `textures.len() + 1` onwards), sorted:
    /// the client composes each from its two textures.
    pub overlaid: Vec<OverlaidLayer>,
    /// The textures played at another speed than their own or without their glow, after the
    /// overlaid layers, sorted.
    pub replays: Vec<Replay>,
    /// The textures with tiles among [`textures`](Self::textures), sorted by layer: each image
    /// is then a vertical strip of tiles.
    pub tiled: Vec<TiledTexture>,
    /// The animated textures among [`textures`](Self::textures): each image is then a vertical
    /// strip of frames.
    pub animations: BTreeMap<String, TextureAnimation>,
    /// The glows of the [`textures`](Self::textures), by the texture's name.
    pub glows: BTreeMap<String, GlowTexture>,
    /// The layers of the [`textures`](Self::textures) a translucent block or fluid draws: their
    /// alpha is how opaque a texel is, not where the texture has holes.
    pub blended: BTreeSet<u16>,
    /// The layers of the [`textures`](Self::textures) whose holes are closed from afar
    /// (`filled_afar`).
    pub filled: BTreeSet<u16>,
    /// Each file's appearance, by block name (`ns:block`).
    pub(super) by_name: BTreeMap<String, Look>,
    /// The block tags the looks' `connect` names, with their members ([`PackLooks::tags`]).
    tags: BTreeMap<String, BlockTag>,
}

/// A file's appearance as mesher data.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Look {
    /// In the states no entry of `states` names.
    own: Drawn,
    /// The looks of its file's `states`: the first whose condition a state meets.
    states: Vec<(BTreeMap<String, Condition>, Drawn)>,
    /// How fast its textures play, by state.
    animation: Option<BlockAnimation>,
    /// In which states they glow.
    glow: Option<BlockGlow>,
    /// Who it joins: its file's `connect`, or its own kind when a texture of it has tiles.
    connect: Option<Connect>,
    /// Where it stands in its cell.
    offset: Option<Offset>,
    pub(super) moving: Vec<moving::Part>,
    pub(super) model: Option<model::Placed>,
    /// Whether its shape is drawn beside its moving parts and its model.
    pub(super) body: bool,
    /// Whether its holes are closed from afar.
    filled_afar: bool,
}

/// One look: the whole block's, and its parts' when it has `parts`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Drawn {
    pub(super) whole: BlockAppearance,
    /// Base, middle and tip.
    pub(super) parts: Option<[BlockAppearance; 3]>,
    pub(super) fluid: Option<FluidLook>,
    pub(super) translucent: bool,
}

impl Look {
    fn all(&self) -> impl Iterator<Item = Drawn> {
        std::iter::once(self.own).chain(self.states.iter().map(|&(_, drawn)| drawn))
    }

    /// The layers it draws blended, its moving parts' with it.
    fn blended(&self) -> BTreeSet<u16> {
        let looks: Vec<Drawn> = self.all().collect();
        let moving = self.moving.iter().flat_map(|part| part.blended(&looks));
        let still = looks.iter().flat_map(|look| look.blended());
        still.chain(moving).collect()
    }

    /// The layers it draws with their holes closed from afar.
    fn filled(&self) -> impl Iterator<Item = u16> {
        self.all()
            .filter(|_| self.filled_afar)
            .flat_map(|look| look.whole.faces.map(|face| face.layer))
    }

    /// The look in the state whose values are `values`.
    fn of(&self, values: &BTreeMap<&str, &str>) -> Drawn {
        self.states
            .iter()
            .find(|(when, _)| meets(when, values))
            .map_or(self.own, |&(_, drawn)| drawn)
    }
}

impl Drawn {
    /// The layers it draws blended: a translucent block's, a translucent fluid's still faces and
    /// its flow, none for any other look.
    fn blended(self) -> impl Iterator<Item = u16> {
        let fluid = self.fluid.filter(|fluid| fluid.translucent);
        let blends = self.translucent || fluid.is_some();
        let looks = std::iter::once(self.whole).chain(self.parts.into_iter().flatten());
        looks
            .filter(move |_| blends)
            .flat_map(|look| look.faces.map(|face| face.layer))
            .chain(fluid.and_then(|fluid| fluid.flow))
    }

    /// The look with every layer replaced by the number `replayed` gives for it, if any.
    fn replayed(mut self, replayed: impl Fn(u16) -> Option<u16>) -> Self {
        let flow = self.fluid.as_mut().and_then(|fluid| fluid.flow.as_mut());
        let parts = self.parts.iter_mut().flatten();
        let faces = std::iter::once(&mut self.whole)
            .chain(parts)
            .flat_map(|appearance| &mut appearance.faces)
            .map(|face| &mut face.layer);
        for layer in faces.chain(flow) {
            if let Some(number) = replayed(*layer) {
                *layer = number;
            }
        }
        self
    }
}

/// A registry's appearances resolved tolerantly ([`PackAppearances::resolve`]).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct TolerantAppearances {
    /// Indexed by `BlockId`, like the registry.
    pub blocks: BlockAppearances,
    /// The blocks drawn with the missing texture for want of a local file (placeholders and
    /// air excluded), in id order: the client logs each once.
    pub missing: Vec<String>,
}

impl PackAppearances {
    pub(super) fn build<S>(
        used: &UsedLayers<'_>,
        entries: &BTreeMap<String, AppearanceEntry>,
        known: &PackTextures,
        packs: &[PackLooks<'_, S>],
    ) -> Self {
        let tilings = &known.tilings;
        // At most `MAX_LAYER_NUMBERS` in all (checked by `used_layers`): each fits in u16.
        let number = |i: usize| u16::try_from(i + 1).unwrap_or(u16::MAX);
        let layers = Layers {
            textures: used
                .textures
                .iter()
                .enumerate()
                .map(|(i, &name)| (name, number(i)))
                .collect(),
            overlaid: used
                .overlaid
                .iter()
                .enumerate()
                .map(|(i, &pair)| (pair, number(used.textures.len() + i)))
                .collect(),
        };
        let layer_of = |name: &str| layers.textures.get(name).copied().unwrap_or_default();
        let replays: Vec<Replay> = used
            .replays
            .iter()
            .map(|&(name, speed, glows)| Replay {
                layer: layer_of(name),
                speed,
                glows,
            })
            .collect();
        let first_replay = used.textures.len() + used.overlaid.len();
        let mut next = first_replay + replays.len();
        let tiled: Vec<TiledTexture> = used
            .textures
            .iter()
            .filter_map(|&name| Some((name, tilings.get(name)?)))
            .map(|(name, tiling)| TiledTexture {
                layer: layer_of(name),
                first: tiling.method().map(|method| {
                    let first = number(next);
                    next += usize::from(method.tiles());
                    first
                }),
                tiling: tiling.clone(),
            })
            .collect();
        let connect_of = |entry: &AppearanceEntry| {
            entry.connect.clone().or_else(|| {
                let tiled = entry
                    .played_textures()
                    .any(|name| tilings.get(name).is_some_and(|t| t.method().is_some()));
                let translucent = entry.drawings().any(|look| look.translucent);
                // Nothing would close a state seen whole beside one seen through.
                let some_only = translucent && !entry.drawings().all(|look| look.translucent);
                (tiled || translucent).then(|| Connect {
                    with: if some_only {
                        ConnectWith::SameState
                    } else {
                        ConnectWith::SameBlock
                    },
                    inner_faces: !translucent,
                    ..Connect::default()
                })
            })
        };
        let by_name: BTreeMap<String, Look> = entries
            .iter()
            .map(|(name, entry)| {
                let fluid = entry.fluid.as_ref().map(|fluid| fluid.look(&layers));
                let drawn = |look: Drawing<'_>| Drawn {
                    whole: resolve(look, look.textures, &layers),
                    parts: look.extras.parts.map(|parts| {
                        parts
                            .all()
                            .map(|(_, textures)| resolve(look, textures, &layers))
                    }),
                    fluid,
                    translucent: look.translucent,
                };
                let states = entry.states.iter();
                let look = Look {
                    own: drawn(entry.drawing()),
                    states: states
                        .map(|states| (states.when.clone(), drawn(entry.drawing_of(states))))
                        .collect(),
                    animation: entry.animation.clone(),
                    glow: entry.glow.clone(),
                    connect: connect_of(entry),
                    offset: entry.offset.map(OffsetEntry::offset),
                    moving: moving::parts(entry, &layers),
                    model: model::placed(entry, &layers),
                    body: entry.body,
                    filled_afar: entry.filled_afar,
                };
                (name.clone(), look)
            })
            .collect();
        let connects = by_name.values().filter_map(|look| look.connect.as_ref());
        let named = connects.filter_map(|connect| match &connect.with {
            ConnectWith::Tag(tag) => Some(tag),
            _ => None,
        });
        let tags = named
            .filter_map(|tag| packs.iter().find_map(|pack| pack.tags.get_key_value(tag)))
            .map(|(id, tag)| (id.clone(), tag.clone()))
            .collect();
        Self {
            blended: by_name.values().flat_map(Look::blended).collect(),
            filled: by_name.values().flat_map(Look::filled).collect(),
            textures: used.textures.iter().map(|&name| name.to_owned()).collect(),
            overlaid: used
                .overlaid
                .iter()
                .map(|&(base, overlay)| OverlaidLayer {
                    base: base.to_owned(),
                    overlay: overlay.to_owned(),
                })
                .collect(),
            by_name,
            tags,
            animations: used
                .textures
                .iter()
                .filter_map(|&name| Some((name.to_owned(), known.animations.get(name)?.clone())))
                .collect(),
            glows: used
                .textures
                .iter()
                .filter_map(|&name| Some((name.to_owned(), known.glows.get(name)?.clone())))
                .collect(),
            replays,
            tiled,
        }
    }

    /// The tiles of each layer number and who each state joins, for
    /// [`BlockAppearances::with_joins`]; the states of a type share theirs.
    pub(super) fn joins(
        &self,
        registry: &BlockRegistry,
    ) -> (Vec<Option<Tiled>>, Vec<Option<Arc<Joins>>>) {
        let mut tiled = Vec::new();
        for texture in &self.tiled {
            if let (Some(first), Some(method)) = (texture.first, texture.tiling.method()) {
                tiled.resize(usize::from(texture.layer) + 1, None);
                if let Some(slot) = tiled.last_mut() {
                    *slot = Some(Tiled { first, method });
                }
            }
        }
        let mut of_type: BTreeMap<&str, Arc<Joins>> = BTreeMap::new();
        let joins = registry
            .ids()
            .map(|id| {
                let name = file_name_of(registry, id);
                let connect = self.by_name.get(name)?.connect.as_ref()?;
                if connect.with == ConnectWith::SameState {
                    return Some(Arc::new(connect.joins(registry, &self.tags, id)));
                }
                Some(Arc::clone(of_type.entry(name).or_insert_with(|| {
                    Arc::new(connect.joins(registry, &self.tags, id))
                })))
            })
            .collect();
        (tiled, joins)
    }

    /// How each state's look stands in its cell, from its block's file; none for a state that
    /// must stay in its place ([`takes_offset`]).
    pub(super) fn offsets(&self, registry: &BlockRegistry) -> Vec<Option<Offset>> {
        registry
            .ids()
            .map(|id| {
                let offset = self.by_name.get(file_name_of(registry, id))?.offset?;
                takes_offset(registry, id, offset).then_some(offset)
            })
            .collect()
    }

    /// Which states are drawn blended, from their block's file; never one that
    /// [must not](takes_translucent), whatever its file says.
    pub(super) fn translucent(&self, registry: &BlockRegistry) -> Vec<bool> {
        let drawn = |id| {
            self.look_of(registry, id)
                .is_some_and(|look| look.translucent)
        };
        registry
            .ids()
            .map(|id| takes_translucent(registry, id) && drawn(id))
            .collect()
    }

    /// Which states have their holes closed from afar, from their block's file; never one that
    /// [must not](takes_filled_afar), whatever its file says.
    pub(super) fn filled_afar(&self, registry: &BlockRegistry) -> Vec<bool> {
        registry
            .ids()
            .map(|id| {
                self.by_name
                    .get(file_name_of(registry, id))
                    .is_some_and(|look| look.filled_afar && look.body)
                    && takes_filled_afar(registry, id)
            })
            .collect()
    }

    /// Each state's fluid look, from its block's file; none for a block that is no fluid.
    pub(super) fn fluid_looks(&self, registry: &BlockRegistry) -> Vec<Option<FluidLook>> {
        registry
            .ids()
            .map(|id| {
                registry.fluid(id)?;
                let look = self.look_of(registry, id)?.fluid?;
                Some(FluidLook {
                    sky_light: registry.sky_cap(id),
                    ..look
                })
            })
            .collect()
    }

    /// The look of state `id` from its block's file, before its orientation.
    pub(super) fn look_of(&self, registry: &BlockRegistry, id: BlockId) -> Option<Drawn> {
        let look = self.by_name.get(file_name_of(registry, id))?;
        if look.states.is_empty() && look.animation.is_none() && look.glow.is_none() {
            return Some(look.own);
        }
        let values = state_values(registry, id);
        Some(self.played(look, look.of(&values), &values))
    }

    /// `drawn`, of the block whose look is `look`, with its textures played and glowing as they
    /// are in the state whose values are `values`.
    pub(super) fn played(&self, look: &Look, drawn: Drawn, values: &BTreeMap<&str, &str>) -> Drawn {
        let animation = look.animation.as_ref();
        let speed = animation.map_or(OWN_SPEED, |animation| animation.speed_in(values));
        let glows = look.glow.as_ref().is_none_or(|glow| glow.on_in(values));
        drawn.replayed(|layer| self.replayed(layer, speed, glows))
    }

    /// The number of the texture on `layer` played at `speed`, with its glow or not; `None`
    /// where that is its layer's own way, or no texture's (an overlaid layer).
    fn replayed(&self, layer: u16, speed: i32, glows: bool) -> Option<u16> {
        let name = self.textures.get(usize::from(layer).checked_sub(1)?)?;
        let (speed, glows) = replay_of(
            self.animations.contains_key(name),
            self.glows.get(name),
            speed,
            glows,
        )?;
        let replay = Replay {
            layer,
            speed,
            glows,
        };
        // Sorted by name, as the layers are.
        let at = self.replays.binary_search(&replay).ok()?;
        u16::try_from(self.textures.len() + self.overlaid.len() + at + 1).ok()
    }

    /// Every block of `registry` gets the appearance of the file of its name. A block without
    /// one is drawn with the missing texture tinted by its map colour (it keeps the registry's
    /// flags: prediction and culling never depend on local files), a world's placeholder
    /// (`UNKNOWN`) and air with the plain missing texture; files for blocks the registry does
    /// not have are ignored.
    pub fn resolve(&self, registry: &BlockRegistry) -> TolerantAppearances {
        let mut missing = Vec::new();
        let variants = registry
            .ids()
            .map(|id| {
                self.look_of(registry, id)
                    .and_then(|look| part_variants(registry, id, &look))
            })
            .collect();
        let blocks: Vec<BlockAppearance> = registry
            .iter()
            .map(|(id, _, flags, color)| {
                let file = file_name_of(registry, id);
                match self.look_of(registry, id) {
                    Some(look) => oriented(registry, id, look.whole),
                    None if id == BlockId::AIR || flags.contains(BlockFlags::UNKNOWN) => {
                        BlockAppearance::MISSING
                    }
                    None => {
                        // Each type once, however many states it has.
                        if !missing.iter().any(|name: &String| name == file) {
                            missing.push(file.to_owned());
                        }
                        missing_tinted(color)
                    }
                }
            })
            .collect();
        // A branching block without its file lies as it stands: its missing look.
        let lying = registry
            .ids()
            .zip(&blocks)
            .map(|(id, own)| lying_looks(registry, id, *own))
            .collect();
        let (tiled, joins) = self.joins(registry);
        TolerantAppearances {
            blocks: BlockAppearances::new(blocks)
                .with_variants(variants)
                .with_lying(lying)
                .with_fluids(self.fluid_looks(registry))
                .with_translucent(self.translucent(registry))
                .with_filled_afar(self.filled_afar(registry))
                .with_joins(tiled, joins)
                .with_offsets(self.offsets(registry))
                .with_turns(fine_turns(registry))
                .with_moving(self.moving(registry))
                .with_models(self.models(registry)),
            missing,
        }
    }
}

/// A checked look as mesher data, drawn with `textures` (its own, or one of its parts').
pub(super) fn resolve(
    look: Drawing<'_>,
    textures: &Textures,
    layers: &Layers<'_>,
) -> BlockAppearance {
    let mut appearance = BlockAppearance::MISSING;
    for (_, name, faces) in textures.slots() {
        let layer = layers.textures.get(name).copied().unwrap_or_default();
        for &face in faces {
            appearance.faces[face as usize] = FaceTexture {
                layer,
                flags: FaceFlags::default(),
            };
        }
    }
    if let Some(tint) = look.extras.tint {
        for face in &tint.faces {
            let flags = &mut appearance.faces[face.face() as usize].flags;
            *flags = flags.union(FaceFlags::TINTED);
        }
        appearance.tint = parse_hex_color(&tint.color).unwrap_or([255; 3]);
    }
    for face in look.extras.random_rotation.into_iter().flatten() {
        appearance.random_rotation[face.face() as usize] = true;
    }
    if let Some(overlay) = look.extras.overlay {
        for face in &overlay.faces {
            let face = face.face();
            let pair = (look.textures.texture_of(face), overlay.texture.as_str());
            let slot = &mut appearance.faces[face as usize];
            slot.layer = layers.overlaid.get(&pair).copied().unwrap_or_default();
            slot.flags = slot.flags.union(FaceFlags::OVERLAY);
        }
    }
    appearance
}
