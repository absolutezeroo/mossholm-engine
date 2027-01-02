//! `assets/blocks/<name>.ron`: how each block looks (ADR 0022), client-side data kept apart
//! from the gameplay definition in `blocks/<name>.ron`. Resolved here, without I/O, into the
//! texture array's layer list and a [`BlockAppearances`] table for the mesher.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{
    BlockFlags, BlockRegistry,
    appearance::{BlockAppearance, BlockAppearances, MAX_TINTS},
};

use crate::{ContentError, LoadError, blocks::BlockTag, pack::ENGINE_PACK_ID};

mod check;
mod entry;
mod files;
mod layers;
mod model;
mod moving;
mod pack;
pub(crate) mod particles;
mod playing;
pub(crate) mod sounds;
mod states;
mod turned;

pub use entry::{AppearanceEntry, Connect, ConnectWith, FaceName, Overlay, Parts, Textures, Tint};
use files::read_packs;
pub use layers::{OverlaidLayer, TiledTexture};
use layers::{layer_folders, used_layers};
pub use model::{ElementFace, Model, ModelElement};
pub use moving::{
    MovingPart, PartAxis, PartBox, PartCurve, PartEase, PartKey, PartMotion, PartMove, PartPose,
    PartRender,
};
use pack::Drawn;
pub use pack::{PackAppearances, TolerantAppearances};
pub(crate) use playing::meets;
pub use playing::{AnimatedStates, BlockAnimation, BlockGlow, GlowTexture, GlowingStates, Replay};
pub use states::{DrawnStates, Extra};
pub(crate) use turned::{file_name_of, state_values};
use turned::{fine_turns, lying_looks, oriented, part_variants};

/// Most layers of the block texture array, the missing-texture layer included: what Direct3D 12 takes
/// at least, and the desktop cards of Vulkan as a rule. The frames of animations, the tiles and the
/// glows come on top of the layers, as far as the card takes them (the client gives some up).
pub const MAX_TEXTURE_LAYERS: usize = 2048;
// The validation message spells it out ("at most 2047 textures", `&'static str`).
const _: () = assert!(MAX_TEXTURE_LAYERS == 2048);

/// Layer numbers a terrain vertex can carry (ADR 0022 stage C), layer 0 included: the layers,
/// then the numbers of the tiles that joining blocks choose among.
pub const MAX_LAYER_NUMBERS: usize = 1 << 12;
const _: () = assert!(MAX_LAYER_NUMBERS == 4096);
// Spelled out by `used_layers`' message too.
const _: () = assert!(MAX_TINTS == 4096);

/// The appearance of every block of a registry, ready for the client.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResolvedAppearances {
    /// Texture names in layer order, starting at layer 1: layer 0 is the engine's missing
    /// texture ([`game_voxel::appearance::MISSING_TEXTURE_LAYER`]). Only textures some block uses, sorted
    /// by name, so the same pack always gives the same layers.
    pub textures: Vec<String>,
    /// The overlaid layers, after the textures (layer `textures.len() + 1` onwards), sorted.
    pub overlaid: Vec<OverlaidLayer>,
    /// The textures played at another speed, after the overlaid layers, sorted.
    pub replays: Vec<Replay>,
    /// The textures with tiles, whose numbers follow the replays', sorted by layer.
    pub tiled: Vec<TiledTexture>,
    /// Indexed by `BlockId`, like the registry it was resolved against.
    pub blocks: BlockAppearances,
}

/// Parses, validates and resolves the engine pack's appearance files against `registry`. No
/// I/O: the caller reads the disk, as for [`load_engine_pack`](crate::blocks::load_engine_pack).
///
/// - `pack_dir` is only used in messages (`content/mossholm`).
/// - `appearance_files`: `(file name, contents)` of `assets/blocks/`, listed like `blocks/`
///   (every entry but dotfiles, a subfolder as `name/`, sorted).
/// - `texture_files`: the file names in `assets/textures/blocks/`, listed the same way (none is
///   animated: a pack with `.mossmeta` files is loaded by [`load_appearances`]). Their
///   pixels are the client's business (size checks, mipmaps); here they are only names.
///
/// Every block but `mossholm:air` needs an appearance, except a world's placeholders (flag
/// `UNKNOWN`, a block no pack defines anymore, ADR 0009), which get the missing texture and
/// may not have one. All errors are reported at once, each
/// naming its file, with the line of the offending value for unknown names. The strict check
/// of a pack against its own blocks; a client resolving the server's registry uses
/// [`parse_engine_appearances`] and [`PackAppearances::resolve`] instead.
pub fn load_engine_appearances<S: AsRef<str>>(
    pack_dir: &str,
    registry: &BlockRegistry,
    appearance_files: &[(S, S)],
    texture_files: &[S],
) -> Result<ResolvedAppearances, LoadError> {
    load_appearances(
        &[PackLooks {
            dir: pack_dir,
            id: ENGINE_PACK_ID,
            appearance_files,
            texture_files,
            texture_meta_files: &[],
            tags: &BTreeMap::new(),
        }],
        registry,
    )
}

