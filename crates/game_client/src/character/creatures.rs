//! The creatures near the player, drawn ([`crate::creatures`], ADR 0096): each by the model its look names
//! (`assets/creatures/`), lit as characters are, playing the clips of that model as its body moves
//! ([`super::animation::CreatureAnimator`]). One without a look, or whose model does not load, is a box of its
//! body's size.
//!
//! Those of a kind are not all alike: each has one of the coats of its look, and its size, by a number the server
//! gives it once. What is heard of them, and what they raise as they move, is in [`gives`]; what a harm shows on
//! them, in [`struck`]. The critters ([`crate::critters`]) are drawn by the same looks, in [`critters`].
//!
//! An entity for each creature drawn, the nearest first ([`CreatureSettings`]), its model under it. A model is
//! loaded when a creature of its kind is first near, once for them all, and kept until the packs' files or the
//! world's change.

mod clings;
mod coats;
mod critters;
pub(super) mod gives;
pub(super) mod struck;
mod swarm;

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use bevy::gltf::{Gltf, GltfNode};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, futures::check_ready};
use bevy::world_serialization::WorldInstanceReady;
use game_protocol::{ActName, CreatureId, CreatureName};
use game_sim::{Bodies, BodyState, PlayerState, SimPos};

use self::clings::Hold;
use self::coats::{Coated, Paint, Wears, read_skin};
use self::gives::Gives;
use self::swarm::{Member, fly_about};
use super::PosesCharacters;
use super::animation::{
    CreatureAnimator, CreatureClips, CreatureMoves, Faces, Models, OneOfAKind, UnreadClips,
    animate_creatures, facing_yaw, follow_bodies,
};
use super::assets::never_loads;
use super::held::HoldsItems;
use super::light::{CreatureInWorld, tag_again};
use super::material::{CharacterMaterial, LitMaterials, Spawned};
use super::parts::bones_under;
use crate::coords::sub_block_to_vec3;
use crate::creatures::looks::Looks;
use crate::creatures::{Creature, CreatureSettings, Creatures, LooksAt};
use crate::terrain::places::WorkPlaces;
use crate::units::to_blocks_f32;

/// The most creatures whose entities are made in a frame: many may come at once.
const IN_A_FRAME: usize = 8;
/// The frames none is drawn after the files changed: until the asset server let go of what was drawn, it
/// would give it again rather than read its file.
const EMPTIED_FRAMES: u8 = 2;
/// The speed across under which a body leans less than it rises, in units per tick: half a block a second.
const LEVEL_UNDER: f32 = 68.0;
/// How far a body has to be from the way it goes for its head to go first, in radians: a few degrees.
const LEADS_FROM: f32 = 0.05;
/// The colour of the box that stands for one without a model.
const BOX: Color = Color::srgb(0.62, 0.55, 0.5);

/// What a kind of creature is drawn from.
#[derive(Debug)]
enum Kit {
    Loading(Loading),
    Reading(Reading),
    /// Its scene, what it plays, if it moves, and its coats.
    Model(Handle<WorldAsset>, Option<Arc<CreatureClips>>, Arc<[Paint]>),
    Box(Handle<Mesh>, Handle<CharacterMaterial>),
}

/// The files of a kit, as they are read.
#[derive(Clone, Debug)]
struct Loading {
    model: Handle<Gltf>,
    /// The models that only give it clips, by their paths.
    clips: Vec<(String, Handle<Gltf>)>,
    /// The pictures of its coats, in their order.
    skins: Vec<Option<Handle<Image>>>,
}

/// A kit whose clips are sampled behind the frame: 10 to 20 ms for a kind with many.
#[derive(Debug)]
struct Reading {
    scene: Handle<WorldAsset>,
    coats: Arc<[Paint]>,
    /// The clips, and what is wrong with some. Dropped with the kit, it is given up.
    clips: Task<(CreatureClips, Vec<String>)>,
}

impl Kit {
    /// Whether nothing can be drawn from it yet.
    fn is_awaited(&self) -> bool {
        matches!(self, Self::Loading(..) | Self::Reading(..))
    }
}

