//! The characters' material (pipeline of
//! `reports/Optimized modular voxel characters.md`): Bevy's `StandardMaterial` as the glTF
//! loader imports it (base colour texture with its NEAREST sampler, alpha mode, culling),
//! extended with the shared shading's [`ShadingLook`] and lit by `character.wesl`
//! through `shade_lit`, like the terrain (ADR 0044).
//!
//! **One material per source material, never per player**: [`LitMaterials::lit_of`]
//! turns an imported `StandardMaterial` into its [`CharacterMaterial`] once and caches it in
//! [`CharacterMaterials`], so N players share the same few materials (the count follows the
//! part catalogue, not the players) and their draws batch. The skeleton's own meshes are
//! drawn by a material of their own (`skin_material`); what hangs from its bones, the items held and the
//! parts worn, goes through [`LitMaterials::light_model`]. Per-player
//! colour comes later through a `MeshTag` and a palette row, never through the material.
//!
//! The vertex stage is Bevy's (skinning included) but for the body seen from its own eyes
//! (`vertex.wesl`, `from_eyes`), shared with `skin_material`; no prepass and no shadow pass
//! (ADR 0044). Windowed app only (`CharacterPlugin`).

use std::collections::BTreeMap;

use bevy::{
    animation::{AnimatedBy, AnimationTargetId},
    asset::embedded_asset,
    ecs::system::SystemParam,
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
};

use crate::shading::frame_light::{FrameLightBuffer, frame_light_buffer};
use crate::shading::{ShadingLook, ShadingSettings};
use bevy::render::storage::ShaderBuffer;

/// `character.wesl`, embedded in the binary like the terrain shader (engine
/// code, not pack content).
const SHADER: &str = "embedded://game_client/character/character.wesl";
/// The vertex stage of both materials of the characters.
pub(super) const VERTEX: &str = "embedded://game_client/character/vertex.wesl";

pub type CharacterMaterial = ExtendedMaterial<StandardMaterial, CharacterExtension>;

/// The extension's only binding is the shared [`ShadingLook`], at
/// `shading::lighting::SHADING_LOOK_BINDING` like the terrain's. Not `#[bindless]`
/// (as the terrain's): there are only a few character materials, one per source material.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct CharacterExtension {
    /// Written by `shading::lighting::sync_materials` when the settings change.
    #[uniform(110)]
    pub shading: ShadingLook,
    /// What the whole frame shares (the held light, the sky's), as the terrain's material has it.
    #[storage(111, read_only)]
    pub frame_light: Handle<ShaderBuffer>,
}

impl MaterialExtension for CharacterExtension {
    fn vertex_shader() -> ShaderRef {
        VERTEX.into()
    }

    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }

    /// No depth or normal prepass (ADR 0044: no outline, no effect reads them).
    fn enable_prepass() -> bool {
        false
    }

    /// No shadow pass (ADR 0044: the base game casts no shadow).
    fn enable_shadows() -> bool {
        false
    }
}

/// A source material and the character material built from it.
#[derive(Debug)]
struct SharedMaterial {
    /// Held so the source's id is never reused while the cache is keyed by it.
    #[expect(dead_code, reason = "held only to keep the source material's id alive")]
    source: Handle<StandardMaterial>,
    material: Handle<CharacterMaterial>,
}

/// What a pack's model may bring besides its shapes: a camera in it would draw to the window, and
/// be taken for the player's.
pub(super) type NotShapes = (Camera3d, Camera, PointLight, SpotLight, DirectionalLight);
/// What the loader leaves on a model with clips: Bevy would visit every node of it, every frame, for
/// clips it does not play.
pub(super) type LoaderPlayer = (AnimationPlayer, AnimationTargetId, AnimatedBy);

/// Every [`CharacterMaterial`], by the `StandardMaterial` it was built from: one entry per distinct
/// source material (the models of the packs, and the items drawn, which go with the session:
/// [`LitMaterials::forget`]), whatever the number of players.
#[derive(Resource, Default, Debug)]
pub struct CharacterMaterials(BTreeMap<AssetId<StandardMaterial>, SharedMaterial>);

impl CharacterMaterials {
    /// The character materials, one per source material.
    pub fn materials(&self) -> impl Iterator<Item = &Handle<CharacterMaterial>> {
        self.0.values().map(|shared| &shared.material)
    }
}

/// Turns imported `StandardMaterial`s into the shared [`CharacterMaterial`]s.
#[derive(SystemParam)]
pub(super) struct LitMaterials<'w> {
    cache: ResMut<'w, CharacterMaterials>,
    sources: ResMut<'w, Assets<StandardMaterial>>,
    materials: ResMut<'w, Assets<CharacterMaterial>>,
    settings: Res<'w, ShadingSettings>,
    frame_light: Option<Res<'w, FrameLightBuffer>>,
}

