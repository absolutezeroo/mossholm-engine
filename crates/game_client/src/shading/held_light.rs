//! The local held light (ADR 0042; the owner's choice of 2026-12-20: purely visual,
//! the local player first): the block the block bar holds lights the terrain and the
//! characters around the player's eyes with its emission, one level less per block of
//! distance, in each channel, as a block light would. Nothing is computed per block nor
//! meshed again: the shaders read [`HeldLight`] from one small storage buffer
//! ([`HeldLightBuffer`], 32 bytes) that both materials bind at [`HELD_LIGHT_BINDING`], and
//! that is written in place when the light moves (same size: Bevy writes the GPU buffer it
//! has, the materials and their bind groups untouched, so no entity is specialized again).
//! It ignores walls (a light through a thin wall is the price of no light engine per frame);
//! remote players' held lights come with items (I3, I4).

use bevy::asset::AssetEventSystems;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use game_sim::{Blocks, Bodies, BodyState};
use game_voxel::light::{Emission, MAX_LIGHT_LEVEL};

use crate::player::control::{Hotbar, LocalPlayer, SelectedBlock};
use crate::units::to_blocks_f32;

/// The binding of the held light's buffer in the terrain and character materials (after
/// `ShadingLook`'s 110). The `#[storage(111)]` attributes cannot name it: tests check the
/// shaders against it.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "attributes take a literal; tests read it")
)]
pub const HELD_LIGHT_BINDING: u32 = 111;

/// `HeldLight` in `lighting.wesl`: `color`'s red, green and blue are the held block's levels
/// over 15 (0 to 1; all 0 when it emits nothing), `origin`'s xyz where it shines from (the
/// local player's eyes, world blocks). The `w`s are unused.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeldLight {
    pub color: Vec4,
    pub origin: Vec4,
}

impl HeldLight {
    /// The light of a block emitting `emission` held at `eyes`; none without either.
    #[must_use]
    pub fn of(emission: Option<Emission>, eyes: Option<Vec3>) -> Self {
        match (emission.filter(|emission| !emission.is_none()), eyes) {
            (Some(emission), Some(eyes)) => {
                let level = |channel: u8| f32::from(channel) / f32::from(MAX_LIGHT_LEVEL);
                let [red, green, blue] = emission.channels();
                Self {
                    color: Vec4::new(level(red), level(green), level(blue), 0.0),
                    origin: eyes.extend(0.0),
                }
            }
            _ => Self::default(),
        }
    }

    /// The buffer's contents.
    fn data(self) -> [[f32; 4]; 2] {
        [self.color.to_array(), self.origin.to_array()]
    }
}

/// The handle of the held light's buffer, made by [`plugin`] when the app renders (headless
/// apps have no `Assets<ShaderBuffer>`, and no material either).
#[derive(Resource, Clone, Debug)]
pub struct HeldLightBuffer(pub Handle<ShaderBuffer>);

/// The buffer's handle for a new material. Without the buffer (an app that renders always has
/// it), a default handle: the material then waits for an asset that never comes, logged.
#[must_use]
pub fn held_light_buffer(buffer: Option<&HeldLightBuffer>) -> Handle<ShaderBuffer> {
    buffer.map_or_else(
        || {
            error!("no held light buffer: the terrain and characters cannot be drawn");
            Handle::default()
        },
        |buffer| buffer.0.clone(),
    )
}

pub fn plugin(app: &mut App) {
    let handle = app
        .world_mut()
        .get_resource_mut::<Assets<ShaderBuffer>>()
        .map(|mut buffers| buffers.add(ShaderBuffer::from(HeldLight::default().data().to_vec())));
    if let Some(handle) = handle {
        app.insert_resource(HeldLightBuffer(handle));
    }
    // Where the player is this frame, and uploaded this frame: the renderer is told of a
    // changed buffer by the asset events.
    app.add_systems(
        PostUpdate,
        follow_held_light
            .after(TransformSystems::Propagate)
            .before(AssetEventSystems),
    );
}