/// One creature as it was last drawn.
#[derive(Debug)]
struct Shown {
    root: Entity,
    kind: CreatureName,
    /// What was seen of it besides what it does.
    shows: Option<ActName>,
    /// The look it is drawn by.
    look: CreatureName,
    /// Where it is turned to, in radians.
    yaw: f32,
    /// How far its body leans up, in radians.
    lean: f32,
    /// How it holds on to a block.
    hold: Hold,
}

/// The creatures drawn, and the kits of their kinds.
#[derive(Resource, Default, Debug)]
pub(super) struct ShownCreatures {
    all: HashMap<CreatureId, Shown>,
    kits: HashMap<CreatureName, Kit>,
    /// The materials they came with, once spawned.
    imported: HashSet<AssetId<StandardMaterial>>,
    /// The same in the coats they are drawn in.
    coated: Coated,
    /// The entity of each critter, by its number.
    critters: HashMap<u32, Entity>,
    /// See [`EMPTIED_FRAMES`].
    emptied: u8,
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ShownCreatures>()
        .init_resource::<crate::critters::Critters>()
        .add_systems(
            Update,
            (
            forget_kits,
            critters::draw,
            draw,
            fly_about,
            animate_creatures,
        )
            .chain()
            .in_set(PosesCharacters)
            .in_set(crate::schedule::ClientSet::Scene)
            .after(crate::creatures::follow)
            // Never the same entities, which their queries cannot say.
            .after(follow_bodies)
            .before(HoldsItems)
            // They are drawn where they were a frame ago, which nobody sees.
            .before(crate::critters::live)
            .before(crate::shading::lighting::WritesLook),
        );
}

/// The looks are of other files: each is loaded again when one of its kind is near.
fn forget_kits(
    looks: Res<'_, Looks>,
    mut shown: ResMut<'_, ShownCreatures>,
    mut materials: LitMaterials<'_>,
    mut commands: Commands<'_, '_>,
) {
    if !looks.is_changed() {
        return;
    }
    let shown = &mut *shown;
    for (_, gone) in shown.all.drain() {
        commands.entity(gone.root).try_despawn();
    }
    for (_, gone) in shown.critters.drain() {
        commands.entity(gone).try_despawn();
    }
    shown.kits.clear();
    shown.coated.clear();
    for source in shown.imported.drain() {
        materials.forget(source);
    }
    shown.emptied = EMPTIED_FRAMES;
}

/// What the kits are built from.
#[derive(bevy::ecs::system::SystemParam)]
struct Workshop<'w> {
    looks: Res<'w, Looks>,
    bodies: Res<'w, Bodies>,
    server: Option<Res<'w, AssetServer>>,
    gltfs: Option<Res<'w, Assets<Gltf>>>,
    nodes: Option<Res<'w, Assets<GltfNode>>>,
    animations: Option<Res<'w, Assets<AnimationClip>>>,
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: LitMaterials<'w>,
    places: Option<Res<'w, WorkPlaces>>,
}