/// The nodes and the imported materials of the models spawned.
#[derive(SystemParam)]
pub(super) struct Spawned<'w, 's> {
    pub children: Query<'w, 's, &'static Children>,
    imported: Query<'w, 's, &'static MeshMaterial3d<StandardMaterial>>,
}

impl LitMaterials<'_> {
    /// The model just spawned under `model`, an item or a part of a character: its meshes are lit as the
    /// character's, and what its editor left beside them goes. Gives the materials it came with, for
    /// [`Self::forget`].
    pub(super) fn light_model(
        &mut self,
        commands: &mut Commands<'_, '_>,
        spawned: &Spawned<'_, '_>,
        model: Entity,
    ) -> Vec<AssetId<StandardMaterial>> {
        self.light_model_as(commands, spawned, model, |source, _| source.clone())
    }

    /// The same, but for each material it came with, the one `painted` gives in its place is lit.
    pub(super) fn light_model_as(
        &mut self,
        commands: &mut Commands<'_, '_>,
        spawned: &Spawned<'_, '_>,
        model: Entity,
        mut painted: impl FnMut(
            &Handle<StandardMaterial>,
            &mut Assets<StandardMaterial>,
        ) -> Handle<StandardMaterial>,
    ) -> Vec<AssetId<StandardMaterial>> {
        let mut sources = Vec::new();
        for node in spawned.children.iter_descendants(model) {
            commands
                .entity(node)
                .try_remove::<NotShapes>()
                .try_remove::<LoaderPlayer>();
            if let Ok(source) = spawned.imported.get(node) {
                let source = painted(&source.0, &mut self.sources);
                sources.push(source.id());
                let lit = self.lit_of(&source);
                commands
                    .entity(node)
                    .remove::<MeshMaterial3d<StandardMaterial>>()
                    .insert(MeshMaterial3d(lit));
            }
        }
        sources
    }

    /// The character material of values made here, and its source, for [`Self::forget`].
    pub(super) fn lit(
        &mut self,
        base: StandardMaterial,
    ) -> (AssetId<StandardMaterial>, Handle<CharacterMaterial>) {
        let source = self.sources.add(base);
        (source.id(), self.lit_of(&source))
    }

    /// The material built from `source` is drawn no more.
    pub(super) fn forget(&mut self, source: AssetId<StandardMaterial>) {
        self.cache.0.remove(&source);
    }

    /// The character material of `source`, built on its first use: a copy of the source's
    /// values (its texture handles included, so the image and its sampler are shared, not
    /// copied) with the current [`ShadingLook`]. A source not loaded (never expected: the glbs
    /// are loaded with their dependencies first) gets `StandardMaterial::default()`'s values,
    /// with a warning, cached like any other so it stays one material.
    pub(super) fn lit_of(
        &mut self,
        source: &Handle<StandardMaterial>,
    ) -> Handle<CharacterMaterial> {
        let look = ShadingLook::new(&self.settings);
        let frame_light = frame_light_buffer(self.frame_light.as_deref());
        let Self {
            cache,
            sources,
            materials,
            ..
        } = self;
        let shared = cache.0.entry(source.id()).or_insert_with(|| {
            let base = sources.get(source).cloned().unwrap_or_else(|| {
                warn!(
                    "character material {:?} is not loaded: drawn with the default material",
                    source.id()
                );
                StandardMaterial::default()
            });
            SharedMaterial {
                source: source.clone(),
                material: materials.add(CharacterMaterial {
                    base,
                    extension: CharacterExtension {
                        shading: look,
                        frame_light,
                    },
                }),
            }
        });
        shared.material.clone()
    }
}

