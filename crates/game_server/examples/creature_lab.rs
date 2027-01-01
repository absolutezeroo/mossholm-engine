//! `cargo run --release -p game_server --example creature_lab -- <kind>[=count] ... [--days N] [--floor BLOCK]
//! [--content DIR] [--scene NAME [--seconds N]]` (what `cargo xtask creature-lab` runs, ADR 0097): creatures lived in on a flat field, without
//! the game, and what they did of their days. Several kinds share the field: who hunts whom is seen there.
//! Prints the report (`game_server::creature_lab::CreatureLabReport::to_text`). With `--scene`, what so many cost
//! instead (`CreatureLoadReport::to_text`).

use std::path::PathBuf;

use anyhow::{Context, bail};
use game_server::creature_lab::{
    CreatureLab, CreatureLoad, Scene, run_creature_lab, run_creature_load,
};

const USAGE: &str = "usage: <kind>[=count] ... [--days N] [--floor BLOCK] [--content DIR]\n       <kind>=count ... --scene scattered|packed|panic|maze|farm [--seconds N] [--floor BLOCK] [--content DIR]";
/// How many of a kind there are, and the days they live, when nothing is said.
const COUNT: u32 = 10;
const DAYS: f32 = 3.0;
/// How long a scene is measured, in seconds.
const SECONDS: f32 = 60.0;

#[expect(clippy::print_stdout, reason = "the report is this tool's output")]
fn main() -> anyhow::Result<()> {
    let mut lab = CreatureLab {
        kinds: Vec::new(),
        floor: None,
        days: DAYS,
    };
    let (mut scene, mut seconds) = (None, SECONDS);
    let mut content_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().with_context(|| format!("{arg}: {USAGE}"));
        match arg.as_str() {
            "--days" => lab.days = value()?.parse().context("--days")?,
            "--seconds" => seconds = value()?.parse().context("--seconds")?,
            "--scene" => {
                let name = value()?;
                let found = Scene::named(&name);
                scene = Some(found.with_context(|| format!("no scene `{name}`; {USAGE}"))?);
            }
            "--floor" => lab.floor = Some(value()?),
            "--content" => content_dir = PathBuf::from(value()?),
            flag if flag.starts_with("--") => bail!("unknown option `{flag}`; {USAGE}"),
            kind => {
                let (name, count) = match kind.split_once('=') {
                    Some((name, count)) => (name, count.parse::<u32>().context(USAGE)?),
                    None => (kind, COUNT),
                };
                lab.kinds.push((name.to_owned(), count));
            }
        }
    }
    if lab.kinds.is_empty() {
        bail!("which creature? {USAGE}");
    }
    let (blocks, content) = game_server::load_content(&content_dir, &Default::default())
        .with_context(|| format!("loading the content in {}", content_dir.display()))?;
    if let Some(scene) = scene {
        let load = CreatureLoad {
            kinds: lab.kinds,
            floor: lab.floor,
            scene,
            seconds,
        };
        print!("{}", run_creature_load(&blocks, &content, &load)?.to_text());
        return Ok(());
    }
    print!("{}", run_creature_lab(&blocks, &content, &lab)?.to_text());
    Ok(())
}