impl Workshop<'_> {
    /// The name of the look `creature` is drawn by.
    fn look_of(&self, creature: &Creature) -> CreatureName {
        CreatureName::new(self.looks.name_of(creature)).unwrap_or_else(|| creature.kind.clone())
    }

    /// The kit of `kind`, whose body is `held`, as far as it is ready.
    fn kit<'k>(
        &mut self,
        (kind, held): (&CreatureName, BodyState),
        kits: &'k mut HashMap<CreatureName, Kit>,
        imported: &mut HashSet<AssetId<StandardMaterial>>,
    ) -> &'k Kit {
        let kit = kits
            .entry(kind.clone())
            .or_insert_with(|| self.start((kind, held), imported));
        if let Kit::Loading(loading) = kit
            && let Some(loaded) = self.loaded((kind, held), loading, imported)
        {
            *kit = loaded;
        }
        if let Kit::Reading(reading) = kit
            && let Some((clips, problems)) = check_ready(&mut reading.clips)
        {
            for problem in problems {
                warn!("the creature `{}`: {problem}", kind.as_str());
            }
            let (scene, coats) = (reading.scene.clone(), Arc::clone(&reading.coats));
            *kit = Kit::Model(scene, Some(Arc::new(clips)), coats);
        }
        kit
    }

    /// Starts on the kit of `kind`, whose body is `held`. `imported`: the materials to forget with the kits.
    fn start(
        &mut self,
        (kind, held): (&CreatureName, BodyState),
        imported: &mut HashSet<AssetId<StandardMaterial>>,
    ) -> Kit {
        let look = self.looks.0.get(kind.as_str());
        if let (Some(look), Some(server)) = (look, &self.server) {
            let skin = |skin: &String| read_skin(server, skin.clone());
            let clips = (look.clip_models().into_iter())
                .map(|path| (path.to_owned(), server.load(path.to_owned())));
            return Kit::Loading(Loading {
                model: server.load(look.model.clone()),
                clips: clips.collect(),
                skins: (look.coats.iter())
                    .map(|coat| coat.skin.as_ref().map(skin))
                    .collect(),
            });
        }
        debug!("the creature `{}` has no look", kind.as_str());
        self.boxed(held, imported)
    }

    /// The box of the body `held`.
    fn boxed(&mut self, held: BodyState, imported: &mut HashSet<AssetId<StandardMaterial>>) -> Kit {
        let body = self.bodies.motion(Some(&held));
        let (width, height) = (
            2.0 * to_blocks_f32(body.half_width),
            to_blocks_f32(body.height),
        );
        let mesh =
            Mesh::from(Cuboid::new(width, height, width)).translated_by(Vec3::Y * (height / 2.0));
        let (source, material) = self.materials.lit(StandardMaterial::from(BOX));
        imported.insert(source);
        Kit::Box(self.meshes.add(mesh), material)
    }

    /// What became of the kit of `kind`, whose body is `held`, once its files are read; `None` while they are.
    fn loaded(
        &mut self,
        (kind, held): (&CreatureName, BodyState),
        loading: &Loading,
        imported: &mut HashSet<AssetId<StandardMaterial>>,
    ) -> Option<Kit> {
        let Loading {
            model: gltf,
            clips,
            skins,
        } = loading;
        let name = kind.as_str();
        let server = self.server.as_ref()?;
        if let Some(problem) = never_loads(server, gltf) {
            error!("the creature `{name}` is drawn as a box: {problem}");
            return Some(self.boxed(held, imported));
        }
        let there = |skin: &Handle<Image>| {
            server.is_loaded_with_dependencies(skin) || never_loads(server, skin).is_some()
        };
        let read = |(_, model): &(String, Handle<Gltf>)| {
            server.is_loaded_with_dependencies(model) || never_loads(server, model).is_some()
        };
        if !server.is_loaded_with_dependencies(gltf)
            || !clips.iter().all(read)
            || !skins.iter().flatten().all(there)
        {
            return None;
        }
        for (path, model) in clips {
            if let Some(problem) = never_loads(server, model) {
                error!("the creature `{name}` has not the clips of `{path}`: {problem}");
            }
        }
        let coats = self
            .looks
            .0
            .get(name)
            .map(|look| look.coats.as_slice())
            .unwrap_or_default();
        let coats = (coats.iter().zip(skins))
            .map(|(coat, skin)| {
                let problem = skin.as_ref().and_then(|skin| never_loads(server, skin));
                if let Some(problem) = &problem {
                    error!("the creature `{name}` has not the picture of a coat: {problem}");
                }
                Paint::new(coat, skin.clone().filter(|_| problem.is_none()))
            })
            .collect();
        let model = self.gltfs.as_ref()?.get(gltf)?;
        let scene = (model.default_scene.clone()).or_else(|| model.scenes.first().cloned());
        let Some(scene) = scene else {
            error!("the creature `{name}` is drawn as a box: its model has no scene");
            return Some(self.boxed(held, imported));
        };
        Some(match self.clips(name, model, clips) {
            Some(clips) => Kit::Reading(Reading {
                scene,
                coats,
                clips,
            }),
            None => Kit::Model(scene, None, coats),
        })
    }

    /// What the creature `name` plays, of its own `model` and of those that only give it clips, which are `others`, as it is
    /// read behind the frame; `None` if nothing of it moves.
    fn clips(
        &self,
        name: &str,
        model: &Gltf,
        others: &[(String, Handle<Gltf>)],
    ) -> Option<Task<(CreatureClips, Vec<String>)>> {
        let look = self.looks.0.get(name)?;
        if look.plays.is_empty()
            && look.acts.is_empty()
            && look.fidgets.is_empty()
            && look.head.is_none()
        {
            return None;
        }
        let gltfs = self.gltfs.as_ref()?;
        // One that did not load is not there: the clips it would give are told, and left out.
        let others = (others.iter())
            .filter_map(|(path, other)| Some((path.clone(), gltfs.get(other)?)))
            .collect();
        let models = Models {
            body: model,
            others: &others,
            nodes: self.nodes.as_ref()?,
            animations: self.animations.as_ref()?,
        };
        let (clips, problems) = UnreadClips::find(models, look);
        for problem in problems {
            warn!("the creature `{name}`: {problem}");
        }
        let clips = clips?;
        let places = self.places.as_deref().cloned().unwrap_or_default();
        Some(AsyncComputeTaskPool::get().spawn(async move {
            // Once a kind: counted, never waiting for a turn.
            let _place = places.0.take();
            clips.read()
        }))
    }
}