/// Writes the held light into its buffer when it changed: the selected block's emission (in
/// the server's registry, while in game), at the local player's eyes.
pub fn follow_held_light(
    buffer: Option<Res<'_, HeldLightBuffer>>,
    buffers: Option<ResMut<'_, Assets<ShaderBuffer>>>,
    blocks: Option<Res<'_, Blocks>>,
    selected: Option<Res<'_, SelectedBlock>>,
    hotbar: Option<Res<'_, Hotbar>>,
    bodies: Res<'_, Bodies>,
    players: Query<'_, '_, (&GlobalTransform, Option<&BodyState>), With<LocalPlayer>>,
) {
    let (Some(buffer), Some(mut buffers)) = (buffer, buffers) else {
        return;
    };
    let emission = blocks.as_ref().and_then(|blocks| {
        let block = hotbar.as_ref()?.get(selected.as_ref()?.0).block?;
        Some(blocks.0.emission(block))
    });
    let eyes = players
        .single()
        .ok()
        .map(|(feet, body)| feet.translation() + Vec3::Y * to_blocks_f32(bodies.of(body).eyes));
    let data = HeldLight::of(emission, eyes).data();
    let unchanged = buffers
        .get(&buffer.0)
        .and_then(|held| held.cast_slice::<[f32; 4]>())
        .is_some_and(|held| held == data.as_slice());
    if unchanged {
        return;
    }
    if let Some(mut held) = buffers.get_mut(&buffer.0)
        && let Some(slots) = held.cast_slice_mut::<[f32; 4]>()
        && slots.len() == data.len()
    {
        slots.copy_from_slice(&data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::control::HotbarSlot;

    /// A lamp held lights at its levels over 15 from the eyes; nothing held, a block that
    /// emits nothing or no player gives no light.
    #[test]
    fn the_held_light_is_the_blocks_emission_at_the_eyes() {
        let amber = Emission::new(15, 12, 7);
        let eyes = Vec3::new(1.0, 2.0, 3.0);
        let light = HeldLight::of(amber, Some(eyes));
        assert_eq!(light.color, Vec4::new(1.0, 12.0 / 15.0, 7.0 / 15.0, 0.0));
        assert_eq!(light.origin, Vec4::new(1.0, 2.0, 3.0, 0.0));
        for none in [
            HeldLight::of(None, Some(eyes)),
            HeldLight::of(Some(Emission::NONE), Some(eyes)),
            HeldLight::of(amber, None),
        ] {
            assert_eq!(none, HeldLight::default());
        }
    }

    /// `HeldLight` in the shader is [`HeldLight::data`]'s layout: two `vec4<f32>`, colour then
    /// origin (32 bytes, a storage buffer's struct).
    #[test]
    fn the_shader_struct_is_the_buffers_layout() {
        assert_eq!(
            crate::shading::shader_struct_fields(include_str!("lighting.wesl"), "HeldLight"),
            ["color: vec4<f32>,", "origin: vec4<f32>,"]
        );
        assert_eq!(size_of_val(&HeldLight::default().data()), 32);
    }

    /// The buffer follows the selected lamp and the player's eyes, written in place: its
    /// size never changes (a new size would make Bevy build a new GPU buffer and the
    /// materials' bind groups again).
    #[test]
    fn the_buffer_follows_the_selected_lamp_in_place() {
        let registry = game_content::test_support::shipped_registry();
        let lamp = registry
            .id_of("mossholm_survival:amber_lamp[lit=true]")
            .unwrap();
        let emission = registry.emission(lamp);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Assets<ShaderBuffer>>()
            .insert_resource(crate::units::tall_body());
        plugin(&mut app);
        let handle = app.world().resource::<HeldLightBuffer>().0.clone();
        let held = |app: &App| -> (u64, Vec<[f32; 4]>) {
            let buffer = app
                .world()
                .resource::<Assets<ShaderBuffer>>()
                .get(&handle)
                .unwrap();
            (
                buffer.buffer_size(),
                buffer.cast_slice::<[f32; 4]>().unwrap().to_vec(),
            )
        };
        let feet = Vec3::new(4.0, 5.0, 6.0);
        let player = app
            .world_mut()
            .spawn((LocalPlayer, GlobalTransform::from_translation(feet)))
            .id();
        app.update();
        assert_eq!(held(&app), (32, vec![[0.0; 4]; 2]), "no block bar yet");

        let bar = vec![HotbarSlot {
            block: Some(lamp),
            item: None,
        }];
        app.insert_resource(Blocks(registry))
            .insert_resource(Hotbar {
                slots: bar,
                paid: false,
            })
            .insert_resource(SelectedBlock(0));
        app.update();
        let expected = HeldLight::of(Some(emission), Some(feet + Vec3::Y * 2.75));
        assert_ne!(expected, HeldLight::default());
        assert_eq!(held(&app), (32, expected.data().to_vec()));

        let moved = feet + Vec3::X;
        app.world_mut()
            .entity_mut(player)
            .insert(GlobalTransform::from_translation(moved));
        app.update();
        let expected = HeldLight::of(Some(emission), Some(moved + Vec3::Y * 2.75));
        assert_eq!(held(&app), (32, expected.data().to_vec()));
    }
}
