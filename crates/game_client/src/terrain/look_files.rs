//! The packs' look files as they were read ([`LookFiles`]), kept to name what their authors got
//! wrong about the blocks they draw.
//!
//! At start-up the client reads the looks with no registry ([`crate::content::load_block_textures`])
//! and refuses only what is wrong whatever the blocks are. The rest (a pose on a property the
//! block has not, a value it cannot take, `translucent` on an opaque block) shows once a registry
//! is known, and drawing goes on without a word: the look is drawn as if the faulty line were not
//! there. It is a warning in the log and never an error, since a client plays on a server whose
//! blocks may be anything (ADR 0012, decision D11). Each mistake is told once a run, however many
//! worlds are played: `game` looks for them as it starts, against the packs' own blocks
//! ([`LookFiles::tell_own`]), and every client when a server's registry arrives
//! ([`LookFiles::tell_against_server`], `net::pre_game`).

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_content::{BlockTag, ContentError, PackManifest, RegistryOf};
use game_voxel::BlockRegistry;

/// One pack's look files: what [`game_content::PackLooks`] borrows.
#[derive(Clone, Debug)]
pub(crate) struct PackLookFiles {
    /// Its folder, as messages show it.
    pub dir: String,
    pub id: String,
    pub appearances: Vec<(String, String)>,
    pub textures: Vec<String>,
    pub texture_meta: Vec<(String, String)>,
}

/// The look files of every pack of the content folder (module doc).
#[derive(Resource, Clone, Debug, Default)]
pub struct LookFiles {
    packs: Vec<PackLookFiles>,
    manifests: Vec<PackManifest>,
    tags: BTreeMap<String, BlockTag>,
    /// The mistakes told since the client started: at most what the local files hold, whatever the
    /// servers send.
    pub(crate) told: BTreeSet<String>,
}

impl LookFiles {
    pub(crate) fn new(
        packs: Vec<PackLookFiles>,
        manifests: Vec<PackManifest>,
        tags: BTreeMap<String, BlockTag>,
    ) -> Self {
        Self {
            packs,
            manifests,
            tags,
            told: BTreeSet::new(),
        }
    }

    /// The looks of the packs `wanted` says.
    pub(crate) fn looks(
        &self,
        wanted: impl Fn(&str) -> bool,
    ) -> Vec<game_content::PackLooks<'_, String>> {
        self.packs
            .iter()
            .filter(|pack| wanted(&pack.id))
            .map(|pack| game_content::PackLooks {
                dir: &pack.dir,
                id: &pack.id,
                appearance_files: &pack.appearances,
                texture_files: &pack.textures,
                texture_meta_files: &pack.texture_meta,
                tags: &self.tags,
            })
            .collect()
    }

    /// Logs each mistake of the packs a world of `game` loads against `registry`, their own
    /// blocks'. The folder's other packs are left out: none of their blocks is there; they are named,
    /// with why (`game_server::load_content` does so too, but in `game` before anything is logged).
    pub fn tell_own(&mut self, registry: &BlockRegistry, game: &str) {
        for (pack, why) in game_content::packs_left_out(&self.manifests, game) {
            warn!("the pack `{pack}` of the content folder is not loaded: {why}");
        }
        let loaded = game_content::pack_set(&self.manifests, game);
        let looks = self.looks(|id| loaded.contains(id));
        let mistakes = game_content::appearance_mistakes(&looks, registry, RegistryOf::ThesePacks);
        self.tell(&mistakes);
    }

    /// Logs each mistake against the `registry` a server sent, but for what it may lack.
    pub(crate) fn tell_against_server(&mut self, registry: &BlockRegistry) {
        let looks = self.looks(|_| true);
        let mistakes = game_content::appearance_mistakes(&looks, registry, RegistryOf::AServer);
        self.tell(&mistakes);
    }

    fn tell(&mut self, mistakes: &[ContentError]) {
        for mistake in mistakes.iter().map(ToString::to_string) {
            if !self.told.contains(&mistake) {
                warn!("a block's look does not fit the block: {mistake}");
                self.told.insert(mistake);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST, GAME_PACK_ID};
    use game_content::{ENGINE_PACK_ID, load_engine_pack, parse_manifest};

    use super::*;

    /// The files of the pack `id` in `dir`: its looks, each drawn with `stone` or `dirt`.
    pub(crate) fn look_files(dir: &str, id: &str, looks: &[(&str, &str)]) -> PackLookFiles {
        PackLookFiles {
            dir: dir.to_owned(),
            id: id.to_owned(),
            appearances: looks
                .iter()
                .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
                .collect(),
            textures: vec!["dirt.png".to_owned(), "stone.png".to_owned()],
            texture_meta: Vec::new(),
        }
    }

    const GATE: &str = r#"(
    textures: all("stone"),
    states: [(when: { "opened": true }, textures: all("dirt"))],
)"#;

    /// Air and `mossholm:gate`, whose property is `open`.
    fn registry() -> BlockRegistry {
        let blocks = [
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "gate.ron",
                r#"(color: (1, 2, 3), properties: { "open": bool })"#,
            ),
        ];
        load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &blocks).unwrap()
    }

    fn files() -> LookFiles {
        let stray = ("stray.ron", r#"(textures: all("stone"))"#);
        LookFiles::new(
            vec![
                look_files(ENGINE_DIR, ENGINE_PACK_ID, &[("gate.ron", GATE), stray]),
                look_files("content/aside", "aside", &[stray]),
            ],
            vec![
                parse_manifest(ENGINE_MANIFEST).unwrap(),
                parse_manifest(r#"(id: "aside", version: "1.0.0", api_version: 1)"#).unwrap(),
            ],
            BTreeMap::new(),
        )
    }

    fn opened() -> String {
        format!(
            "{ENGINE_DIR}/assets/blocks/gate.ron:3: states[0].when: expected a property of the \
             block and values it has"
        )
    }

    /// Audit 2, COMPOSANTS-04: against the packs' own blocks every mistake is told, but a pack the
    /// world does not load is not judged on blocks it was never asked for.
    #[test]
    fn every_mistake_of_the_loaded_packs_is_told() {
        let mut files = files();
        files.tell_own(&registry(), ENGINE_PACK_ID);
        let stray = format!(
            "{ENGINE_DIR}/assets/blocks/stray.ron: no loaded pack defines block `mossholm:stray`"
        );
        assert_eq!(files.told, BTreeSet::from([opened(), stray]));
        // The server of the same world has nothing more to say.
        let told = files.told.clone();
        files.tell_against_server(&registry());
        assert_eq!(files.told, told);
    }

    /// Decision D11: a server may lack the block of a file, no mistake; what a file says of a block
    /// it has is still judged.
    #[test]
    fn a_server_without_a_block_is_no_mistake() {
        let mut files = files();
        files.tell_against_server(&registry());
        assert_eq!(files.told, BTreeSet::from([opened()]));
    }

    /// The content folder as the `game` binary reads it: its files are kept, and fit.
    #[test]
    fn the_shipped_looks_fit_their_blocks() {
        let content = crate::content::default_content_dir();
        let mut files = crate::content::load_block_textures(&content).unwrap().files;
        assert!(files.packs.iter().any(|pack| pack.id == GAME_PACK_ID));
        assert_eq!(files.manifests.len(), files.packs.len());
        files.tell_own(
            &crate::content::load_shipped_registry().unwrap(),
            GAME_PACK_ID,
        );
        assert!(files.told.is_empty(), "{:#?}", files.told);
    }
}
