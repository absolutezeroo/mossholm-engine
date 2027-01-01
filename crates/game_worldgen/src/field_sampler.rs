//! One named field of a pack at any place of a world, without a generator: what the tools draw and
//! what the tests judge.

use game_content::ContentError;
use game_content::worldgen::WorldgenSettings;

use crate::courses::{CourseLand, dry_land};
use crate::fields::Program;

/// One named field of a pack, read alone: what the tools draw.
pub struct FieldSampler {
    pub(crate) program: Program<1>,
    bounds: (f32, f32),
    /// What it reads the fluid of: `None` for a field that reads none, and without courses.
    courses: Option<CourseLand>,
    dry: [f32; 4],
}

impl FieldSampler {
    /// The field `name` of `settings` in the world `seed`; `None` when no field has that name.
    pub fn new(
        seed: u64,
        settings: &WorldgenSettings,
        name: &str,
    ) -> Result<Option<Self>, Vec<ContentError>> {
        let graph = settings.field_graph()?;
        Ok(graph.field(name).map(|node| Self {
            program: Program::new(seed, &graph, [node]),
            bounds: graph.bounds(node).unwrap_or_default(),
            courses: (graph.rank(node) > 1)
                .then(|| CourseLand::new(seed, settings, &graph))
                .flatten(),
            dry: dry_land(settings),
        }))
    }

    /// Its value in the block column `(x, z)`.
    pub fn at(&self, x: i32, z: i32) -> f32 {
        let near = || match &self.courses {
            Some(courses) => courses.near(x, z),
            None => self.dry,
        };
        let [[value]] = self
            .program
            .run_near(&[x], &[z], &|| near().map(|value| [value]));
        value
    }

    /// The values it stays between, both included.
    pub fn bounds(&self) -> (f32, f32) {
        self.bounds
    }
}
