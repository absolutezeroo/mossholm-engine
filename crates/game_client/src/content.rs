//! Loading the game content from disk. Kept apart from Bevy code: the Bevy prelude has its own
//! `context` extension trait, which would clash with `anyhow::Context`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;
use bevy::log::{error, warn};
use game_content::config::DefaultContentDirs;
use game_content::{
    animations::{AnimationPack, CharacterAnimations, MAX_CLIP_MODEL_BYTES},
    blocks::PackTexts,
    catalogue::{Catalogue, CataloguePack},
    creature_looks::{CreatureLookPack, CreatureLooks, ModelUse},
    critters::{CritterKinds, CritterPack},
    item_looks::{
        EveryItem, ItemDrawn, ItemLook, ItemLookPack, MAX_ITEM_MODEL_BYTES, MAX_ITEM_PICTURE_SIDE,
    },
    lang::{
        LanguageSource, Languages, MAX_LANGUAGE_FILE_BYTES, MAX_LANGUAGE_FILES, parse_languages,
    },
    listing::folder_listing,
    lying_looks::LyingLooks,
    pack::PackManifest,
    particles::{PICTURES, ParticlePack, Particles, picture_problem},
    screens::{MAX_SCREEN_TEXTURE_SIDE, Screen, ScreenPack},
    skies::{
        SkyPack,
        looks::{IMAGES, MAX_PICTURE_BYTES, SkyLook, image_problem},
    },
    skins::{
        MAX_BODY_MODEL_BYTES, MAX_PART_MODEL_BYTES, SkinsDef, WardrobePack, add_wardrobes, added_by,
    },
    sounds::{MAX_RECORDING_BYTES, RECORDINGS, SoundPack, Sounds},
    status_looks::{StatusLookPack, StatusLooks},
    texture_meta::{MAX_ANIMATION_FRAMES, MAX_TILES, is_texture_meta},
    worn_looks::WornSlotLooks,
};
use game_voxel::BlockRegistry;

use crate::block_textures::look_files::{LookFiles, PackLookFiles};
use crate::block_textures::{BlockTextures, DecodedTexture, OverlaidTexture, TEXTURE_SIZE};

/// The content folder the client read, where what is read again is read from.
#[derive(bevy::prelude::Resource, Clone, Debug)]
pub struct ContentDir(pub PathBuf);

/// Loads the registry of the default folder ([`default_content_dir`]) as a server does for a
/// world that chose no add-on pack (ADR 0072: the engine pack, the game and what they need; the
/// folder's other packs are left out): tests and tools only. A playing client never builds a registry: it receives
/// the server's with the pre-game handshake (ADR 0012).
pub fn load_shipped_registry() -> anyhow::Result<BlockRegistry> {
    let mut files = pack_files(&default_content_dir())?;
    let texts = files.iter().map(|pack| (&*pack.dir, &*pack.manifest));
    let manifests =
        game_content::blocks::parse_manifests(texts).context("loading the content packs")?;
    let chosen = game_content::blocks::choose_packs(&manifests, &Default::default())
        .context("choosing the content packs")?;
    // `parse_manifests` gives one manifest per pack, in the order of `files`.
    let mut wanted = manifests.iter().map(|one| chosen.load.contains(&one.id));
    files.retain(|_| wanted.next().unwrap_or(false));
    let loaded =
        game_content::blocks::load_packs(&sources(&files)).context("loading the content packs")?;
    Ok(loaded.registry)
}