/// Draws the nearest creatures: makes and removes their entities, places and turns them.
fn draw(
    (time, settings, creatures): (Res<'_, Time>, Res<'_, CreatureSettings>, Res<'_, Creatures>),
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut shown: ResMut<'_, ShownCreatures>,
    mut workshop: Workshop<'_>,
    players: Query<'_, '_, (&SimPos, Option<&BodyState>)>,
    mut places: Query<'_, '_, (&mut Transform, &mut CreatureMoves), With<CreatureInWorld>>,
    mut commands: Commands<'_, '_>,
) {
    let ShownCreatures {
        all,
        kits,
        imported,
        emptied,
        ..
    } = &mut *shown;
    if *emptied > 0 {
        *emptied -= 1;
        return;
    }
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let mut wanted: Vec<_> = creatures
        .drawn()
        .map(|(id, creature, feet)| (feet.distance_squared(eye), id, creature, feet))
        .filter(|(far, ..)| *far <= settings.distance * settings.distance)
        .collect();
    if wanted.len() > settings.most {
        wanted.select_nth_unstable_by(settings.most, |one, other| one.0.total_cmp(&other.0));
        wanted.truncate(settings.most);
    }

    let eyes_of = |looked: LooksAt, bodies: &Bodies| {
        let (feet, body) = match looked {
            LooksAt::Player(player) => {
                let (feet, body) = players.get(player).ok()?;
                (feet.0, body.copied())
            }
            LooksAt::Creature(id) => {
                let creature = creatures.get(id)?;
                (creature.state.pos, Some(creature.held()))
            }
        };
        let up = to_blocks_f32(bodies.of(body.as_ref()).eyes);
        Some(sub_block_to_vec3(feet) + Vec3::Y * up)
    };

    let turned = 1.0 - (-settings.turn_rate * time.delta_secs()).exp();
    let mut still: HashMap<CreatureId, Shown> = HashMap::with_capacity(wanted.len());
    let mut made = 0;
    for (_, id, creature, feet) in wanted {
        let heads = f32::from(creature.input.yaw) / 65_536.0 * TAU;
        let eyes = to_blocks_f32(workshop.bodies.of(Some(&creature.held())).eyes);
        // Along a side, or upside down, its neck would turn the wrong way.
        let looks_at = (creature.looks_at)
            .filter(|_| !creature.state.movement.clinging())
            .and_then(|looked| eyes_of(looked, &workshop.bodies))
            .map(|at| at - (feet + Vec3::Y * eyes));
        // How it is drawn, its body turned to `yaw`. It holds nothing of the workshop, which makes kits meanwhile.
        let moves = |yaw: f32| CreatureMoves {
            state: creature.state,
            body: creature.held(),
            act: creature.act.clone(),
            faces: looks_at
                .and_then(|way| faces(way, yaw))
                .or_else(|| leads(&creature.state, heads - yaw)),
        };
        if let Some(mut before) = all.remove(&id) {
            // Drawn as it was while its other look is not read yet, or has no turn in this frame.
            let stays = before.kind == creature.kind
                && (before.shows == creature.shows || {
                    let look = workshop.look_of(creature);
                    if look == before.look {
                        before.shows.clone_from(&creature.shows);
                    }
                    look == before.look
                        || made == IN_A_FRAME
                        || (workshop.kit((&look, creature.held()), kits, imported)).is_awaited()
                });
            if stays {
                before.yaw = turn(before.yaw, heads, turned);
                let most =
                    (workshop.looks.0.get(before.look.as_str())).map_or(0.0, |look| look.leans);
                before.lean += (leans(&creature.state, most) - before.lean) * turned;
                let body = workshop.bodies.of(Some(&creature.held()));
                (before.hold).go_on(&creature.state, &body, creature.input.yaw, turned);
                // Not there yet in the frame after it is made.
                if let Ok((mut place, mut moved)) = places.get_mut(before.root) {
                    let middle = Vec3::Y * (to_blocks_f32(body.height) / 2.0);
                    let stands = leaning(feet, middle, (before.yaw, before.lean));
                    *place = before.hold.over(feet, stands);
                    *moved = moves(before.yaw);
                }
                still.insert(id, before);
                continue;
            }
            commands.entity(before.root).try_despawn();
        }
        if made == IN_A_FRAME {
            continue;
        }
        let moves = moves(heads);
        let look_name = workshop.look_of(creature);
        let kit = workshop.kit((&look_name, creature.held()), kits, imported);
        if kit.is_awaited() {
            continue;
        }
        made += 1;
        let as_it = moves.clone();
        let look = workshop.looks.0.get(look_name.as_str());
        let size = look.map_or(1.0, |look| look.size(creature.own));
        let coat = look.and_then(|look| look.coat(creature.own));
        let root = commands
            .spawn((
                Transform::from_translation(feet).with_rotation(Quat::from_rotation_y(heads)),
                Visibility::default(),
                CreatureInWorld { eyes },
                moves,
                Gives::new(look_name.clone(), size),
            ))
            .id();
        let one = OneOfAKind {
            own: creature.own,
            size,
        };
        dress(&mut commands, (root, root), kit, (&look_name, coat, one));
        // None beside a box: it stands for them all.
        if let (Some(swarm), Kit::Model(..)) = (look.and_then(|look| look.swarm), kit) {
            for number in 0..swarm.count_of(creature.own) {
                let member = Member {
                    seed: u32::from(creature.own) << 8 | u32::from(number),
                    within: swarm.within,
                };
                let bundle = (member, Transform::default(), Visibility::default());
                let beside = commands.spawn((bundle, as_it.clone(), ChildOf(root))).id();
                let own = creature.own.wrapping_add(number).wrapping_add(1);
                let like = (&look_name, coat, OneOfAKind { own, ..one });
                dress(&mut commands, (beside, root), kit, like);
            }
        }
        let now = Shown {
            root,
            kind: creature.kind.clone(),
            shows: creature.shows.clone(),
            look: look_name,
            yaw: heads,
            lean: 0.0,
            hold: Hold::default(),
        };
        still.insert(id, now);
    }
    for (_, gone) in std::mem::replace(all, still) {
        commands.entity(gone.root).try_despawn();
    }
}

/// How far a body leans up that moves as `state` says, `most` degrees at most, in radians: off the ground, as much as it rises.
fn leans(state: &PlayerState, most: f32) -> f32 {
    let vel = state.vel;
    if most <= 0.0 || state.movement.on_ground || state.movement.clinging() {
        return 0.0;
    }
    let across = (vel.x as f32).hypot(vel.z as f32);
    // One that goes straight up or down leans little: it is not on its way anywhere.
    let along = across.max(LEVEL_UNDER);
    let most = most.to_radians();
    (vel.y as f32).atan2(along).clamp(-most, most)
}

/// A body whose feet are at `feet`, turned to `yaw` and leaning up by `lean` around its `middle`.
fn leaning(feet: Vec3, middle: Vec3, (yaw, lean): (f32, f32)) -> Transform {
    let rotation = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(lean);
    Transform::from_translation(feet + middle - rotation * middle).with_rotation(rotation)
}

/// Where a head looks to see what is `way` from its eyes, on a body turned to `yaw`; `None` right above it.
fn faces(way: Vec3, yaw: f32) -> Option<Faces> {
    let flat = Vec2::new(way.x, way.z).length();
    (flat > 1e-3).then(|| Faces {
        yaw: (facing_yaw(way.x, way.z) - yaw + PI).rem_euclid(TAU) - PI,
        pitch: way.y.atan2(flat),
    })
}

/// Where the head of one that goes as `state` says looks by itself, its body still `turns` radians from the way it goes: there
/// first, and its body comes after. `None` once it is nearly there, for one that stands and for one off the ground.
fn leads(state: &PlayerState, turns: f32) -> Option<Faces> {
    let walks = state.movement.on_ground && !state.movement.clinging();
    if !walks || (state.vel.x, state.vel.z) == (0, 0) {
        return None;
    }
    let yaw = (turns + PI).rem_euclid(TAU) - PI;
    (yaw.abs() > LEADS_FROM).then_some(Faces { yaw, pitch: 0.0 })
}

/// From `yaw` the short way to `to`, `share` of it.
fn turn(yaw: f32, to: f32, share: f32) -> f32 {
    let way = (to - yaw + PI).rem_euclid(TAU) - PI;
    (yaw + way * share).rem_euclid(TAU)
}

/// Puts under `under` what `kit` draws of `one` creature of `kind`, in its coat; `root` is the creature's own
/// entity, which `under` is, or is beside.
fn dress(
    commands: &mut Commands<'_, '_>,
    (under, root): (Entity, Entity),
    kit: &Kit,
    (kind, coat, one): (&CreatureName, Option<usize>, OneOfAKind),
) {
    match kit {
        Kit::Loading(..) | Kit::Reading(..) => {}
        Kit::Box(mesh, material) => {
            commands.spawn((
                Transform::default(),
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.clone()),
                ChildOf(under),
            ));
        }
        Kit::Model(scene, clips, coats) => {
            let clips = clips.clone();
            let wears = coat.and_then(|at| {
                let paint = coats.get(at).filter(|paint| paint.changes())?.clone();
                Some(Wears {
                    kind: kind.clone(),
                    at,
                    paint,
                })
            });
            commands
                .spawn((
                    Transform::from_scale(Vec3::splat(one.size)),
                    Visibility::default(),
                    WorldAssetRoot(scene.clone()),
                    ChildOf(under),
                ))
                .observe(
                    move |ready: On<'_, '_, WorldInstanceReady>, mut commands: Commands<'_, '_>| {
                        let clips = clips.clone().map(|clips| (clips, one));
                        let given = (ready.entity, (under, root), clips, wears.clone());
                        commands.run_system_cached_with(assemble, given);
                    },
                );
        }
    }
}