pub(super) fn plugin(app: &mut App) {
    embedded_asset!(app, "character.wesl");
    embedded_asset!(app, "vertex.wesl");
    app.add_plugins(MaterialPlugin::<CharacterMaterial>::default())
        .init_resource::<CharacterMaterials>();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A look other than the default, as a runtime change of [`ShadingSettings`] makes.
    fn changed_look() -> ShadingSettings {
        ShadingSettings {
            top: 0.9,
            darkness: 0.2,
            ..ShadingSettings::default()
        }
    }

    const SOURCE: &str = include_str!("character.wesl");

    fn world() -> World {
        let mut world = World::new();
        world.init_resource::<Assets<StandardMaterial>>();
        world.init_resource::<Assets<CharacterMaterial>>();
        world.init_resource::<CharacterMaterials>();
        world.init_resource::<ShadingSettings>();
        world
    }

    fn lit_of(
        In(source): In<Handle<StandardMaterial>>,
        mut lit: LitMaterials<'_>,
    ) -> Handle<CharacterMaterial> {
        lit.lit_of(&source)
    }

    /// One character material per source material, whatever the number of uses (players),
    /// built from the source's values with the current look.
    #[test]
    fn one_material_per_source_material() {
        let mut world = world();
        world.insert_resource(changed_look());
        let texture = Handle::<Image>::default();
        let (skin, cloth) = {
            let mut sources = world.resource_mut::<Assets<StandardMaterial>>();
            let skin = sources.add(StandardMaterial {
                base_color_texture: Some(texture.clone()),
                alpha_mode: AlphaMode::Mask(0.5),
                ..default()
            });
            let cloth = sources.add(StandardMaterial::default());
            (skin, cloth)
        };
        let mut run = |source: &Handle<StandardMaterial>| {
            world
                .run_system_cached_with(lit_of, source.clone())
                .unwrap()
        };
        let first = run(&skin);
        let second = run(&skin);
        let other = run(&cloth);
        assert_eq!(first, second, "a second player shares the material");
        assert_ne!(first, other);
        assert_eq!(
            world.resource::<CharacterMaterials>().materials().count(),
            2
        );
        assert_eq!(world.resource::<Assets<CharacterMaterial>>().len(), 2);

        let materials = world.resource::<Assets<CharacterMaterial>>();
        let material = materials.get(&first).unwrap();
        assert_eq!(material.base.base_color_texture, Some(texture));
        assert_eq!(material.base.alpha_mode, AlphaMode::Mask(0.5));
        assert_eq!(
            material.extension.shading,
            ShadingLook::new(&changed_look())
        );
    }

    /// A change of the look reaches every character material through the shared sync system.
    #[test]
    fn the_shading_sync_writes_the_character_materials() {
        let mut world = world();
        let source = world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        let material = world.run_system_cached_with(lit_of, source).unwrap();
        let look = |world: &World| {
            world
                .resource::<Assets<CharacterMaterial>>()
                .get(&material)
                .unwrap()
                .extension
                .shading
        };
        assert_eq!(look(&world), ShadingLook::new(&ShadingSettings::default()));

        world.insert_resource(changed_look());
        world
            .run_system_cached(crate::shading::lighting::sync_materials)
            .unwrap();
        assert_eq!(look(&world), ShadingLook::new(&changed_look()));
    }

    /// A source missing from the assets still yields one shared material.
    #[test]
    fn a_missing_source_is_still_one_material() {
        let mut world = world();
        let missing = Handle::<StandardMaterial>::default();
        let first = world
            .run_system_cached_with(lit_of, missing.clone())
            .unwrap();
        let second = world.run_system_cached_with(lit_of, missing).unwrap();
        assert_eq!(first, second);
        assert_eq!(world.resource::<Assets<CharacterMaterial>>().len(), 1);
    }

    /// The fragment keeps `StandardMaterial`'s alpha cutout and unlit flag, adds no voxel AO,
    /// and is lit by its mesh tag's terrain light (the shared look's binding and import are
    /// checked in `shading::lighting`).
    #[test]
    fn shader_keeps_the_standard_material_behaviour() {
        for part in [
            "pbr_input_from_standard_material(in, is_front)",
            "alpha_discard(",
            "STANDARD_MATERIAL_FLAGS_UNLIT_BIT",
            "shade_lit(pbr_input, NO_OCCLUSION, light, shading_look, frame_light)",
            "let tag = get_tag(in.instance_index);",
            "tag_light(tag)",
            "frame.tints[(tag >> 16u) & 31u]",
            "const NO_OCCLUSION: f32 = 1.0;",
            "with_fog(pbr_input, out.color, frame_light)",
        ] {
            assert!(SOURCE.contains(part), "character.wesl lost `{part}`");
        }
        assert!(!SOURCE.contains("PREPASS_PIPELINE"));
        assert_eq!(
            SHADER.strip_prefix("embedded://game_client/"),
            Some("character/character.wesl")
        );
    }

    /// The extension overrides the forward pass only, with the vertex stage the players' skin has; no
    /// prepass and no shadow pass run (ADR 0044).
    #[test]
    fn only_the_forward_pass_is_replaced() {
        for shader in [
            CharacterExtension::fragment_shader(),
            CharacterExtension::vertex_shader(),
            super::super::skin_material::SkinExtension::vertex_shader(),
        ] {
            assert!(matches!(shader, ShaderRef::Path(_)));
        }
        assert_eq!(
            VERTEX.strip_prefix("embedded://game_client/"),
            Some("character/vertex.wesl")
        );
        for shader in [
            CharacterExtension::prepass_vertex_shader(),
            CharacterExtension::prepass_fragment_shader(),
        ] {
            assert!(matches!(shader, ShaderRef::Default));
        }
        assert!(!CharacterExtension::enable_prepass());
        assert!(!CharacterExtension::enable_shadows());
    }
}
