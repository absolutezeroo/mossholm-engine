//! The distance fog follows the view distance (ADR 0014, amendment of 2026-12-10): it hides
//! the edge of the drawn world, wherever the server puts it.
//!
//! The server streams a cylinder of radius `R` chunks around the player's chunk; the client
//! meshes a chunk only once its 26 neighbours are loaded, so it draws `R - 2`
//! (`Interest::drawn`). The nearest chunk it does not draw is then `R - 1.5` chunks from the
//! centre of the player's chunk, so at least `(R - 2) × 32` blocks from a player anywhere in
//! it: the fog is opaque there, and starts at a fraction of that. `R` is the radius the
//! server granted, or the request until it answers ([`effective_view_distance`]). The
//! camera sits behind the player, so the edge ahead is a little farther than the fog's end.
//!
//! With a far view granted (ADR 0046), the far tiles draw the land beyond the full chunks: the
//! fog is opaque at the far view's edge instead, its start scaled by the same fraction, and the
//! border of the full chunks is a change of detail, not a fog wall ([`fog_range_with_far_view`]).
//!
//! What a server grants may change at any moment: a nearer fog comes at once, since it hides an edge,
//! and a farther one opens little by little ([`opened`]), so that no change of mind makes the land come
//! and go like a flash.
//!
//! The fog has the sky's colour in each direction (ADR 0080): the shaders ask `sky_colour`, never
//! the camera's [`DistanceFog`], whose range alone they read. [`fit_fog`] says which sky the frame
//! draws ([`DrawnSky`]): the present one in a session, the constant one on the title.
//!
//! An eye in a fluid (ADR 0047) sees that fluid's fog instead ([`eye_fluid`], its look the
//! pack's): from the eye on, opaque at the look's distance, the sky as well.

use bevy::prelude::*;
use bevy::time::Real;
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, Face, appearance::FluidLook};

use crate::app_state::AppState;
use crate::coords::block_at;
use crate::net::view_distance::{GrantedViewDistance, effective_view_distance};
use crate::terrain::chunks::Appearances;
use crate::terrain::far::GrantedFarView;
use crate::video_options::view_distance::ViewDistance;

use super::finite_clamp;
use super::sky::limit::LimitedSky;
use super::sky::{DrawnSky, SkyFog, SkyNow};

/// The fog tunables (INV-22): `Default` is the code default, the `fog` section of the client's
/// `client.ron` (`crate::settings`) overrides it. Values are clamped where used
/// ([`fog_range`]).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct FogSettings {
    /// Where the fog starts, as a fraction of where it is opaque (0 to 1).
    pub start_fraction: f32,
    /// The fog is opaque no nearer than this, in blocks, whatever the view distance (at the
    /// smallest one, 2 chunks, only the player's own chunk column is drawn).
    pub min_end: f32,
}

impl Default for FogSettings {
    /// 0.60: at the default view distance (8 chunks), fog from about 115 to 192 blocks. Clear
    /// weather has to be clear for the fog of another to be felt (ADR 0080).
    fn default() -> Self {
        Self {
            start_fraction: 0.6,
            min_end: 24.0,
        }
    }
}

/// The fog of a sky that says nothing of its own, in the view of the last frame.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct OpenFog {
    /// Where it starts, a share of [`Self::end`].
    pub start: f32,
    /// Where it hides everything, in blocks.
    pub end: f32,
}

