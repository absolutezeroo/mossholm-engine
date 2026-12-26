//! What the tests of the sounds share.

use game_content::pack::parse_manifest;
use game_content::sounds::{SoundPack, Sounds, load_sounds};

/// Everything a pack `t` says of its sounds: its sounds, its sets, its ambiences and its block looks, by
/// the name of their file.
#[derive(Default)]
pub struct Said<'a> {
    pub sounds: &'a [(&'a str, &'a str)],
    pub sets: &'a [(&'a str, &'a str)],
    pub ambiences: &'a [(&'a str, &'a str)],
    pub blocks: &'a [(&'a str, &'a str)],
}

pub fn load(said: &Said<'_>) -> Sounds {
    let manifest = parse_manifest(r#"(id: "t", version: "0.1.0", api_version: 1)"#).unwrap();
    let files = |all: &[(&str, &str)]| -> Vec<(String, String)> {
        let each = all.iter();
        each.map(|(name, text)| (format!("{name}.ron"), (*text).to_owned()))
            .collect()
    };
    let (sounds, sets) = (files(said.sounds), files(said.sets));
    let (ambiences, blocks) = (files(said.ambiences), files(said.blocks));
    load_sounds(&[SoundPack {
        dir: "t",
        manifest: &manifest,
        sounds: &sounds,
        sets: &sets,
        ambiences: &ambiences,
        block_looks: &blocks,
    }])
    .unwrap()
}

/// The sounds of a pack `t`, by the name of their file.
pub fn sounds(files: &[(&str, &str)]) -> Sounds {
    load(&Said {
        sounds: files,
        ..Said::default()
    })
}