/// One pack's look files as the caller read them (ADR 0039 amendment): its folder as shown in
/// messages, its id (the namespace of its appearance files and textures), the files of its
/// `assets/blocks/` and the file names of its `assets/textures/blocks/`, each listed like
/// `blocks/` (every entry but dotfiles, a subfolder as `name/`, sorted). A pack without these
/// folders passes empty lists.
#[derive(Clone, Copy, Debug)]
pub struct PackLooks<'a, S> {
    pub dir: &'a str,
    pub id: &'a str,
    pub appearance_files: &'a [(S, S)],
    /// The `.mossmeta` files among them may be left in: they are read from
    /// `texture_meta_files`.
    pub texture_files: &'a [S],
    /// The `.mossmeta` files of the same folder, `(file name, contents)`.
    pub texture_meta_files: &'a [(S, S)],
    /// The block tags of the packs loaded with it ([`crate::blocks::block_tags`]), which a block's
    /// `connect` may name. From the packs' files and not from the registry: a server's holds only
    /// the tags its rules read.
    pub tags: &'a BTreeMap<String, BlockTag>,
}

/// [`load_engine_appearances`] over a set of packs: each pack's file `assets/blocks/x.ron` draws
/// `<its id>:x` with its own pack's textures, named `<its id>:<stem>` in the layers; every
/// block of `registry` but air and placeholders needs a file in one of them, and the layer cap
/// counts the layers of all the packs together.
pub fn load_appearances<S: AsRef<str>>(
    packs: &[PackLooks<'_, S>],
    registry: &BlockRegistry,
) -> Result<ResolvedAppearances, LoadError> {
    let mut errors = Vec::new();
    let (entries, files_of, textures) = read_packs(packs, Some(registry), &mut errors);
    let known = textures.split();
    missing_files(packs, registry, &files_of, &mut errors);
    let used = used_layers(&layer_folders(packs), &entries, &known, &mut errors);
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    let pack = PackAppearances::build(&used, &entries, &known, packs);
    let looks: Vec<Option<Drawn>> = registry
        .ids()
        .map(|id| pack.look_of(registry, id))
        .collect();
    let blocks: Vec<BlockAppearance> = registry
        .ids()
        .zip(&looks)
        .map(|(id, look)| {
            look.as_ref().map_or(BlockAppearance::MISSING, |look| {
                oriented(registry, id, look.whole)
            })
        })
        .collect();
    let variants = registry
        .ids()
        .zip(&looks)
        .map(|(id, look)| {
            look.as_ref()
                .and_then(|look| part_variants(registry, id, look))
        })
        .collect();
    let lying = registry
        .ids()
        .zip(&blocks)
        .map(|(id, own)| lying_looks(registry, id, *own))
        .collect();
    let fluids = pack.fluid_looks(registry);
    let (tiled, joins) = pack.joins(registry);
    let offsets = pack.offsets(registry);
    let translucent = pack.translucent(registry);
    let filled_afar = pack.filled_afar(registry);
    let moving = pack.moving(registry);
    if moving.is_crowded() {
        return Err(LoadError::Invalid(vec![ContentError::OutOfRange {
            at: "moving".to_owned(),
            expected: "at most 4096 different moving boxes and 1024 different ways to hold them \
                       in all the packs, each counted once for each way its block is turned",
        }]));
    }
    let models = pack.models(registry);
    if models.is_crowded() {
        return Err(LoadError::Invalid(vec![ContentError::OutOfRange {
            at: "model".to_owned(),
            expected: "at most 8192 different faces of models in all the packs, each counted once \
                       for each way its block is turned",
        }]));
    }
    Ok(ResolvedAppearances {
        textures: pack.textures,
        overlaid: pack.overlaid,
        replays: pack.replays,
        tiled: pack.tiled,
        blocks: BlockAppearances::new(blocks)
            .with_variants(variants)
            .with_lying(lying)
            .with_fluids(fluids)
            .with_translucent(translucent)
            .with_filled_afar(filled_afar)
            .with_joins(tiled, joins)
            .with_offsets(offsets)
            .with_turns(fine_turns(registry))
            .with_moving(moving)
            .with_models(models),
    })
}

/// An error for each block of `registry` without an appearance file among `files_of`, but for air
/// and a world's placeholders.
fn missing_files<S>(
    packs: &[PackLooks<'_, S>],
    registry: &BlockRegistry,
    files_of: &BTreeSet<String>,
    errors: &mut Vec<ContentError>,
) {
    // Each missing file once, however many states its type has.
    let mut reported = BTreeSet::new();
    for (id, _, flags, _) in registry.iter().skip(1) {
        // A placeholder has no file: it is drawn with the missing texture. A block with states
        // has one file for all of them, named after its type.
        let name = file_name_of(registry, id);
        if !files_of.contains(name) && !flags.contains(BlockFlags::UNKNOWN) && reported.insert(name)
        {
            // Where the file was looked for: its namespace's pack.
            let namespace = name
                .split_once(':')
                .map_or(name, |(namespace, _)| namespace);
            let dir = packs
                .iter()
                .find(|pack| pack.id == namespace)
                .map_or(namespace, |pack| pack.dir);
            errors.push(ContentError::MissingEntry {
                at: format!("{dir}/assets/blocks"),
                name: name.to_owned(),
            });
        }
    }
}

/// Whose blocks looks are checked against ([`appearance_mistakes`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RegistryOf {
    /// The packs' own: each file draws one of its blocks, and each of its blocks has a file.
    ThesePacks,
    /// A server's, which may play with other packs, or other versions of them (ADR 0012, decision
    /// D11): a file for a block it lacks, a look joining such a block and a block without a file
    /// are no mistake. What a file says of a block it does have still has to fit that block.
    AServer,
}

/// What [`load_appearances`] refuses in the packs' files for what the blocks of `registry` are (a
/// condition on a property or a value a block has not, `translucent` on one that hides its
/// neighbours...), for a program that goes on without: [`PackAppearances::resolve`] ignores what
/// does not fit, without a word. For packs [`parse_appearances`] took: its errors would come again,
/// but for the texture layers', counted there alone.
pub fn appearance_mistakes<S: AsRef<str>>(
    packs: &[PackLooks<'_, S>],
    registry: &BlockRegistry,
    of: RegistryOf,
) -> Vec<ContentError> {
    let mut errors = Vec::new();
    let (_, files_of, _) = read_packs(packs, Some(registry), &mut errors);
    match of {
        RegistryOf::ThesePacks => missing_files(packs, registry, &files_of, &mut errors),
        RegistryOf::AServer => {
            errors.retain(|error| !matches!(error, ContentError::UnknownBlock { .. }));
        }
    }
    errors
}

/// Parses and checks the engine pack's appearance files on their own (names, textures,
/// tints, rotations, the layer cap), for [`PackAppearances::resolve`]. Same arguments and
/// errors as [`load_engine_appearances`], without the checks against a registry.
pub fn parse_engine_appearances<S: AsRef<str>>(
    pack_dir: &str,
    appearance_files: &[(S, S)],
    texture_files: &[S],
) -> Result<PackAppearances, LoadError> {
    parse_appearances(&[PackLooks {
        dir: pack_dir,
        id: ENGINE_PACK_ID,
        appearance_files,
        texture_files,
        texture_meta_files: &[],
        tags: &BTreeMap::new(),
    }])
}

/// [`parse_engine_appearances`] over a set of packs, as [`load_appearances`] reads them.
pub fn parse_appearances<S: AsRef<str>>(
    packs: &[PackLooks<'_, S>],
) -> Result<PackAppearances, LoadError> {
    let mut errors = Vec::new();
    let (entries, _, textures) = read_packs(packs, None, &mut errors);
    let known = textures.split();
    let used = used_layers(&layer_folders(packs), &entries, &known, &mut errors);
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    Ok(PackAppearances::build(&used, &entries, &known, packs))
}

#[cfg(test)]
mod animation_tests;

#[cfg(test)]
mod connect_tests;

#[cfg(test)]
mod filled_tests;

#[cfg(test)]
mod fluid_tests;

#[cfg(test)]
mod glow_tests;

#[cfg(test)]
mod model_tests;

#[cfg(test)]
mod moving_tests;

#[cfg(test)]
mod offset_tests;

#[cfg(test)]
mod parts_tests;

#[cfg(test)]
mod states_tests;

#[cfg(test)]
mod translucent_tests;

#[cfg(test)]
mod tests;