impl Default for OpenFog {
    fn default() -> Self {
        let view = effective_view_distance(ViewDistance::default(), GrantedViewDistance(None));
        let (start, end) = fog_range(view, &FogSettings::default());
        Self {
            start: start / end,
            end,
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<FogSettings>()
        .init_resource::<OpenFog>()
        .init_resource::<SkyNow>()
        .init_resource::<DrawnSky>()
        .add_systems(PostUpdate, fit_fog);
}

/// The linear fog `(start, end)`, in blocks, for a view distance of `chunks`.
pub fn fog_range(chunks: u8, settings: &FogSettings) -> (f32, f32) {
    let drawn = f32::from(chunks.saturating_sub(2)) * CHUNK_SIZE as f32;
    let end = drawn.max(finite_clamp(settings.min_end, 1.0, f32::MAX));
    (end * finite_clamp(settings.start_fraction, 0.0, 1.0), end)
}

/// The linear fog `(start, end)`, in blocks, for a view distance of `chunks` and the far view
/// granted, `far` chunks: [`fog_range`] without a far view (`None` or 0), else opaque at the
/// far view's edge (never nearer than without it), starting at the same fraction of that.
pub fn fog_range_with_far_view(chunks: u8, far: Option<u8>, settings: &FogSettings) -> (f32, f32) {
    let near = fog_range(chunks, settings);
    let Some(far) = far.filter(|&far| far > 0) else {
        return near;
    };
    let end = (f32::from(far) * CHUNK_SIZE as f32).max(near.1);
    (end * finite_clamp(settings.start_fraction, 0.0, 1.0), end)
}

/// How fast a fog opens: its end goes e^0.5 (1.65) times farther in a second, so that a place it hid
/// takes one to be wholly seen. Not a setting: it bounds what a server asks.
const OPENS_A_SECOND: f32 = 0.5;

/// The fog `open` as it may follow, after `dt_s` seconds, one that ended at `shown`; at once without
/// one, or without a clock.
fn opened(shown: Option<f32>, open: (f32, f32), dt_s: Option<f32>) -> (f32, f32) {
    let (Some(shown), Some(dt_s)) = (shown, dt_s) else {
        return open;
    };
    let end = shown * (OPENS_A_SECOND * dt_s.clamp(0.0, 1.0)).exp();
    if end < open.1 {
        (open.0 * end / open.1, end)
    } else {
        open
    }
}

/// The linear fog `(start, end)` of a sky whose own is `fog`, where [`fog_range_with_far_view`] is
/// `open`: never past what is drawn.
fn sky_fog((start, end): (f32, f32), fog: SkyFog) -> (f32, f32) {
    let near = (end * finite_clamp(fog.end, 0.0, 1.0)).max(1.0).min(end);
    let start = (fog.start).map_or(start, |start| end * finite_clamp(start, 0.0, 1.0));
    (start.min(near), near)
}

/// The fluid whose inside an eye at `eye` sees: its cell's, when the eye is under its surface
/// (the whole cell under the same fluid, or under a ceiling that no open surface meets, as it is
/// drawn). `None` out of any fluid, and in a chunk not loaded.
pub fn eye_fluid(world: &VoxelWorld, registry: &BlockRegistry, eye: Vec3) -> Option<BlockId> {
    if !eye.is_finite() {
        return None;
    }
    let pos: BlockPos = block_at(eye);
    let fluid = world.fluid(pos)?;
    let state = registry.fluid(fluid)?;
    let holds = |pos: BlockPos| {
        world.fluid(pos).is_some_and(|other| {
            registry.fluid(other).is_some()
                && registry.block_type(other) == registry.block_type(fluid)
        })
    };
    let covered = |pos: BlockPos| {
        world
            .block(Face::PosY.neighbor(pos))
            .is_some_and(|block| registry.occluded_faces(block) & (1 << Face::NegY as u8) != 0)
    };
    let full = |pos: BlockPos| holds(Face::PosY.neighbor(pos)) || covered(pos);
    let depth = (eye.y - eye.y.floor()) * 16.0;
    let brimful = || {
        let sides = Face::ALL.into_iter().filter(|face| face.offset()[1] == 0);
        let mut beside = sides.map(|face| face.neighbor(pos));
        holds(Face::PosY.neighbor(pos))
            || ((state.is_source() || state.falling)
                && covered(pos)
                && beside.all(|beside| !holds(beside) || full(beside)))
    };
    (depth < f32::from(state.surface()) || brimful()).then_some(fluid)
}

/// The fog of an eye in a fluid that looks like `look`: its colour, and its linear range, never
/// farther than `end`, where the drawn world may stop.
fn fluid_fog(look: FluidLook, end: f32) -> (Color, (f32, f32)) {
    let [r, g, b] = look.fog_color;
    (
        Color::srgb_u8(r, g, b),
        (0.0, f32::from(look.fog_distance.max(1)).min(end)),
    )
}

/// Says which sky the frame draws, and sets every camera's linear fog to
/// [`fog_range_with_far_view`] of the effective view distance and the far view granted; or both to
/// the fog of the fluid the camera is in. The colour of the camera's fog and the clear colour,
/// which show only where the shaders' own is not (a first frame, a camera without the sky), follow
/// the horizon. Writes only what differs, so an unchanged fog is never marked changed.
pub(crate) fn fit_fog(
    (view, granted, far): (
        Res<'_, ViewDistance>,
        Res<'_, GrantedViewDistance>,
        Option<Res<'_, GrantedFarView>>,
    ),
    settings: Res<'_, FogSettings>,
    (world, blocks, looks): (
        Option<Res<'_, VoxelWorld>>,
        Option<Res<'_, Blocks>>,
        Option<Res<'_, Appearances>>,
    ),
    // Not the game's time, that a pause may stop.
    (time, mut shown): (Option<Res<'_, Time<Real>>>, Local<'_, Option<f32>>),
    (now, limited, state, mut own, mut drawn, clear): (
        Res<'_, SkyNow>,
        Option<Res<'_, LimitedSky>>,
        Option<Res<'_, State<AppState>>>,
        ResMut<'_, OpenFog>,
        ResMut<'_, DrawnSky>,
        Option<ResMut<'_, ClearColor>>,
    ),
    mut fogs: Query<'_, '_, (&mut DistanceFog, Option<&Transform>)>,
) {
    let open = fog_range_with_far_view(
        effective_view_distance(*view, *granted),
        far.and_then(|far| far.0),
        &settings,
    );
    // The menus of the title are written over a sky of one known colour. An app without states
    // plays.
    let plays = state.is_none_or(|state| *state.get() == AppState::Session);
    let open = opened(*shown, open, time.map(|time| time.delta_secs()));
    // The first of a session is shown at once.
    *shown = plays.then_some(open.1);
    own.set_if_neq(OpenFog {
        start: open.0 / open.1.max(1.0),
        end: open.1,
    });
    let now = limited.map_or(*now, |limited| limited.sky);
    let open_sky = if plays { now } else { SkyNow::default() };
    let open = sky_fog(open, open_sky.fog);
    let mut sky = open_sky;
    for (mut fog, eye) in &mut fogs {
        // The camera has no parent: its `Transform` is where it is this frame.
        let fluid = match (&world, &blocks, &looks, eye) {
            (Some(world), Some(blocks), Some(looks), Some(eye)) => {
                eye_fluid(world, &blocks.0, eye.translation).map(|fluid| looks.0.fluid(fluid))
            }
            _ => None,
        };
        let (color, (start, end)) =
            fluid.map_or((open_sky.horizon, open), |look| fluid_fog(look, open.1));
        if fluid.is_some() {
            sky = open_sky.all_around(color);
        }
        if fog.color != color {
            fog.color = color;
        }
        let fitted = matches!(
            fog.falloff,
            FogFalloff::Linear { start: s, end: e } if s == start && e == end
        );
        if !fitted {
            fog.falloff = FogFalloff::Linear { start, end };
        }
    }
    if let Some(mut clear) = clear
        && clear.0 != sky.horizon
    {
        clear.0 = sky.horizon;
    }
    drawn.set_if_neq(DrawnSky(sky));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SKY;

    /// A dusk no default looks like.
    fn dusk() -> SkyNow {
        SkyNow {
            level: 0.6,
            zenith: Color::srgb_u8(0x4c, 0x5c, 0xae),
            horizon: Color::srgb_u8(0xa5, 0x8f, 0xc0),
            lit: Color::srgb_u8(0xff, 0x9c, 0x6e),
            ..SkyNow::default()
        }
    }

    #[test]
    fn the_fog_ends_where_the_drawn_world_may_end() {
        let settings = FogSettings::default();
        let (start, end) = fog_range(8, &settings);
        assert_eq!(end, 6.0 * 32.0);
        assert!((start - 0.6 * 192.0).abs() < 1e-3);
        assert_eq!(fog_range(24, &settings).1, 22.0 * 32.0);
        // The smallest view distance draws only the player's column: the floor applies.
        assert_eq!(fog_range(2, &settings).1, 24.0);
        assert!(fog_range(3, &settings).1 >= 24.0);
    }

    #[test]
    fn bad_settings_never_make_a_broken_fog() {
        let bad = FogSettings {
            start_fraction: f32::NAN,
            min_end: -5.0,
        };
        let (start, end) = fog_range(2, &bad);
        assert!(start.is_finite() && end.is_finite());
        assert!(0.0 <= start && start <= end && end >= 1.0);
        let over = FogSettings {
            start_fraction: 3.0,
            ..FogSettings::default()
        };
        let (start, end) = fog_range(8, &over);
        assert_eq!(start, end);
    }

    /// A sky brings the fog nearer, in shares of what is drawn, and never farther.
    #[test]
    fn the_sky_says_how_near_the_fog_is() {
        let of = |start, end| sky_fog((60.0, 100.0), SkyFog { start, end });
        assert_eq!(sky_fog((60.0, 100.0), SkyFog::default()), (60.0, 100.0));
        assert_eq!(of(Some(0.25), 0.5), (25.0, 50.0));
        assert_eq!(of(None, 0.5), (50.0, 50.0), "never past its end");
        assert_eq!(of(Some(7.0), 3.0), (100.0, 100.0));
        assert_eq!(of(Some(f32::NAN), f32::NAN), (0.0, 1.0));
    }

    /// A far view granted moves the opaque end to its edge, the start scaled alike; none (or 0)
    /// leaves the fog of the full chunks; a far view nearer than the full chunks never pulls the
    /// fog in.
    #[test]
    fn the_fog_follows_the_far_view_when_one_is_granted() {
        let settings = FogSettings::default();
        assert_eq!(
            fog_range_with_far_view(12, None, &settings),
            fog_range(12, &settings)
        );
        assert_eq!(
            fog_range_with_far_view(12, Some(0), &settings),
            fog_range(12, &settings)
        );
        let (start, end) = fog_range_with_far_view(12, Some(128), &settings);
        assert_eq!(end, 128.0 * 32.0);
        assert!((start - 0.6 * end).abs() < 1e-3);
        assert_eq!(
            fog_range_with_far_view(32, Some(4), &settings),
            fog_range(32, &settings),
            "4 chunks of far view, 30 of full chunks drawn"
        );
    }

    /// A server that grants much, then little, each half second: the land goes once and comes back
    /// slowly, however often it changes its mind. What it settles on is reached, exactly.
    #[test]
    fn a_fog_closes_at_once_and_opens_slowly() {
        const DT: f32 = 1.0 / 60.0;
        let (near, far) = ((14.4, 24.0), (2457.6, 4096.0));
        assert_eq!(opened(None, far, Some(DT)), far, "the first of a session");
        assert_eq!(opened(Some(near.1), far, None), far, "no clock");
        assert_eq!(opened(Some(far.1), near, Some(DT)), near);
        let mut end = far.1;
        for frame in 0..600 {
            let asked = if frame / 30 % 2 == 0 { near } else { far };
            let (start, now) = opened(Some(end), asked, Some(DT));
            assert!((start / now - 0.6).abs() < 1e-4);
            assert!(now <= near.1 * 1.3, "{now}");
            end = now;
        }
        let mut seconds = 0.0;
        while end < far.1 {
            end = opened(Some(end), far, Some(DT)).1;
            seconds += DT;
        }
        assert_eq!(end, far.1);
        assert!((8.0..12.0).contains(&seconds), "{seconds}");
    }

    /// The title keeps the constant sky its menus are written over, whatever the sky was in the
    /// session; a session has the present one, from its first frame.
    #[test]
    fn the_title_keeps_the_constant_sky() {
        let mut app = App::new();
        app.init_resource::<ViewDistance>()
            .init_resource::<GrantedViewDistance>()
            .insert_resource(ClearColor(Color::BLACK))
            .insert_resource(State::new(AppState::Title))
            .add_plugins(plugin)
            .insert_resource(dusk());
        let camera = app.world_mut().spawn(DistanceFog::default()).id();
        let mut drawn = |state: AppState| {
            app.insert_resource(State::new(state));
            app.update();
            let fog = app.world().get::<DistanceFog>(camera).unwrap().color;
            assert_eq!(fog, app.world().resource::<ClearColor>().0);
            (app.world().resource::<DrawnSky>().0, fog)
        };
        let constant = (SkyNow::default(), SKY);
        assert_eq!(drawn(AppState::Title), constant);
        assert_eq!(drawn(AppState::Session), (dusk(), dusk().horizon));
        assert_eq!(drawn(AppState::Leaving), constant);
        assert_eq!(drawn(AppState::Title), constant);
    }

    /// An eye under a fluid's surface takes its fog and sees its colour all around, one above it
    /// the sky; the light stays the sky's in both. A cell under the same fluid is full to its top;
    /// leaving the fluid gives the sky back.
    #[test]
    fn an_eye_in_a_fluid_sees_its_fog() {
        let registry = crate::content::load_shipped_registry().expect("shipped content loads");
        let fluid = registry
            .type_of("mossholm_survival:water")
            .and_then(|block| registry.default_state(block))
            .expect("the pack's fluid");
        let look = FluidLook {
            translucent: true,
            fog_color: [10, 20, 30],
            fog_distance: 40,
            ..FluidLook::default()
        };
        let looks =
            game_voxel::appearance::BlockAppearances::default()
                .with_fluids(vec![Some(look); registry.len()]);
        let mut world = VoxelWorld::default();
        let origin = game_voxel::ChunkPos::new(0, 0, 0);
        world.insert_chunk(origin, game_voxel::ChunkStorage::default());
        for y in 3..5 {
            assert!(world.set_fluid(BlockPos::new(1, y, 1), fluid).is_some());
        }
        // Under a ceiling: alone, then beside an open surface.
        let ceiling = registry.id_of("mossholm_survival:stone").expect("a cube");
        for x in [5, 6, 8] {
            let fluid = world.set_fluid(BlockPos::new(x, 3, 1), fluid);
            assert!(fluid.is_some());
        }
        for x in [5, 8] {
            let cube = world.set_block(BlockPos::new(x, 4, 1), ceiling);
            assert!(cube.is_some());
        }
        let mut app = App::new();
        app.init_resource::<ViewDistance>()
            .init_resource::<GrantedViewDistance>()
            .insert_resource(ClearColor(SKY))
            .insert_resource(world)
            .insert_resource(Blocks(registry))
            .insert_resource(Appearances::new(looks))
            .add_plugins(plugin)
            .insert_resource(dusk());
        let camera = app.world_mut().spawn(DistanceFog::default()).id();
        let mut seen = |eye: Vec3| {
            app.world_mut()
                .entity_mut(camera)
                .insert(Transform::from_translation(eye));
            app.update();
            let fog = app.world().get::<DistanceFog>(camera).unwrap();
            assert_eq!(fog.color, app.world().resource::<ClearColor>().0);
            let FogFalloff::Linear { start, end } = fog.falloff else {
                panic!("not linear");
            };
            let drawn = app.world().resource::<DrawnSky>().0;
            assert_eq!(drawn.horizon, fog.color);
            assert_eq!(drawn.level, dusk().level);
            if fog.color != dusk().horizon {
                assert_eq!(drawn, dusk().all_around(fog.color));
            } else {
                assert_eq!(drawn, dusk());
            }
            (fog.color, start, end)
        };
        let inside = (Color::srgb_u8(10, 20, 30), 0.0, 40.0);
        let open = (dusk().horizon, 0.6 * 192.0, 192.0);
        assert_eq!(seen(Vec3::new(1.5, 4.5, 1.5)), inside);
        assert_eq!(seen(Vec3::new(1.5, 3.99, 1.5)), inside, "a full cell");
        assert_eq!(seen(Vec3::new(1.5, 4.9, 1.5)), open, "over the surface");
        assert_eq!(seen(Vec3::new(0.5, 4.5, 1.5)), open, "beside it");
        assert_eq!(seen(Vec3::new(8.5, 3.95, 1.5)), inside, "up to a ceiling");
        assert_eq!(seen(Vec3::new(5.5, 3.95, 1.5)), open, "an open surface");
        assert_eq!(seen(Vec3::new(1.5, -4.5, 1.5)), open, "a chunk not loaded");
        assert_eq!(seen(Vec3::new(f32::NAN, 4.5, 1.5)), open);
    }

    /// The camera's fog follows the request, then the server's answer.
    #[test]
    fn the_camera_fog_follows_the_effective_view_distance() {
        let mut app = App::new();
        app.init_resource::<ViewDistance>()
            .init_resource::<GrantedViewDistance>()
            .add_plugins(plugin);
        let camera = app.world_mut().spawn(DistanceFog::default()).id();
        let end = |app: &App| match app.world().get::<DistanceFog>(camera).unwrap().falloff {
            FogFalloff::Linear { end, .. } => end,
            _ => panic!("not linear"),
        };
        app.update();
        assert_eq!(end(&app), 6.0 * 32.0, "the default request, 8");
        *app.world_mut().resource_mut::<ViewDistance>() = ViewDistance::from_clamped(24);
        app.update();
        assert_eq!(
            end(&app),
            22.0 * 32.0,
            "the request until the server answers"
        );
        app.world_mut().resource_mut::<GrantedViewDistance>().0 = Some(12);
        app.update();
        assert_eq!(end(&app), 10.0 * 32.0, "the server's cap");
        app.insert_resource(GrantedFarView(Some(64)));
        app.update();
        assert_eq!(end(&app), 64.0 * 32.0, "the far view granted");
        app.insert_resource(GrantedFarView(None));
        app.update();
        assert_eq!(end(&app), 10.0 * 32.0, "no far view any more");
    }
}