/// Every pack's screens (ADR 0071) by `pack:name`: definitions, looks and the names of their
/// textures. A pack without those folders has none.
pub fn load_screens(content_dir: &Path) -> anyhow::Result<BTreeMap<String, Screen>> {
    struct Files {
        dir: String,
        manifest: PackManifest,
        definitions: Vec<(String, String)>,
        looks: Vec<(String, String)>,
        textures: Vec<String>,
    }
    let files = pack_folders(content_dir)?
        .into_iter()
        .map(|id| {
            let dir = content_dir.join(&id);
            let path = dir.join("pack.ron");
            let manifest = game_content::pack::parse_manifest(&read_file(&path)?)
                .map_err(|error| anyhow::anyhow!("{}:{error}", path.display()))?;
            Ok(Files {
                dir: dir.display().to_string(),
                manifest,
                definitions: read_optional_folder(&dir.join("screens"), read_block_files)?,
                looks: read_optional_folder(&dir.join("assets/screens"), read_block_files)?,
                textures: read_optional_folder(&dir.join("assets/textures/gui"), list_files)?,
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    for pack in &files {
        let gui = Path::new(&pack.dir).join("assets/textures/gui");
        for name in &pack.textures {
            if name.ends_with(".png") {
                check_screen_texture(&gui.join(name))?;
            }
        }
    }
    let packs: Vec<_> = files
        .iter()
        .map(|pack| ScreenPack {
            dir: &pack.dir,
            manifest: &pack.manifest,
            definitions: &pack.definitions,
            looks: &pack.looks,
            textures: &pack.textures,
        })
        .collect();
    game_content::screens::load_screens(&packs).context("loading the screens")
}

/// A sky's look and the images it shows, by name.
#[derive(Default)]
pub struct DrawnLook {
    pub look: SkyLook,
    pub images: BTreeMap<String, Arc<DecodedTexture>>,
}

/// What the skies of every pack look like (ADR 0080), by `pack:name`. A pack without the folder has
/// none.
pub fn load_sky_looks(
    content_dir: &Path,
    packs: Option<&BTreeSet<String>>,
) -> anyhow::Result<BTreeMap<String, DrawnLook>> {
    let read = pack_folders(content_dir)?
        .into_iter()
        .map(|id| {
            let dir = content_dir.join(&id);
            let path = dir.join("pack.ron");
            let manifest = game_content::pack::parse_manifest(&read_file(&path)?)
                .map_err(|error| anyhow::anyhow!("{}:{error}", path.display()))?;
            let files = read_optional_folder(&dir.join("assets/skies"), read_block_files)?;
            Ok((dir.display().to_string(), manifest, files))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let packs: Vec<_> = read
        .iter()
        .filter(|(_, manifest, _)| packs.is_none_or(|packs| packs.contains(&manifest.id)))
        .map(|(dir, manifest, files)| SkyPack {
            dir,
            manifest,
            files,
        })
        .collect();
    let mut pictures = SkyPictures::default();
    game_content::skies::looks::load_sky_looks(&packs)
        .context("loading what the skies look like")?
        .into_iter()
        .map(|(name, look)| {
            let images = (look.images())
                .map(|(image, squares)| {
                    Ok((
                        image.to_owned(),
                        pictures.read(content_dir, image, squares)?,
                    ))
                })
                .collect::<anyhow::Result<_>>()
                .with_context(|| format!("the sky `{name}`"))?;
            Ok((name, DrawnLook { look, images }))
        })
        .collect()
}

/// The pictures of the skies read so far: many looks may name the same one.
#[derive(Default)]
struct SkyPictures {
    read: BTreeMap<String, Arc<DecodedTexture>>,
    bytes: u64,
}

impl SkyPictures {
    /// The image `name`, `squares` of them side by side: its size, and that of every picture
    /// together, is checked before it is decoded.
    fn read(
        &mut self,
        content_dir: &Path,
        name: &str,
        squares: u16,
    ) -> anyhow::Result<Arc<DecodedTexture>> {
        let path = texture_path(content_dir, IMAGES, name)?;
        let known = self.read.get(name);
        let (width, height) = match known {
            Some(picture) => (picture.width, picture.height),
            None => image::image_dimensions(&path)
                .with_context(|| format!("reading {}", path.display()))?,
        };
        if let Some(problem) = image_problem(width, height, squares) {
            anyhow::bail!("{}: {problem}", path.display());
        }
        if let Some(picture) = known {
            return Ok(Arc::clone(picture));
        }
        self.bytes = (u64::from(width) * u64::from(height) * 4).saturating_add(self.bytes);
        if self.bytes > MAX_PICTURE_BYTES {
            anyhow::bail!(
                "{}: the pictures of the skies hold more than {MAX_PICTURE_BYTES} bytes together",
                path.display()
            );
        }
        let picture = Arc::new(decode_png(name, &path)?);
        self.read.insert(name.to_owned(), Arc::clone(&picture));
        Ok(picture)
    }
}

/// The particles of a set of packs, and the pictures they show, by name.
#[derive(Default)]
pub struct ParticleLooks {
    pub particles: Particles,
    pub pictures: BTreeMap<String, DecodedTexture>,
}

/// What every pack says of its particles (ADR 0083), or those of `packs` alone. A pack without the
/// folder has none.
pub fn load_particle_looks(
    content_dir: &Path,
    packs: Option<&BTreeSet<String>>,
) -> anyhow::Result<ParticleLooks> {
    let read = pack_folders(content_dir)?
        .into_iter()
        .map(|id| {
            let dir = content_dir.join(&id);
            let path = dir.join("pack.ron");
            let manifest = game_content::pack::parse_manifest(&read_file(&path)?)
                .map_err(|error| anyhow::anyhow!("{}:{error}", path.display()))?;
            let effects = read_optional_folder(&dir.join("assets/particles"), read_block_files)?;
            let looks = read_optional_folder(&dir.join("assets/blocks"), read_block_files)?;
            Ok((dir.display().to_string(), manifest, effects, looks))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let packs: Vec<_> = read
        .iter()
        .filter(|(_, manifest, ..)| packs.is_none_or(|packs| packs.contains(&manifest.id)))
        .map(|(dir, manifest, effects, block_looks)| ParticlePack {
            dir,
            manifest,
            effects,
            block_looks,
        })
        .collect();
    let particles =
        game_content::particles::load_particles(&packs).context("loading the particles")?;
    let pictures = (particles.pictures().into_iter())
        .map(|(name, images)| {
            let picture = particle_picture(content_dir, name, images)?;
            Ok((name.to_owned(), picture))
        })
        .collect::<anyhow::Result<_>>()?;
    Ok(ParticleLooks {
        particles,
        pictures,
    })
}

/// How every pack shows statuses and harms (ADR 0086), or those of `packs` alone. A pack without the
/// folders says nothing of them.
pub fn load_status_looks(
    content_dir: &Path,
    packs: Option<&BTreeSet<String>>,
) -> anyhow::Result<StatusLooks> {
    let read = pack_folders(content_dir)?
        .into_iter()
        .map(|id| {
            let dir = content_dir.join(&id);
            let path = dir.join("pack.ron");
            let manifest = game_content::pack::parse_manifest(&read_file(&path)?)
                .map_err(|error| anyhow::anyhow!("{}:{error}", path.display()))?;
            let statuses = read_optional_folder(&dir.join("assets/statuses"), read_block_files)?;
            let harms = read_optional_folder(&dir.join("assets/harms"), read_block_files)?;
            Ok((dir.display().to_string(), manifest, statuses, harms))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let packs: Vec<_> = read
        .iter()
        .filter(|(_, manifest, ..)| packs.is_none_or(|packs| packs.contains(&manifest.id)))
        .map(|(dir, manifest, statuses, harms)| StatusLookPack {
            dir,
            manifest,
            statuses,
            harms,
        })
        .collect();
    let looks = game_content::status_looks::load_status_looks(&packs)
        .context("loading the looks of statuses and harms")?;
    for icon in looks
        .statuses
        .values()
        .filter_map(|look| look.icon.as_ref())
    {
        check_screen_texture(&texture_path(content_dir, "assets/textures/gui", icon)?)?;
    }
    Ok(looks)
}

/// The tabs every pack gives the catalogue (ADR 0099), or `packs` alone. A pack without the folder has none.
pub fn load_catalogue(
    content_dir: &Path,
    packs: Option<&BTreeSet<String>>,
) -> anyhow::Result<Catalogue> {
    let read = pack_folders(content_dir)?
        .into_iter()
        .map(|id| {
            let dir = content_dir.join(&id);
            let path = dir.join("pack.ron");
            let manifest = game_content::pack::parse_manifest(&read_file(&path)?)
                .map_err(|error| anyhow::anyhow!("{}:{error}", path.display()))?;
            let files = read_optional_folder(&dir.join("assets/catalogue"), read_block_files)?;
            Ok((dir.display().to_string(), manifest, files))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let packs: Vec<_> = read
        .iter()
        .filter(|(_, manifest, _)| packs.is_none_or(|packs| packs.contains(&manifest.id)))
        .map(|(dir, manifest, files)| CataloguePack {
            dir,
            manifest,
            files,
        })
        .collect();
    game_content::catalogue::load_catalogue(&packs).context("loading the tabs of the catalogue")
}

/// What every pack says its creatures look like (ADR 0096), or `packs` alone. A model that is not there, or is
/// too large, costs the look alone: the creature is drawn as a box. One that only gives clips costs those clips alone, and
/// a file of changes at fault, or two that do not go together, themselves alone: a player cannot mend them.
pub fn load_creature_looks(
    content_dir: &Path,
    packs: Option<&BTreeSet<String>>,
) -> anyhow::Result<CreatureLooks> {
    let read = pack_folders(content_dir)?
        .into_iter()
        .map(|id| {
            let dir = content_dir.join(&id);
            let path = dir.join("pack.ron");
            let manifest = game_content::pack::parse_manifest(&read_file(&path)?)
                .map_err(|error| anyhow::anyhow!("{}:{error}", path.display()))?;
            let folder = |name: &str| read_optional_folder(&dir.join(name), read_block_files);
            let files = folder("assets/creatures")?;
            let changes = folder("assets/creature_changes")?;
            Ok((dir.display().to_string(), manifest, files, changes))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let packs: Vec<_> = read
        .iter()
        .filter(|(_, manifest, ..)| packs.is_none_or(|packs| packs.contains(&manifest.id)))
        .map(|(dir, manifest, files, changes)| CreatureLookPack {
            dir,
            manifest,
            files,
            changes,
        })
        .collect();
    let (mut looks, left_out) =
        game_content::creature_looks::load_creature_looks_that_hold(&packs, |model, used| {
            let most = match used {
                ModelUse::Drawn => MAX_BODY_MODEL_BYTES,
                ModelUse::Clips => MAX_CLIP_MODEL_BYTES,
            };
            check_model(&content_dir.join(model), most).map_err(|error| format!("{error:#}"))
        })
        .context("loading the looks of creatures")?;
    for problem in left_out {
        error!("left out of the looks of creatures: {problem}");
    }
    looks.retain(|name, look| {
        let checked = check_model(&content_dir.join(&look.model), MAX_BODY_MODEL_BYTES);
        if let Err(error) = &checked {
            warn!("the creature `{name}` is drawn as a box: {error:#}");
        }
        checked.is_ok()
    });
    Ok(looks)
}

/// What every pack says of the small life that makes a place alive (ADR 0103), or `packs` alone.
pub fn load_critters(
    content_dir: &Path,
    packs: Option<&BTreeSet<String>>,
) -> anyhow::Result<CritterKinds> {
    let read = pack_files(content_dir)?;
    // A tag may be joined by the blocks of a pack this world has not: they are none of its blocks either.
    let tags =
        game_content::blocks::block_tags(&sources(&read)).context("loading the block tags")?;
    let manifests = read.iter().map(|pack| (&*pack.dir, &*pack.manifest));
    let manifests =
        game_content::blocks::parse_manifests(manifests).context("loading the packs")?;
    let files = (manifests.iter())
        .map(|manifest| {
            let dir = content_dir.join(&manifest.id).join("assets/critters");
            read_optional_folder(&dir, read_block_files)
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let packs: Vec<_> = (read.iter().zip(&manifests).zip(&files))
        .filter(|((_, manifest), _)| packs.is_none_or(|packs| packs.contains(&manifest.id)))
        .map(|((pack, manifest), files)| CritterPack {
            dir: &pack.dir,
            manifest,
            files,
        })
        .collect();
    game_content::critters::load_critters(&packs, &tags).context("loading the critters")
}

/// The picture `name` of particles, `images` squares side by side: its size is checked before it is
/// decoded.
fn particle_picture(content_dir: &Path, name: &str, images: u16) -> anyhow::Result<DecodedTexture> {
    let path = texture_path(content_dir, PICTURES, name)?;
    let (width, height) =
        image::image_dimensions(&path).with_context(|| format!("reading {}", path.display()))?;
    if let Some(problem) = picture_problem(width, height, images) {
        anyhow::bail!("{}: {problem}", path.display());
    }
    decode_png(name, &path)
}

/// The sounds of a set of packs, and their recordings, by name.
#[derive(Default)]
pub struct SoundLooks {
    pub sounds: Sounds,
    pub recordings: BTreeMap<String, Arc<[u8]>>,
}

/// The most bytes of all the recordings together: they stay in memory as they are written.
const MAX_ALL_RECORDINGS: usize = 256 * 1024 * 1024;

/// What every pack says of its sounds (ADR 0084), or those of `packs` alone. A pack without a folder has
/// nothing in it.
pub fn load_sound_looks(
    content_dir: &Path,
    packs: Option<&BTreeSet<String>>,
) -> anyhow::Result<SoundLooks> {
    let read = pack_folders(content_dir)?
        .into_iter()
        .map(|id| {
            let dir = content_dir.join(&id);
            let path = dir.join("pack.ron");
            let manifest = game_content::pack::parse_manifest(&read_file(&path)?)
                .map_err(|error| anyhow::anyhow!("{}:{error}", path.display()))?;
            let folder = |name: &str| read_optional_folder(&dir.join(name), read_block_files);
            let sounds = folder("assets/sounds")?;
            let sets = folder("assets/sound_sets")?;
            let ambiences = folder("assets/ambiences")?;
            let looks = folder("assets/blocks")?;
            Ok((
                dir.display().to_string(),
                manifest,
                [sounds, sets, ambiences, looks],
            ))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let packs: Vec<_> = read
        .iter()
        .filter(|(_, manifest, _)| packs.is_none_or(|packs| packs.contains(&manifest.id)))
        .map(
            |(dir, manifest, [sounds, sets, ambiences, block_looks])| SoundPack {
                dir,
                manifest,
                sounds,
                sets,
                ambiences,
                block_looks,
            },
        )
        .collect();
    let sounds = game_content::sounds::load_sounds(&packs).context("loading the sounds")?;
    let mut all = 0;
    let recordings = (sounds.recordings().into_iter())
        .map(|name| {
            let bytes = recording(content_dir, name)?;
            all += bytes.len();
            anyhow::ensure!(
                all <= MAX_ALL_RECORDINGS,
                "the recordings take more than {MAX_ALL_RECORDINGS} bytes together"
            );
            Ok((name.to_owned(), bytes))
        })
        .collect::<anyhow::Result<_>>()?;
    Ok(SoundLooks { sounds, recordings })
}

/// The recording `pack:name`, as its file is written: its size is checked before it is read.
fn recording(content_dir: &Path, name: &str) -> anyhow::Result<Arc<[u8]>> {
    let (pack, file) = name
        .split_once(':')
        .with_context(|| format!("`{name}` is no `pack:name`"))?;
    let path = content_dir
        .join(pack)
        .join(RECORDINGS)
        .join(format!("{file}.ogg"));
    let reading = || format!("reading {}", path.display());
    let bytes = std::fs::metadata(&path).with_context(reading)?.len();
    anyhow::ensure!(
        bytes <= MAX_RECORDING_BYTES as u64,
        "{}: {bytes} bytes, at most {MAX_RECORDING_BYTES}",
        path.display()
    );
    Ok(std::fs::read(&path).with_context(reading)?.into())
}

/// Refuses a screen texture too large for one, from its header: before the asset server
/// decodes it.
pub(crate) fn check_screen_texture(path: &Path) -> anyhow::Result<()> {
    let (width, height) = image::ImageReader::open(path)
        .with_context(|| format!("reading {}", path.display()))?
        .with_guessed_format()
        .with_context(|| format!("reading {}", path.display()))?
        .into_dimensions()
        .with_context(|| format!("decoding {}", path.display()))?;
    anyhow::ensure!(
        width.max(height) <= MAX_SCREEN_TEXTURE_SIDE,
        "{}: {width} x {height}, at most {MAX_SCREEN_TEXTURE_SIDE} a side",
        path.display()
    );
    Ok(())
}

/// The files of every pack of `content_dir` that say what its blocks and items are.
fn pack_files(content_dir: &Path) -> anyhow::Result<Vec<PackTexts>> {
    pack_folders(content_dir)?
        .into_iter()
        .map(|id| {
            let dir = content_dir.join(&id);
            PackTexts::read(
                dir.display().to_string(),
                read_file(&dir.join("pack.ron"))?,
                |folder| read_optional_folder(&dir.join(folder), read_block_files),
                |name| read_optional_file(&dir.join(name)),
            )
        })
        .collect()
}

fn sources(files: &[PackTexts]) -> Vec<game_content::blocks::PackSource<'_, String>> {
    files.iter().map(PackTexts::source).collect()
}

/// The player characters of the content folder's game packs (ADR 0039 amendment: a game pack's
/// `pack.ron` names it, `player_character: "player"` for `<pack>/player/characters/player.ron`, in
/// the blocky format of ADR 0043 ([`load_player_skins`]); engine code never does). Their models
/// are loaded later through Bevy's asset server, rooted at the same `content_dir`
/// ([`build_app`](crate::build_app)). Which game a world is of shows at the handshake
/// ([`PlayerCharacters::of_world`]). At least one game must name one.
///
/// Each as its game alone draws it, with the packs it is built on: what an add-on brings is read
/// for a world that plays with it ([`load_player_character`]), so that one no world uses never
/// keeps the game from starting.
pub fn load_player_characters(content_dir: &Path) -> anyhow::Result<PlayerCharacters> {
    let manifests = manifests(content_dir)?;
    if !manifests.iter().any(|manifest| manifest.game) {
        return Err(game_content::ContentError::NoGamePack)
            .with_context(|| format!("looking for a game in {}", content_dir.display()));
    }
    let mut games: Vec<_> = manifests
        .iter()
        .filter(|manifest| manifest.game && manifest.player_character.is_some())
        .map(|game| {
            let packs = game_content::pack::pack_set(&manifests, [game.id.as_str()]);
            (game.id.as_str(), packs)
        })
        .collect();
    // A world of a game built on another plays with the other too: it is looked for first.
    games.sort_by_key(|(_, packs)| std::cmp::Reverse(packs.len()));
    let mut characters = games
        .into_iter()
        .map(|(game, packs)| character_of(content_dir, &manifests, game, &packs));
    let first = characters.next().with_context(|| {
        format!(
            "no game pack of {} names a `player_character` in its pack.ron",
            content_dir.display()
        )
    })??;
    Ok(PlayerCharacters {
        first,
        others: characters.collect::<anyhow::Result<_>>()?,
        items: load_items_in_hand(content_dir, &manifests, Unusable::Refuses)?,
        installed: manifests.into_iter().map(|manifest| manifest.id).collect(),
    })
}

/// The player character of the pack `game` as a world that plays with `packs` draws it: with what
/// each of them brings. Those not installed here are left out.
pub fn load_player_character(
    content_dir: &Path,
    game: &str,
    packs: &BTreeSet<String>,
) -> anyhow::Result<PlayerCharacter> {
    character_of(content_dir, &manifests(content_dir)?, game, packs)
}

fn character_of(
    content_dir: &Path,
    manifests: &[PackManifest],
    game: &str,
    packs: &BTreeSet<String>,
) -> anyhow::Result<PlayerCharacter> {
    let manifests: Vec<_> = manifests
        .iter()
        .filter(|manifest| packs.contains(&manifest.id))
        .cloned()
        .collect();
    // Those of the games it is built on too: their packs' files are about them.
    let characters: BTreeMap<_, _> = manifests
        .iter()
        .filter(|manifest| manifest.game)
        .filter_map(|game| Some((game.id.as_str(), game.player_character.as_deref()?)))
        .collect();
    let name = *characters
        .get(game)
        .with_context(|| format!("`{game}` names no `player_character` in its pack.ron"))?;
    let ids = characters
        .iter()
        .map(|(pack, name)| format!("{pack}:{name}"))
        .collect();
    let id = format!("{game}:{name}");
    let mut animations = load_animations(content_dir, &manifests, &ids)?;
    let mut def = read_skins(content_dir, game, name)?;
    let files = folder_of_each(content_dir, &manifests, "player/wardrobes")?;
    let packs: Vec<_> = manifests
        .iter()
        .zip(&files)
        .map(|(manifest, (dir, files))| WardrobePack {
            dir,
            manifest,
            files,
        })
        .collect();
    add_wardrobes(&mut def, &id, &ids, &packs).context("loading the wardrobes")?;
    for (id, part) in &def.parts {
        let model = content_dir
            .join(added_by(id).unwrap_or(game))
            .join(&part.model);
        check_model(&model, MAX_PART_MODEL_BYTES).with_context(|| format!("the part `{id}`"))?;
    }
    for (id, shape) in &def.shapes {
        let model = content_dir
            .join(added_by(id).unwrap_or(game))
            .join(&shape.model);
        check_model(&model, MAX_BODY_MODEL_BYTES)
            .with_context(|| format!("the body shape `{id}`"))?;
    }
    let mut character = decode_skins(content_dir, game, def)?;
    character.animations = animations.remove(&id).unwrap_or_default();
    character.packs = manifests.into_iter().map(|manifest| manifest.id).collect();
    Ok(character)
}

/// The `pack.ron` of every pack of `content_dir`.
fn manifests(content_dir: &Path) -> anyhow::Result<Vec<PackManifest>> {
    pack_folders(content_dir)?
        .into_iter()
        .map(|id| manifest_of(content_dir, &id))
        .collect()
}

/// The manifest of the pack in the folder `id`, refused unless it keeps every rule and names that
/// folder: its id and what it names are joined to paths, and it may be a server's.
fn manifest_of(content_dir: &Path, id: &str) -> anyhow::Result<PackManifest> {
    let dir = content_dir.join(id);
    let path = dir.join("pack.ron");
    let manifest = game_content::pack::parse_manifest(&read_file(&path)?)
        .map_err(|error| anyhow::anyhow!("{}:{error}", path.display()))?;
    let shown = dir.display().to_string();
    let entries = folder_entries(&dir)?.into_iter().map(|(name, _)| name);
    let mut errors = game_content::listing::moved_entries(&shown, entries);
    manifest.check(&mut errors);
    if manifest.id != id {
        errors.push(game_content::ContentError::PackFolder {
            dir: shown,
            id: manifest.id.clone(),
        });
    }
    if errors.is_empty() {
        return Ok(manifest);
    }
    Err(game_content::LoadError::Invalid(errors))
        .with_context(|| format!("reading {}", path.display()))
}

/// The files of the folder `folder` of each of `manifests`, none for a pack without it, beside the
/// pack's folder as messages show it.
fn folder_of_each(
    content_dir: &Path,
    manifests: &[PackManifest],
    folder: &str,
) -> anyhow::Result<Vec<(String, Vec<(String, String)>)>> {
    manifests
        .iter()
        .map(|manifest| {
            let dir = content_dir.join(&manifest.id);
            let files = read_optional_folder(&dir.join(folder), read_block_files)?;
            Ok((dir.display().to_string(), files))
        })
        .collect()
}

/// The items' looks of a server's folder, when its characters are not read: a look that needs a
/// file this program has not (a model never travels) is left out, not the others with it.
pub(crate) fn load_server_items_in_hand(content_dir: &Path) -> anyhow::Result<ItemsInHand> {
    load_items_in_hand(content_dir, &manifests(content_dir)?, Unusable::LeftOut)
}

/// What a look whose file cannot be used does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unusable {
    Refuses,
    LeftOut,
}

/// What the items of every pack installed look like in the hand (`assets/items/`, ADR 0023), their
/// pictures decoded; their models are there, and none is too large to load.
fn load_items_in_hand(
    content_dir: &Path,
    manifests: &[PackManifest],
    unusable: Unusable,
) -> anyhow::Result<ItemsInHand> {
    let files = folder_of_each(content_dir, manifests, "assets/items")?;
    let packs: Vec<_> = manifests
        .iter()
        .zip(&files)
        .map(|(manifest, (dir, files))| ItemLookPack {
            dir,
            manifest,
            files,
        })
        .collect();
    let mut looks = game_content::item_looks::load_item_looks(&packs)
        .context("loading the looks of the items")?;
    let mut pictures = BTreeMap::new();
    let mut left_out = Vec::new();
    for (item, look) in &looks {
        let model = match &look.drawn {
            ItemDrawn::Model(model) => check_model(&content_dir.join(model), MAX_ITEM_MODEL_BYTES),
            ItemDrawn::Picture(_) | ItemDrawn::Block => Ok(()),
        };
        let used = model.and_then(|()| {
            look.pictures().try_for_each(|picture| {
                let decoded = decode_item_picture(&content_dir.join(picture))?;
                pictures.insert(picture.to_owned(), decoded);
                Ok(())
            })
        });
        if let Err(error) = used.with_context(|| look.file.clone()) {
            if unusable == Unusable::Refuses {
                return Err(error);
            }
            warn!("an item is drawn without its look: {error:#}");
            left_out.push(item.clone());
        }
    }
    for item in left_out {
        looks.remove(&item);
    }
    // The file `name` of each pack that has one, with the pack's folder.
    let of_each = |name: &str| -> anyhow::Result<Vec<(String, &PackManifest, String)>> {
        let mut found = Vec::new();
        for manifest in manifests {
            let dir = content_dir.join(&manifest.id);
            let path = dir.join(name);
            if path.exists() {
                found.push((dir.display().to_string(), manifest, read_file(&path)?));
            }
        }
        Ok(found)
    };
    let lying = of_each("assets/ui/lying.ron")?;
    let lying = (lying.iter()).map(|(dir, manifest, text)| (&**dir, *manifest, &**text));
    let lying = game_content::lying_looks::load_lying_looks(lying)
        .context("loading the looks of what lies in the world")?;
    let every = of_each("assets/ui/items.ron")?;
    let every = (every.iter()).map(|(dir, manifest, text)| (&**dir, *manifest, &**text));
    let every = game_content::item_looks::load_every_item(every)
        .context("loading what is said of every item")?;
    let slots = of_each("assets/ui/worn_slots.ron")?;
    let slots = (slots.iter()).map(|(dir, manifest, text)| (&**dir, *manifest, &**text));
    let slots = game_content::worn_looks::load_worn_looks(slots)
        .context("loading the looks of the slots where things are worn")?;
    Ok(ItemsInHand {
        looks,
        pictures,
        lying,
        every,
        slots,
    })
}

/// The model `path` is there, and has at most `most` bytes: judged before anything loads it. An image or a
/// buffer it keeps in another file is not counted: the packs here are those the player installed.
fn check_model(path: &Path, most: u64) -> anyhow::Result<()> {
    let size = std::fs::metadata(path)
        .with_context(|| format!("reading {}", path.display()))?
        .len();
    anyhow::ensure!(
        size <= most,
        "{} has {size} bytes, at most {most}",
        path.display()
    );
    Ok(())
}

/// Its size is read from its header, before anything is decoded.
fn decode_item_picture(path: &Path) -> anyhow::Result<ItemPicture> {
    let (width, height) = image_size(path)?;
    anyhow::ensure!(
        width == height && (1..=MAX_ITEM_PICTURE_SIDE).contains(&width),
        "{}: {width} x {height}, expected a square of at most {MAX_ITEM_PICTURE_SIDE} a side",
        path.display()
    );
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .with_context(|| format!("decoding {}", path.display()))?
        .into_rgba8();
    Ok(ItemPicture {
        side: width,
        rgba: image.into_raw(),
    })
}

/// What each of `characters` (`pack:name`) plays (ADR 0074): the `assets/animations/` of the packs of
/// `manifests`. The models they name are there, and none is too large to load.
fn load_animations(
    content_dir: &Path,
    manifests: &[PackManifest],
    characters: &BTreeSet<String>,
) -> anyhow::Result<BTreeMap<String, CharacterAnimations>> {
    let files = folder_of_each(content_dir, manifests, "assets/animations")?;
    let packs: Vec<_> = manifests
        .iter()
        .zip(&files)
        .map(|(manifest, (dir, files))| AnimationPack {
            dir,
            manifest,
            files,
        })
        .collect();
    let animations = game_content::animations::load_animations(&packs, characters)
        .context("loading the animations")?;
    for character in animations.values() {
        for (model, file) in character.models() {
            check_model(&content_dir.join(model), MAX_CLIP_MODEL_BYTES)
                .with_context(|| file.to_owned())?;
        }
    }
    Ok(animations)
}

/// The words of every pack of `content_dir` (`<pack>/assets/lang/`, ADR 0073), and why a file is
/// left out: a translation never stops the game.
pub(crate) fn load_languages(content_dir: &Path) -> (Languages, Vec<String>) {
    let mut errors = Vec::new();
    let packs = pack_folders(content_dir).unwrap_or_else(|error| {
        errors.push(format!("{error:#}"));
        Vec::new()
    });
    let mut read = Vec::with_capacity(packs.len());
    for id in packs {
        let dir = content_dir.join(&id);
        let folder = dir.join("assets/lang");
        let names = read_optional_folder(&folder, list_files).unwrap_or_else(|error| {
            errors.push(format!("{error:#}"));
            Vec::new()
        });
        let mut files = Vec::with_capacity(names.len());
        // One past what a pack may have, for `parse_languages` to say so.
        for name in names.into_iter().take(MAX_LANGUAGE_FILES + 1) {
            if name.ends_with('/') {
                files.push((name, String::new()));
                continue;
            }
            match read_language_file(&folder.join(&name)) {
                Ok(text) => files.push((name, text)),
                Err(error) => errors.push(format!("{error:#}")),
            }
        }
        read.push((dir.display().to_string(), id, files));
    }
    let sources: Vec<LanguageSource<'_, String>> = read
        .iter()
        .map(|(dir, pack, files)| LanguageSource { dir, pack, files })
        .collect();
    let (languages, refused) = parse_languages(&sources);
    errors.extend(refused.iter().map(ToString::to_string));
    (Languages::merge(&languages), errors)
}

/// A language file, one byte past what one may have at most: `parse_languages` refuses it.
pub(crate) fn read_language_file(path: &Path) -> anyhow::Result<String> {
    let reading = || format!("reading {}", path.display());
    let file = std::fs::File::open(path).with_context(reading)?;
    let mut bytes = Vec::new();
    file.take(MAX_LANGUAGE_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .with_context(reading)?;
    String::from_utf8(bytes).with_context(reading)
}

/// A decoded skin layer (ADR 0043): RGBA8 texels, row by row.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DecodedLayer {
    pub width: u16,
    pub height: u16,
    pub rgba: Vec<u8>,
}

/// The blocky player character (ADR 0043): its file, the pack its paths are in, and every
/// layer image decoded and checked against the file.
#[derive(Clone, Debug)]
pub struct PlayerCharacter {
    pub pack: String,
    /// The packs it is made from: what each brings to it is in it.
    pub packs: BTreeSet<String>,
    pub def: game_content::skins::SkinsDef,
    /// Layer id -> its decoded image.
    pub images: std::collections::BTreeMap<String, DecodedLayer>,
    /// What it plays, from all of [`Self::packs`].
    pub animations: CharacterAnimations,
}

/// An item's picture: RGBA8 sRGB, rows top to bottom.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ItemPicture {
    /// Its width and its height.
    pub side: u32,
    pub rgba: Vec<u8>,
}

/// What the items of every pack installed look like in the hand.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct ItemsInHand {
    /// By item, `pack:name`.
    pub looks: BTreeMap<String, ItemLook>,
    /// The pictures they are drawn from, by path from the content folder.
    pub pictures: BTreeMap<String, ItemPicture>,
    /// What those that lie in the world look and sound like.
    pub lying: LyingLooks,
    /// What is said of every item, over which its own look goes.
    pub every: EveryItem,
    /// What the slots where they are worn show while empty.
    pub slots: WornSlotLooks,
}

/// The player character of each game installed, a game built on another before it, each as its game
/// alone draws it, and what they hold.
#[derive(Clone, Debug)]
pub struct PlayerCharacters {
    pub first: PlayerCharacter,
    pub others: Vec<PlayerCharacter>,
    pub items: ItemsInHand,
    /// Every pack there is, a game or not.
    pub installed: BTreeSet<String>,
}

impl PlayerCharacters {
    /// The character of a world that plays with `packs`: its game's. `None` for a game this client
    /// has not, or one that names no character.
    #[must_use]
    pub fn of_world(&self, packs: &BTreeSet<String>) -> Option<&PlayerCharacter> {
        std::iter::once(&self.first)
            .chain(&self.others)
            .find(|character| packs.contains(&character.pack))
    }

    /// The character of the game `game`.
    #[must_use]
    pub fn of_game(&self, game: &str) -> Option<&PlayerCharacter> {
        std::iter::once(&self.first)
            .chain(&self.others)
            .find(|character| character.pack == game)
    }
}

/// Loads `<pack>/player/characters/<name>.ron` of the blocky format as its own file says, without what other
/// packs add to it, and decodes its layers.
pub fn load_player_skins(
    content_dir: &Path,
    pack: &str,
    name: &str,
) -> anyhow::Result<PlayerCharacter> {
    decode_skins(content_dir, pack, read_skins(content_dir, pack, name)?)
}

fn read_skins(content_dir: &Path, pack: &str, name: &str) -> anyhow::Result<SkinsDef> {
    let path = content_dir
        .join(pack)
        .join("player/characters")
        .join(format!("{name}.ron"));
    game_content::skins::load_skins(&path.display().to_string(), &read_file(&path)?)
        .with_context(|| format!("loading {}", path.display()))
}

/// Decodes the layer images of `def`, a character of `pack`: `<pack>/<image>`, or from the folder of the
/// pack that added the layer, its channel codes made those of `def`. Each is checked by
/// `game_content::skins::validate_layer_pixels`; every
/// error of the images is reported at once.
fn decode_skins(content_dir: &Path, pack: &str, def: SkinsDef) -> anyhow::Result<PlayerCharacter> {
    let mut images = std::collections::BTreeMap::new();
    let mut errors = Vec::new();
    for (id, layer) in &def.layers {
        let file = content_dir
            .join(added_by(id).unwrap_or(pack))
            .join(&layer.image);
        // Each layer's shape is known: the file, or the wardrobe that added it, was checked.
        let layout = def.shapes.get(&layer.shape).map(|shape| shape.layout);
        match decode_layer(&file, layout.unwrap_or_default()) {
            Ok(mut decoded) => {
                let pixels = game_content::skins::LayerPixels {
                    width: decoded.width,
                    height: decoded.height,
                    rgba: &decoded.rgba,
                };
                let problems = game_content::skins::validate_layer_pixels(&def, id, &pixels);
                if problems.is_empty() {
                    // Its codes are its file's own; the shader reads one set for them all.
                    let codes = def.layer_codes(layer).unwrap_or_default();
                    game_content::skins::recode(&codes, &mut decoded.rgba);
                    images.insert(id.clone(), decoded);
                } else {
                    errors.extend(problems.iter().map(|p| format!("{}: {p}", file.display())));
                }
            }
            Err(error) => errors.push(format!("{error:#}")),
        }
    }
    if !errors.is_empty() {
        anyhow::bail!(
            "{} skin layer error(s):\n  {}",
            errors.len(),
            errors.join("\n  ")
        );
    }
    Ok(PlayerCharacter {
        pack: pack.to_owned(),
        packs: BTreeSet::from([pack.to_owned()]),
        def,
        images,
        animations: CharacterAnimations::default(),
    })
}

/// The image `path`, whose size must be `layout`: its size is read from its header, before anything is
/// decoded.
fn decode_layer(path: &Path, layout: (u16, u16)) -> anyhow::Result<DecodedLayer> {
    let (width, height) = image_size(path)?;
    anyhow::ensure!(
        (width, height) == (layout.0.into(), layout.1.into()),
        "{}: {width} x {height}, expected {} x {}, the size of its shape's layout",
        path.display(),
        layout.0,
        layout.1
    );
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .with_context(|| format!("decoding {}", path.display()))?
        .into_rgba8();
    Ok(DecodedLayer {
        width: layout.0,
        height: layout.1,
        rgba: image.into_raw(),
    })
}

/// The width and the height an image's header says it has.
fn image_size(path: &Path) -> anyhow::Result<(u32, u32)> {
    image::ImageReader::open(path)
        .with_context(|| format!("reading {}", path.display()))?
        .with_guessed_format()
        .with_context(|| format!("reading {}", path.display()))?
        .into_dimensions()
        .with_context(|| format!("decoding {}", path.display()))
}

/// The block appearances and textures of every pack of `content_dir` (`<pack>/assets/`, ADR
/// 0022; ADR 0039 amendment: the client learns the world's packs only at the handshake, so it
/// reads them all), checked on their own (every appearance and texture error is reported at
/// once), with no registry: the pre-game handshake resolves them against the server's (decision
/// D11). Layers are named by pack (`ns:block`). The files are kept beside
/// ([`BlockTextures::files`]): what only the blocks they draw show wrong is told then.
pub fn load_block_textures(content_dir: &Path) -> anyhow::Result<BlockTextures> {
    let mut packs = Vec::new();
    for id in pack_folders(content_dir)? {
        let dir = content_dir.join(&id);
        let appearances = read_optional_folder(&dir.join("assets/blocks"), read_block_files)?;
        let folder = dir.join("assets/textures/blocks");
        let textures = read_optional_folder(&folder, list_files)?;
        let mut texture_meta = Vec::new();
        for name in textures.iter().filter(|name| is_texture_meta(name)) {
            texture_meta.push((name.clone(), read_file(&folder.join(name))?));
        }
        packs.push(PackLookFiles {
            dir: dir.display().to_string(),
            id,
            appearances,
            textures,
            texture_meta,
        });
    }
    let block_files = pack_files(content_dir)?;
    // Who a block joins may be a tag, which the server's registry says nothing of.
    let tags = game_content::blocks::block_tags(&sources(&block_files))
        .context("loading the block tags")?;
    let manifests = block_files.iter().map(|pack| (&*pack.dir, &*pack.manifest));
    let manifests =
        game_content::blocks::parse_manifests(manifests).context("loading the packs")?;
    let files = LookFiles::new(packs, manifests, tags);
    let pack = game_content::appearance::parse_appearances(&files.looks(|_| true))
        .context("loading the block appearances")?;

    let mut decoded = Vec::with_capacity(pack.textures.len());
    for name in &pack.textures {
        decoded.push(decode_texture(content_dir, name)?);
    }
    // Overlaid layers (ADR 0022 stage B): both textures of each, composed by `BlockTextures`.
    let mut overlaid = Vec::with_capacity(pack.overlaid.len());
    for layer in &pack.overlaid {
        overlaid.push(OverlaidTexture {
            base: decode_texture(content_dir, &layer.base)?,
            overlay: decode_texture(content_dir, &layer.overlay)?,
        });
    }
    let glows = pack.glows.values();
    let glows = glows
        .map(|glow| decode_texture(content_dir, &glow.texture))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let textures =
        BlockTextures::new(pack, decoded, overlaid).and_then(|textures| textures.with_glows(glows));
    let mut textures = textures.map_err(|errors| {
        let list: String = errors.iter().map(|e| format!("\n  - {e}")).collect();
        anyhow::anyhow!("{} block texture error(s):{list}", errors.len())
    })?;
    textures.files = files;
    Ok(textures)
}

/// The packs of `content_dir` ([`game_content::listing::pack_folders`]: every folder, named after its
/// pack; anything else is an error).
pub(crate) fn pack_folders(content_dir: &Path) -> anyhow::Result<Vec<String>> {
    game_content::listing::pack_folders(folder_entries(content_dir)?).map_err(|errors| {
        let list: String = errors.iter().map(|e| format!("\n  - {e}")).collect();
        anyhow::anyhow!("{}:{list}", content_dir.display())
    })
}

/// `read(dir)`, or nothing when the pack has no such folder (the engine pack has no block
/// looks).
pub(crate) fn read_optional_folder<T>(
    dir: &Path,
    read: impl FnOnce(&Path) -> anyhow::Result<Vec<T>>,
) -> anyhow::Result<Vec<T>> {
    if dir.is_dir() {
        read(dir)
    } else {
        Ok(Vec::new())
    }
}

/// Reads and decodes the texture a layer names (`pack:stem`, `<content_dir>/<pack>/assets/
/// textures/blocks/<stem>.png`) into RGBA8.
fn decode_texture(content_dir: &Path, name: &str) -> anyhow::Result<DecodedTexture> {
    let path = texture_path(content_dir, "assets/textures/blocks", name)?;
    // From its header, before anything is allocated for it: the file may be a server's.
    let (width, height) =
        image::image_dimensions(&path).with_context(|| format!("reading {}", path.display()))?;
    // A column of frames or of tiles, at most.
    let cells = u32::from(MAX_ANIMATION_FRAMES.max(MAX_TILES));
    let tallest = TEXTURE_SIZE.saturating_mul(cells);
    anyhow::ensure!(
        width <= TEXTURE_SIZE && height <= tallest,
        "{}: {width} x {height}, a block texture is at most {TEXTURE_SIZE} x {tallest}",
        path.display()
    );
    decode_png(name, &path)
}

/// The file of the texture `name` (`pack:stem`) in `folder` of its pack.
fn texture_path(content_dir: &Path, folder: &str, name: &str) -> anyhow::Result<PathBuf> {
    let (pack, stem) = name
        .split_once(':')
        .with_context(|| format!("texture `{name}` is not named by its pack"))?;
    Ok(content_dir
        .join(pack)
        .join(folder)
        .join(format!("{stem}.png")))
}

fn decode_png(name: &str, path: &Path) -> anyhow::Result<DecodedTexture> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    // Any PNG colour type (greyscale, palette...) becomes RGBA8.
    let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .with_context(|| format!("decoding {}", path.display()))?
        .into_rgba8();
    Ok(DecodedTexture {
        name: name.to_owned(),
        file: path.display().to_string(),
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

/// Where the packs are looked for when no setting names their folder: beside the executable (a
/// built game), else in the repository ([`DefaultContentDirs::SOURCES`]).
pub(crate) fn default_content_dirs() -> DefaultContentDirs {
    DefaultContentDirs::of(std::env::current_exe().ok().as_deref())
}

/// The default of the client settings' `content_dir` (overridden by `client.ron` or
/// `VOXEL_CONTENT_DIR`, `crate::settings`).
pub fn default_content_dir() -> PathBuf {
    default_content_dirs().choose(Path::is_dir)
}

/// The text of the file `path`, if it is there.
fn read_optional_file(path: &Path) -> anyhow::Result<Option<String>> {
    path.is_file().then(|| read_file(path)).transpose()
}

pub(crate) fn read_file(path: &Path) -> anyhow::Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

/// The `(file name, contents)` pairs of a pack's `blocks/` folder (or `assets/blocks/`), for
/// [`game_content::blocks::load_packs`], which validates the names: every entry except dotfiles,
/// a subfolder as `name/` so that it is reported, **sorted by name** (`read_dir` order is
/// unspecified).
// The listing rule is `game_content::listing::folder_listing` (no I/O there); only the reading is
// here, as in `game_client::content`/`game_server::pack_files` and the `worldmap` example.
fn read_block_files(dir: &Path) -> anyhow::Result<Vec<(String, String)>> {
    folder_listing(folder_entries(dir)?)
        .into_iter()
        .map(|(name, is_dir)| {
            if is_dir {
                return Ok((name, String::new()));
            }
            let path = dir.join(&name);
            let contents = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            Ok((name, contents))
        })
        .collect()
}

/// The `(file name, is a folder)` pairs of `dir`, unsorted and unfiltered (the rule is
/// `game_content::listing::folder_listing`'s).
fn folder_entries(dir: &Path) -> anyhow::Result<Vec<(String, bool)>> {
    std::fs::read_dir(dir)
        .with_context(|| format!("listing {}", dir.display()))?
        .map(|entry| {
            let entry = entry.with_context(|| format!("listing {}", dir.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Ok((name, entry.path().is_dir()))
        })
        .collect()
}

/// The entry names of `dir` as [`read_block_files`] lists them (dotfiles left out, a
/// subfolder as `name/`, sorted), without reading them: for binary assets such as PNGs.
pub(crate) fn list_files(dir: &Path) -> anyhow::Result<Vec<String>> {
    Ok(folder_listing(folder_entries(dir)?)
        .into_iter()
        .map(|(name, _)| name)
        .collect())
}

#[cfg(test)]
mod tests {
    use game_content::pack::ENGINE_PACK_ID;
    use game_content::test_support::GAME_PACK_ID;

    use super::*;

    /// The images each `.mossmeta` file of the game pack adds to the array, read from its texture's
    /// height: `(the movements' other frames, the other tiles, the glows' images, the glows)`.
    /// Each one's texture is drawn by a block.
    fn images_of_the_meta_files(folder: &Path, textures: &BlockTextures) -> [u32; 4] {
        let drawn = |stem: &str| {
            let name = format!("{GAME_PACK_ID}:{stem}");
            assert!(textures.layer_of(&name).is_some(), "nothing draws {name}");
        };
        let [mut frames, mut tiles, mut glow_images, mut glows] = [0; 4];
        for file in list_files(folder).unwrap() {
            let Some(stem) = file.strip_suffix(".mossmeta") else {
                continue;
            };
            let png = folder.join(format!("{stem}.png"));
            let (_, height) = image::image_dimensions(&png).unwrap();
            let images = height / crate::block_textures::TEXTURE_SIZE;
            let text = read_file(&folder.join(&file)).unwrap();
            if let Some(base) = stem.strip_suffix("_glow") {
                drawn(base);
                glow_images += images;
                glows += 1;
            } else if text.lines().any(|line| line.starts_with("(tiles:")) {
                drawn(stem);
                tiles += images - 1;
            } else {
                drawn(stem);
                frames += images - 1;
            }
        }
        [frames, tiles, glow_images, glows]
    }

    /// The shipped textures load: every PNG the shipped blocks use is 32×32, and every movement,
    /// tile and glow of the pack is in the array. What is expected is counted in the pack's own
    /// files, so that a texture added there asks for nothing here (audit 2, MODULARITE-05).
    #[test]
    fn the_shipped_block_textures_load() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let mut textures = load_block_textures(content).unwrap();
        let plain = textures.pack.textures.len();
        for name in &textures.pack.textures {
            assert!(textures.layer_of(name).is_some(), "{name} lost its layer");
        }
        // Each texture a block draws, each overlaid one, and the missing texture.
        let layers = u32::try_from(1 + plain + textures.pack.overlaid.len()).unwrap();
        assert_eq!(textures.layer_count(), layers);
        // Only overlaid: no layer of its own, one with the texture it is laid over, after the
        // plain ones.
        assert_eq!(
            textures.layer_of("mossholm_survival:grass_block_side_overlay"),
            None
        );
        let overlaid =
            textures.layer_of("mossholm_survival:dirt+mossholm_survival:grass_block_side_overlay");
        assert!(overlaid.is_some_and(|layer| usize::from(layer) > plain));

        let folder = content.join(GAME_PACK_ID).join("assets/textures/blocks");
        let [frames, tiles, glow_images, glows] = images_of_the_meta_files(&folder, &textures);
        assert!(frames > 0 && tiles > 0 && glows > 0, "the pack has each");
        assert_eq!(
            textures.image_count(),
            layers + frames + tiles + glow_images
        );
        // A GPU with room for no more than them gives up the movements, a frame of each glow among
        // them, and nothing else.
        let still = layers + tiles + glows;
        assert_eq!(textures.fit(still), Some("animated textures stay still"));
        assert_eq!(textures.image_count(), still);
    }

    /// Each way what an item looks like cannot be used, named with its file.
    #[test]
    fn a_picture_or_a_model_that_cannot_be_an_item_is_refused_with_its_file() {
        let dir = std::env::temp_dir().join(format!("game_client_items_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pack = dir.join("mymod");
        std::fs::create_dir_all(pack.join("assets/items")).unwrap();
        let manifest: PackManifest =
            ron::from_str(r#"(id: "mymod", version: "1.0.0", api_version: 1)"#).unwrap();
        let read = |look: &str| {
            std::fs::write(pack.join("assets/items/tool.ron"), look).unwrap();
            load_items_in_hand(&dir, std::slice::from_ref(&manifest), Unusable::Refuses)
        };
        let side = MAX_ITEM_PICTURE_SIDE;
        for (name, width, height) in [("large", side + 1, side + 1), ("wide", 32, 16)] {
            let file = pack.join(format!("{name}.png"));
            image::RgbaImage::new(width, height).save(file).unwrap();
        }
        image::RgbaImage::new(side, side)
            .save(pack.join("right.png"))
            .unwrap();
        std::fs::write(pack.join("text.png"), "no picture").unwrap();
        let heavy = std::fs::File::create(pack.join("heavy.glb")).unwrap();
        heavy.set_len(MAX_ITEM_MODEL_BYTES + 1).unwrap();

        let right = read(r#"(picture: "right.png")"#).unwrap();
        let sides: Vec<_> = right
            .pictures
            .values()
            .map(|picture| picture.side)
            .collect();
        assert_eq!(sides, [side]);
        for refused in [
            r#"(picture: "large.png")"#,
            r#"(picture: "wide.png")"#,
            r#"(picture: "text.png")"#,
            r#"(picture: "none.png")"#,
            r#"(model: "heavy.glb")"#,
            r#"(model: "none.glb")"#,
        ] {
            let error = read(refused).expect_err(refused);
            assert!(format!("{error:#}").contains("tool.ron"), "{error:#}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A content folder of a test's own, with `files`: a pack `one`, and `two` and `three` that depend on it.
    fn folder_of_looks(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("game_client_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let needs = r#", depends: [(id: "one", version: "*")]"#;
        let manifests = [("one", ""), ("two", needs), ("three", needs)].map(|(id, needs)| {
            let manifest = format!(r#"(id: "{id}", version: "1.0.0", api_version: 1{needs})"#);
            (format!("{id}/pack.ron"), manifest)
        });
        let manifests = manifests
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str()));
        for (path, text) in manifests.chain(files.iter().copied()) {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    fn acts(looks: &CreatureLooks, name: &str) -> Vec<(String, String)> {
        let acts = looks[name].acts.iter();
        acts.map(|(name, act)| (name.clone(), act.clip.clone()))
            .collect()
    }

    /// A model that only gives clips costs those alone when it is not there or too large, and what they would take the place of
    /// stays; the look's own costs the look.
    #[test]
    fn a_model_of_clips_that_cannot_be_costs_its_clips_alone() {
        let dir = folder_of_looks(
            "clips_of_looks",
            &[
                (
                    "one/assets/creatures/walker.ron",
                    r#"(model: "walker.glb", acts: { "nap": (clip: "nap") })"#,
                ),
                ("one/assets/creatures/lost.ron", r#"(model: "none.glb")"#),
                (
                    "two/assets/creature_changes/more.ron",
                    r#"(creatures: ["one:walker"], changes: (
                        plays: { swim: (clip: "swim", model: "heavy.glb") },
                        acts: {
                            "nap": (clip: "sprawl", model: "none.glb"),
                            "sit": (clip: "sit", model: "none.glb"),
                            "sniff": (clip: "sniff", model: "right.glb"),
                        },
                    ))"#,
                ),
                ("one/walker.glb", "read later"),
                ("two/right.glb", "read later"),
            ],
        );
        let heavy = std::fs::File::create(dir.join("two/heavy.glb")).unwrap();
        heavy.set_len(MAX_CLIP_MODEL_BYTES + 1).unwrap();

        let looks = load_creature_looks(&dir, None).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let names: Vec<&str> = looks.keys().map(String::as_str).collect();
        assert_eq!(names, ["one:walker"]);
        let pair = |act: &str| (act.to_owned(), act.to_owned());
        assert_eq!(acts(&looks, "one:walker"), [pair("nap"), pair("sniff")]);
        assert!(looks["one:walker"].plays.is_empty());
    }

    /// Two packs, each right alone, that do not go together: neither change is made, and every creature has its look all the
    /// same, with what else is changed.
    #[test]
    fn two_packs_that_clash_cost_no_creature_its_look() {
        let walker = |clip: &str| {
            format!(
                r#"(creatures: ["one:walker"], changes: (acts: {{ "nap": (clip: "{clip}"), "sit": (clip: "sit") }}))"#
            )
        };
        let (two, three) = (walker("sprawl"), walker("curl"));
        let look = r#"(model: "walker.glb", acts: { "nap": (clip: "nap") })"#;
        let dir = folder_of_looks(
            "clash_of_looks",
            &[
                ("one/assets/creatures/walker.ron", look),
                ("one/assets/creatures/other.ron", look),
                ("one/walker.glb", "read later"),
                ("two/assets/creature_changes/a.ron", two.as_str()),
                ("three/assets/creature_changes/a.ron", three.as_str()),
                (
                    "three/assets/creature_changes/b.ron",
                    r#"(creatures: ["one:other"], changes: (acts: { "sniff": (clip: "sniff") }))"#,
                ),
            ],
        );
        let looks = load_creature_looks(&dir, None).unwrap();
        let pair = |act: &str| (act.to_owned(), act.to_owned());
        assert_eq!(acts(&looks, "one:walker"), [pair("nap")]);
        assert_eq!(acts(&looks, "one:other"), [pair("nap"), pair("sniff")]);
        // Without one of the two, the other holds.
        let packs = ["one", "two"].map(str::to_owned).into();
        let looks = load_creature_looks(&dir, Some(&packs)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let nap = ("nap".to_owned(), "sprawl".to_owned());
        assert_eq!(acts(&looks, "one:walker"), [nap, pair("sit")]);
    }

    #[test]
    fn an_oversized_screen_texture_is_refused_with_its_file() {
        let dir = std::env::temp_dir().join(format!("game_client_gui_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let core = dir.join(ENGINE_PACK_ID);
        std::fs::create_dir_all(core.join("assets/textures/gui")).unwrap();
        std::fs::write(
            core.join("pack.ron"),
            format!(r#"(id: "{ENGINE_PACK_ID}", version: "1.0.0", api_version: 1)"#),
        )
        .unwrap();
        image::RgbaImage::new(MAX_SCREEN_TEXTURE_SIDE + 1, 1)
            .save(core.join("assets/textures/gui/wide.png"))
            .unwrap();
        let loaded = load_screens(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let error = format!("{:#}", loaded.expect_err("too wide"));
        assert!(error.contains("wide.png"), "{error}");
    }

    /// A content folder of this test's own, its engine pack holding `files`.
    fn engine_folder(name: &str, files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("game_client_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let core = dir.join(ENGINE_PACK_ID);
        std::fs::create_dir_all(&core).unwrap();
        for folder in files {
            std::fs::create_dir_all(core.join(folder)).unwrap();
        }
        std::fs::write(
            core.join("pack.ron"),
            format!(r#"(id: "{ENGINE_PACK_ID}", version: "1.0.0", api_version: 1)"#),
        )
        .unwrap();
        dir
    }

    #[test]
    fn an_oversized_block_texture_is_refused_before_it_is_decoded() {
        let dir = engine_folder("block", &["assets/textures/blocks"]);
        let textures = dir.join(ENGINE_PACK_ID).join("assets/textures/blocks");
        image::RgbaImage::new(TEXTURE_SIZE + 1, TEXTURE_SIZE)
            .save(textures.join("wide.png"))
            .unwrap();
        let loaded = decode_texture(&dir, &format!("{ENGINE_PACK_ID}:wide"));
        std::fs::remove_dir_all(&dir).unwrap();
        let Err(error) = loaded else {
            panic!("too wide, and decoded");
        };
        let error = format!("{error:#}");
        assert!(error.contains("at most"), "{error}");
    }

    #[test]
    fn a_manifest_that_names_a_path_or_another_folder_is_refused() {
        let dir = engine_folder("manifest", &[]);
        assert!(manifests(&dir).is_ok());
        let path = dir.join(ENGINE_PACK_ID).join("pack.ron");
        for (fields, says) in [
            (r#"id: "../other""#.to_owned(), "../other"),
            (r#"id: "other""#.to_owned(), "other"),
            (
                format!(r#"id: "{ENGINE_PACK_ID}", game: true, player_character: "../../x""#),
                "player_character",
            ),
        ] {
            let manifest = format!(r#"({fields}, version: "1.0.0", api_version: 1)"#);
            std::fs::write(&path, manifest).unwrap();
            let error = manifests(&dir).expect_err(says);
            assert!(format!("{error:#}").contains(says), "{error:#}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_sky_picture_is_decoded_once_and_all_of_them_are_bounded() {
        let dir = engine_folder("sky", &[IMAGES]);
        let folder = dir.join(ENGINE_PACK_ID).join(IMAGES);
        for name in ["one", "two"] {
            image::RgbaImage::new(2, 2)
                .save(folder.join(format!("{name}.png")))
                .unwrap();
        }
        let mut pictures = SkyPictures::default();
        let one = format!("{ENGINE_PACK_ID}:one");
        let first = pictures.read(&dir, &one, 1).unwrap();
        let again = pictures.read(&dir, &one, 1).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(pictures.bytes, 16);
        // Its size is judged for each use of it.
        assert!(pictures.read(&dir, &one, 2).is_err());
        pictures.bytes = MAX_PICTURE_BYTES;
        assert!(
            pictures
                .read(&dir, &format!("{ENGINE_PACK_ID}:two"), 1)
                .is_err()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_servers_item_whose_model_is_not_here_is_left_out_alone() {
        let dir = engine_folder("items", &["assets/items", "assets/textures/items"]);
        let core = dir.join(ENGINE_PACK_ID);
        image::RgbaImage::new(1, 1)
            .save(core.join("assets/textures/items/dot.png"))
            .unwrap();
        std::fs::write(
            core.join("assets/items/drawn.ron"),
            r#"(picture: "assets/textures/items/dot.png")"#,
        )
        .unwrap();
        std::fs::write(
            core.join("assets/items/modelled.ron"),
            r#"(model: "assets/models/absent.glb")"#,
        )
        .unwrap();
        let ours = load_items_in_hand(&dir, &manifests(&dir).unwrap(), Unusable::Refuses);
        let servers = load_server_items_in_hand(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(ours.is_err(), "the program's own content must hold");
        let looks = servers.unwrap().looks;
        let names: Vec<_> = looks.keys().cloned().collect();
        assert_eq!(names, [format!("{ENGINE_PACK_ID}:drawn")]);
    }

    #[test]
    fn texture_listing_skips_dotfiles_and_reports_subfolders() {
        let dir = std::env::temp_dir().join(format!("game_client_textures_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("old")).unwrap();
        for name in ["stone.png", ".thumbs", "dirt.png"] {
            std::fs::write(dir.join(name), [0x89, b'P', b'N', b'G']).unwrap();
        }
        let names = list_files(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names.unwrap(), ["dirt.png", "old/", "stone.png"]);
    }

    /// A texture that is not 32×32 stops the load, naming its file.
    #[test]
    fn a_wrong_size_texture_is_refused_with_its_file() {
        let dir = std::env::temp_dir().join(format!("game_client_bad_tex_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let core = dir.join(ENGINE_PACK_ID);
        std::fs::create_dir_all(core.join("assets/blocks")).unwrap();
        std::fs::create_dir_all(core.join("assets/textures/blocks")).unwrap();
        std::fs::write(
            core.join("pack.ron"),
            format!(r#"(id: "{ENGINE_PACK_ID}", version: "1.0.0", api_version: 1)"#),
        )
        .unwrap();
        std::fs::write(
            core.join("assets/blocks/stone.ron"),
            r#"(textures: all("stone"))"#,
        )
        .unwrap();
        image::RgbaImage::new(16, 16)
            .save(core.join("assets/textures/blocks/stone.png"))
            .unwrap();
        let result = load_block_textures(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let error = format!("{:#}", result.err().unwrap());
        assert!(
            error.contains("stone.png: a block texture must be 32×32"),
            "{error}"
        );
        assert!(error.contains("found 16×16"), "{error}");
    }

    #[test]
    fn block_listing_is_sorted_skips_dotfiles_and_reports_subfolders() {
        let dir = std::env::temp_dir().join(format!("game_client_blocks_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("wood")).unwrap();
        for (name, contents) in [
            ("stone.ron", "s"),
            (".stone.ron.swp", "x"),
            ("air.ron", "a"),
        ] {
            std::fs::write(dir.join(name), contents).unwrap();
        }
        let files = read_block_files(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            files.unwrap(),
            [
                ("air.ron".to_owned(), "a".to_owned()),
                ("stone.ron".to_owned(), "s".to_owned()),
                ("wood/".to_owned(), String::new()),
            ]
        );
    }

    /// The player character comes from the folder it is given (the `game` binary passes the server's
    /// `content_dir`), not from the client's own default.
    #[test]
    fn the_player_character_is_read_from_the_given_content_dir() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let character = load_player_characters(content).unwrap().first;
        assert_eq!(character.pack, GAME_PACK_ID);
        let missing = Path::new("no_such_content_dir");
        let error = format!("{:#}", load_player_characters(missing).unwrap_err());
        assert!(error.contains("no_such_content_dir"), "{error}");
    }

    /// The client and the server read the same registry from the repository's `content/`.
    #[test]
    fn the_client_loads_the_registry_the_server_loads() {
        let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let (server, _) =
            game_server::load_content(content, &game_content::blocks::PackChoice::default())
                .unwrap();
        let client = load_shipped_registry().unwrap();
        assert_eq!(client, server);
        assert!(client.id_of("mossholm_survival:stone").is_some());
    }

    /// A language file that does not hold is told and left out; the others give their words.
    #[test]
    fn a_faulty_language_file_never_takes_the_others_away() {
        let (shipped, errors) = load_languages(&default_content_dir());
        assert_eq!(errors, Vec::<String>::new());
        assert_eq!(shipped.names().next(), Some(("en", "English")));

        let root = std::env::temp_dir().join(format!("pack-languages-{}", std::process::id()));
        let dir = root.join("my_mod/assets/lang");
        std::fs::create_dir_all(dir.join("old")).unwrap();
        let write = |name: &str, text: &[u8]| std::fs::write(dir.join(name), text).unwrap();
        write("en.ron", br#"(texts: {"my_mod.hello": "Hello"})"#);
        write("xx.ron", b"(texts: 3)");
        write("yy.ron", b"\xff\xfe");
        write("zz.ron", &vec![b' '; MAX_LANGUAGE_FILE_BYTES + 100]);
        let (languages, errors) = load_languages(&root);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(languages.say("xx", "my_mod.hello", &[]), "Hello");
        for file in ["old/", "xx.ron:1:", "yy.ron", "zz.ron: 1048577 bytes"] {
            let named = errors.iter().filter(|error| error.contains(file)).count();
            assert_eq!(named, 1, "{file}: {errors:?}");
        }
        assert_eq!(errors.len(), 4, "{errors:?}");
    }
}
