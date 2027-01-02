//! Where creatures may live, by the `world/spawns/` files of the packs: the biomes, and the places the land gives
//! some at, which the seed alone draws (`game_worldgen::Draws`, as the server does).

use std::error::Error;
use std::path::Path;

use game_content::blocks::{PackChoice, PackTexts};
use game_content::creatures::{PackCreatures, SpawnFile};
use game_content::pack_rules::{PackRules, settle};
use game_content::worldgen::WorldgenSettings;
use game_voxel::{CHUNK_SIZE, WORLD_HALF_EXTENT};
use game_worldgen::{Draws, PIECE, PIECE_TRIES, WorldGenerator, piece_seed};

use super::content::{pack_folder, pack_ids, pack_texts};

/// The creatures of a world made with the packs `with`: the game pack, these, and those they need. Another pack of the
/// folder would change whose they are.
pub(super) fn load_creatures(
    content: &Path,
    with: &[String],
) -> Result<PackCreatures, Box<dyn Error>> {
    let ids = pack_ids(content)?;
    let texts: Vec<PackTexts> = ids
        .iter()
        .map(|id| pack_texts(&content.join(id)))
        .collect::<Result<_, _>>()?;
    let manifests = game_content::blocks::parse_manifests(
        texts
            .iter()
            .map(|pack| (pack.dir.as_str(), pack.manifest.as_str())),
    )?;
    let choice = PackChoice {
        game: None,
        add_ons: with.iter().cloned().collect(),
    };
    let chosen = game_content::blocks::choose_packs(&manifests, &choice)?.load;
    let mut rules = Vec::new();
    let mut sources = Vec::new();
    for (id, texts) in ids.iter().zip(&texts) {
        if chosen.contains(id) {
            let dir = content.join(id);
            rules.push(PackRules::read(id, &texts.dir, |folder| {
                pack_folder(&dir, folder)
            })?);
            sources.push(texts.source());
        }
    }
    let mut loaded = game_content::blocks::load_packs(&sources)?;
    let settled = settle(&mut loaded, &rules).map_err(|e| format!("{e}: {}", e.error))?;
    Ok(settled.creatures)
}

/// Of a file, its name, how many a region is meant for and how many blocks a side that has; 0 and 0 when nobody counts
/// them. The land gives some without counting: only those that died are made up for, up to that many.
pub(super) fn told((name, says): (&str, &SpawnFile)) -> String {
    let (most, region) = says
        .population
        .map_or((0, 0), |population| (population.most, population.region));
    format!("{name}|{most}|{region}")
}

/// What is known of the places of a file's creatures.
const PLACES: u8 = 0;
/// They come in a fluid: where in it depends on the world as it stands.
const IN_FLUID: u8 = 1;
/// They live under something, or in caves.
const UNDER: u8 = 2;
/// None comes with the land: they come around players, over time.
const OVER_TIME: u8 = 3;

/// What is known (u8, above), how many biomes of the land are theirs (u8) and which, then the places the land gives some
/// at, two i32 each: the first of those tried whose biome and height are right. The ground there is not looked at.
pub(super) fn lives(
    world: &WorldGenerator,
    settings: &WorldgenSettings,
    seed: u64,
    (name, says): (&str, &SpawnFile),
    out: &mut Vec<u8>,
) -> Result<(), std::num::TryFromIntError> {
    let place = &says.place;
    let wanted = |names: &[String]| -> Vec<bool> {
        let biomes = settings.biomes.iter();
        biomes
            .map(|biome| names.is_empty() || names.iter().any(|name| biome.is_named(name)))
            .collect()
    };
    let home = wanted(&place.biomes);
    let under = place.under_sky == Some(false) || !home.contains(&true);
    let known = match says.with_land {
        _ if under => UNDER,
        None => OVER_TIME,
        Some(_) if !place.fluids.is_empty() => IN_FLUID,
        Some(_) => PLACES,
    };
    let biomes: Vec<u8> = (0..=u8::MAX)
        .zip(&home)
        .filter(|&(_, &home)| home && !under)
        .map(|(biome, _)| biome)
        .collect();
    out.push(known);
    out.push(u8::try_from(biomes.len())?);
    out.extend(biomes);
    let Some(with_land) = says.with_land.filter(|_| known == PLACES) else {
        return Ok(());
    };
    let fits = |x: i32, z: i32| {
        let at = world.estimate(x, z);
        let feet = at.surface + 1;
        let is_dry = !at.course && at.surface > settings.sea_level;
        is_dry
            && home.get(usize::from(at.biome.0)) == Some(&true)
            && place
                .height
                .is_none_or(|(low, high)| (low..=high).contains(&feet))
    };
    let half = WORLD_HALF_EXTENT / (PIECE * CHUNK_SIZE);
    for piece in (-half..half).flat_map(|z| (-half..half).map(move |x| (x, z))) {
        let own = piece_seed(seed, name, piece);
        let Some(mut draws) = Draws::of_one_in(own, with_land.one_in) else {
            continue;
        };
        let mut tried = (0..PIECE_TRIES).map(|_| draws.place_in(piece));
        if let Some((x, z)) = tried.find(|&(x, z)| fits(x, z)) {
            out.extend(x.to_le_bytes());
            out.extend(z.to_le_bytes());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> &'static Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"))
    }

    /// The creatures are those of a world made with the packs asked for: another pack of the folder, that changes where
    /// some come from, is not asked.
    #[test]
    fn only_the_packs_of_the_world_say_where_creatures_live() {
        let names = |with: &[&str]| -> Vec<String> {
            let with: Vec<String> = with.iter().map(|&id| id.to_owned()).collect();
            let found = load_creatures(content(), &with).unwrap();
            found.spawns().map(|(name, _)| name.to_owned()).collect()
        };
        let game = names(&[]);
        assert!(!game.is_empty());
        assert!(
            game.iter()
                .all(|name| name.starts_with("mossholm_survival:")),
            "{game:?}"
        );
        assert_ne!(names(&["examples_creatures"]), game);
        assert!(load_creatures(content(), &["nowhere".to_owned()]).is_err());
    }

    #[test]
    fn a_file_that_counts_nobody_says_so() {
        assert_eq!(told(("t:a", &SpawnFile::default())), "t:a|0|0");
    }
}