type Assembled = (
    Entity,
    (Entity, Entity),
    Option<(Arc<CreatureClips>, OneOfAKind)>,
    Option<Wears>,
);

/// The model just spawned under `model` is lit as characters are, in its coat, and moves as `moved` says, which is the
/// creature `root` or one drawn beside it.
fn assemble(
    In((model, (moved, root), clips, wears)): In<Assembled>,
    spawned: Spawned<'_, '_>,
    children: Query<'_, '_, &Children>,
    names: Query<'_, '_, &Name>,
    mut shown: ResMut<'_, ShownCreatures>,
    mut materials: LitMaterials<'_>,
    mut commands: Commands<'_, '_>,
) {
    let ShownCreatures {
        imported, coated, ..
    } = &mut *shown;
    let sources =
        materials.light_model_as(&mut commands, &spawned, model, |source, all| match &wears {
            Some(wears) => coated.paint(wears, source, all),
            None => source.clone(),
        });
    imported.extend(sources);
    if let Some((clips, one)) = clips {
        let bones = bones_under(model, clips.bones(), (&children, &names), &mut commands);
        let animator = CreatureAnimator::new(clips, bones, one);
        commands.entity(moved).try_insert(animator);
    }
    tag_again(&mut commands, root);
}

#[cfg(test)]
mod tests;
