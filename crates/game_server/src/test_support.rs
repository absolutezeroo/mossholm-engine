//! What the crate's tests share: a temporary folder of their own, a write lock held on a
//! world database from outside its writer (to stall the writer, as a slow disk or another
//! process would), the shipped packs and its generator, a configuration pointing at a worlds
//! folder, a uniform checkpoint, and a bounded wait. Test builds only.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use bevy::prelude::Entity;
use game_content::modes::{ModeRules, ModeTable};
use game_persistence::{Checkpoint, ChunkBlob, ChunkKey};
use game_protocol::ChunkPayload;
use game_sim::{GameModes, PlayerMode};
use game_voxel::{BlockId, BlockRegistry, ChunkPos, ChunkRevision};
use game_worldgen::WorldGenerator;
use sqlx::{ConnectOptions, Connection, SqliteConnection};

use crate::{PackWorldgen, ServerConfig};

/// A fresh folder, removed when dropped (also when the test panics; declare it before what
/// holds files in it, so it is dropped after them). Its name is unique in the machine: the
/// prefix and the test name, the process id and a per-process counter, so neither two tests
/// of one `cargo test` process nor two folders of one test ever share it.
pub(crate) struct TempDir(pub(crate) PathBuf);

impl TempDir {
    /// `voxel-<prefix>-<test>-<pid>-<n>` in the system's temporary folder.
    pub(crate) fn new(prefix: &str, test: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("voxel-{prefix}-{test}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// The world database file in it.
    pub(crate) fn db(&self) -> PathBuf {
        self.0.join("world.sqlite")
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A `BEGIN IMMEDIATE` transaction held on a world database by a connection of its own: the
/// writer's next transaction waits for it (up to its `busy_timeout`), while readers go on
/// (WAL). Released by [`WriteLock::release`] (committed, the writer goes on); dropped, the
/// connection closes and SQLite rolls it back.
pub(crate) struct WriteLock {
    runtime: tokio::runtime::Runtime,
    connection: SqliteConnection,
}

impl WriteLock {
    pub(crate) fn hold(path: &Path) -> Self {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let connection = runtime.block_on(async {
            let mut connection = sqlx::sqlite::SqliteConnectOptions::new()
                .filename(path)
                .connect()
                .await
                .unwrap();
            sqlx::query("BEGIN IMMEDIATE")
                .execute(&mut connection)
                .await
                .unwrap();
            connection
        });
        Self {
            runtime,
            connection,
        }
    }

    /// Commits the (empty) transaction and closes the connection: the writer goes on.
    pub(crate) fn release(self) {
        let Self {
            runtime,
            mut connection,
        } = self;
        runtime.block_on(async {
            sqlx::query("COMMIT")
                .execute(&mut connection)
                .await
                .unwrap();
            connection.close().await.unwrap();
        });
    }
}

/// Another program's handle on `path`: until it is dropped, Windows refuses to rename, replace or
/// remove the file (std's own handles share it for removal).
#[cfg(windows)]
pub(crate) fn hold_against_removal(path: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt as _;
    const FILE_SHARE_READ: u32 = 1;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .unwrap()
}

/// The repository's content, read from disk like the servers do (`load_content`).
pub(crate) fn shipped_content() -> (BlockRegistry, PackWorldgen) {
    crate::load_content(
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content")),
        &game_content::blocks::PackChoice::default(),
    )
    .unwrap()
}

/// Copies the definitions of the pack `from` into `to`, each file's text through `rewritten`: the
/// `.ron` files of every folder it has but `assets/`, however deep. No folder is named here, because
/// its files name each other: one left out, and the pack is refused.
pub(crate) fn copy_definitions(from: &Path, to: &Path, rewritten: impl Fn(String) -> String) {
    for folder in std::fs::read_dir(from).unwrap() {
        let folder = folder.unwrap();
        if folder.path().is_dir() && folder.file_name() != "assets" {
            copy_ron(&folder.path(), &to.join(folder.file_name()), &rewritten);
        }
    }
}

/// The `.ron` files of `from` and of the folders in it, as [`copy_definitions`] copies them.
fn copy_ron(from: &Path, to: &Path, rewritten: &impl Fn(String) -> String) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let (path, to) = {
            let entry = entry.unwrap();
            (entry.path(), to.join(entry.file_name()))
        };
        if path.is_dir() {
            copy_ron(&path, &to, rewritten);
        } else if path.extension().is_some_and(|extension| extension == "ron") {
            let text = std::fs::read_to_string(&path).unwrap();
            std::fs::write(to, rewritten(text)).unwrap();
        }
    }
}

/// The repository's content folder copied into `dir`, what a server reads of it (each pack's
/// `pack.ron` and definitions), for a test that adds packs to it. Returns the copy.
pub(crate) fn copied_content(dir: &Path) -> PathBuf {
    let shipped = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let content = dir.join("content");
    for pack in std::fs::read_dir(shipped).unwrap() {
        let (from, to) = {
            let pack = pack.unwrap();
            (pack.path(), content.join(pack.file_name()))
        };
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(from.join("pack.ron"), to.join("pack.ron")).unwrap();
        copy_definitions(&from, &to, |text| text);
    }
    content
}

/// The shipped packs' world generator (its shipped `worldgen.ron`, the content's block ids),
/// seed 7.
pub(crate) fn shipped_generator() -> WorldGenerator {
    let registry = game_content::test_support::shipped_registry();
    let worldgen = game_content::worldgen::load_worldgen(
        include_str!("../../../content/mossholm_survival/world/worldgen.ron"),
        &registry,
    )
    .unwrap();
    WorldGenerator::with_fluids(
        7,
        &worldgen,
        &registry,
        &game_content::test_support::shipped_fluids(),
    )
    .unwrap()
}

/// The shipped world with a cave entrance tried in every chunk column: many
/// columns breached around the spawn, with the shipped blocks (leaves and speleothems let the
/// sky through).
pub(crate) fn entrance_generator() -> WorldGenerator {
    let registry = game_content::test_support::shipped_registry();
    let mut worldgen = game_content::worldgen::load_worldgen(
        include_str!("../../../content/mossholm_survival/world/worldgen.ron"),
        &registry,
    )
    .unwrap();
    let entrances = worldgen
        .caves
        .as_mut()
        .and_then(|caves| caves.entrances.as_mut())
        .expect("the shipped packs has cave entrances");
    entrances.cell = 32;
    entrances.chance = 1.0;
    entrances.above_sea = -256;
    entrances.max_slope = 16;
    WorldGenerator::with_fluids(
        7,
        &worldgen,
        &registry,
        &game_content::test_support::shipped_fluids(),
    )
    .unwrap()
}

/// The shipped terrain under a dense wood of oaks on every biome: a tree in most
/// 4-block cells, so the spawn column and its neighbours are covered.
pub(crate) fn grove_generator() -> WorldGenerator {
    let registry = game_content::test_support::shipped_registry();
    let src = include_str!("../../../content/mossholm_survival/world/worldgen.ron");
    let placement = |biome: &str, soil: &str| {
        let salt = biome.rsplit(':').next().unwrap_or(biome);
        format!(
            r#"(
                biome: "{biome}",
                salt: "test:{salt}_oaks",
                cell: 4,
                spread: 1,
                chance: 1.0,
                groves: None,
                max_slope: 16,
                ground: ["mossholm_survival:{soil}"],
                kinds: [(kind: "test:oak", weight: 1)],
            ),"#
        )
    };
    let section = format!(
        r#"
        features: (
            programs: {{
                "test:oak": [["uuuu[ee[u]]u[ww[u]]uu", "uuuuu[ss[u]]u[e]uu"]],
            }},
            kinds: [(
                name: "test:oak",
                programs: "test:oak",
                stem: "mossholm_survival:oak_branch",
                // Thick enough that the stems' bases are full cubes: sky blockers.
                taper: 6,
                limb_radius: 7,
                cover: Some((
                    block: "mossholm_survival:oak_leaves[placed=false]",
                    around: 3,
                    radius: 2,
                    height: 1,
                    skip: 0.2,
                )),
            )],
            placements: [{}],
        ),
        "#,
        [
            ("core:plains", "grass_block"),
            ("core:desert", "sand"),
            ("core:mountains", "stone"),
            ("core:forest", "grass_block"),
            ("core:birch_forest", "grass_block"),
            ("core:dark_forest", "grass_block"),
            ("core:taiga", "podzol"),
            ("core:snowy_taiga", "snow_block"),
            ("core:savanna", "grass_block"),
            ("core:jungle", "grass_block"),
            ("core:cherry_grove", "grass_block"),
            ("mossholm_survival:snowy_peaks", "snow_block"),
            ("mossholm_survival:alpine_forest", "podzol"),
            ("mossholm_survival:alpine_meadow", "grass_block"),
            ("mossholm_survival:foothills", "grass_block"),
        ]
        .map(|(biome, ground)| placement(biome, ground))
        .concat(),
    );
    let worldgen = game_content::worldgen::load_worldgen(
        &game_content::test_support::worldgen_with_features(src, &section),
        &registry,
    )
    .unwrap();
    WorldGenerator::with_fluids(
        7,
        &worldgen,
        &registry,
        &game_content::test_support::shipped_fluids(),
    )
    .unwrap()
}

/// The default configuration, its worlds in `worlds_dir` (as `VOXEL_WORLDS_DIR` sets it).
pub(crate) fn worlds_config(worlds_dir: &Path) -> ServerConfig {
    let dir = worlds_dir.display().to_string();
    let env = move |name: &str| (name == crate::env::WORLDS_DIR).then(|| dir.clone());
    ServerConfig::from_env(&env).unwrap().config
}

/// A checkpoint of chunk `pos` holding `block` everywhere, at `revision`.
pub(crate) fn uniform_checkpoint(
    pos: ChunkPos,
    revision: ChunkRevision,
    block: BlockId,
) -> Checkpoint {
    Checkpoint {
        chunk: ChunkKey::main(pos).unwrap(),
        revision,
        blob: ChunkBlob::from_payload(&ChunkPayload::Uniform(block)).unwrap(),
        parts: None,
        fluids: None,
    }
}

/// A checkpoint of chunk `pos` holding `storage`, at `revision` (the bytes the wire would
/// send).
pub(crate) fn checkpoint_of(
    pos: ChunkPos,
    revision: ChunkRevision,
    storage: &game_voxel::ChunkStorage,
) -> Checkpoint {
    let message = crate::world::chunk_data_at(pos, &storage.clone().into(), revision).unwrap();
    crate::world::checkpoint_from(game_persistence::RealmId::MAIN, &message).unwrap()
}

/// Polls `done` every millisecond until it holds; fails the test once `timeout` has passed.
pub(crate) fn wait_until(timeout: Duration, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while !done() {
        assert!(Instant::now() < deadline, "not reached in time");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Puts `player` in a mode of these `rules`, the only one there is.
pub(crate) fn live_by(app: &mut bevy::app::App, player: Entity, rules: ModeRules) {
    let modes = ModeTable::new(vec![("a:mode".to_owned(), rules)], None).unwrap();
    app.insert_resource(GameModes(modes));
    app.world_mut().entity_mut(player).insert(PlayerMode(0));
}
