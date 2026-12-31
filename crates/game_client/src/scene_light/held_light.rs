//! The light of what the player holds, at its eyes (`shading::held_light` says how it is drawn): what
//! the item's look says, else what the block it places gives off.

use bevy::prelude::*;
use game_sim::{Blocks, Bodies, BodyState, Items};

use crate::character::ItemLooks;
use crate::local_player::LocalPlayer;
use crate::player::control::{Hotbar, SelectedBlock};
use crate::shading::held_light::{FollowsHand, HeldLight};
use crate::units::to_blocks_f32;

pub(super) fn plugin(app: &mut App) {
    // Where the player is this frame.
    app.init_resource::<HeldLight>().add_systems(
        PostUpdate,
        follow_held_light
            .in_set(FollowsHand)
            .after(TransformSystems::Propagate),
    );
}

/// Writes the held light when it changed: what the selected item says, else the selected block's
/// emission (in the server's registry, while in game), at the local player's eyes. A worn-out item
/// gives none.
pub fn follow_held_light(
    mut held: ResMut<'_, HeldLight>,
    blocks: Option<Res<'_, Blocks>>,
    selected: Option<Res<'_, SelectedBlock>>,
    hotbar: Option<Res<'_, Hotbar>>,
    (items, looks): (Option<Res<'_, Items>>, Option<Res<'_, ItemLooks>>),
    bodies: Res<'_, Bodies>,
    players: Query<'_, '_, (&GlobalTransform, Option<&BodyState>), With<LocalPlayer>>,
) {
    let emission = blocks.as_ref().and_then(|blocks| {
        let slot = hotbar.as_ref()?.get(selected.as_ref()?.0);
        if slot.worn_out {
            return None;
        }
        let own = (slot.item.zip(items.as_ref()).zip(looks.as_ref()))
            .and_then(|((item, items), looks)| looks.light_of(item, items));
        own.or_else(|| Some(blocks.0.emission(slot.block?)))
    });
    let eyes = players
        .single()
        .ok()
        .map(|(feet, body)| feet.translation() + Vec3::Y * to_blocks_f32(bodies.of(body).eyes));
    held.set_if_neq(HeldLight::of(emission, eyes));
}

#[cfg(test)]
mod tests {
    use bevy::render::storage::ShaderBuffer;
    use game_voxel::light::Emission;

    use super::*;
    use crate::player::control::HotbarSlot;
    use crate::shading::frame_light::FrameLightBuffer;

    /// The light follows the selected lamp and the player's eyes, in the frame they move, down
    /// to the buffer the shaders read.
    #[test]
    fn the_light_follows_the_selected_lamp() {
        let registry = game_content::test_support::shipped_registry();
        let lamp = registry
            .id_of("mossholm_survival:amber_lamp[lit=true]")
            .unwrap();
        let emission = registry.emission(lamp);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Assets<ShaderBuffer>>()
            .insert_resource(crate::units::tall_body());
        app.add_plugins((plugin, crate::shading::frame_light::plugin));
        let handle = app.world().resource::<FrameLightBuffer>().0.clone();
        let held = |app: &App| -> (HeldLight, Vec<[f32; 4]>) {
            let buffers = app.world().resource::<Assets<ShaderBuffer>>();
            let buffer = buffers.get(&handle).unwrap();
            let slots = buffer.cast_slice::<[f32; 4]>().unwrap();
            (*app.world().resource::<HeldLight>(), slots[..2].to_vec())
        };
        let shown = |light: HeldLight| (light, light.data().to_vec());
        let feet = Vec3::new(4.0, 5.0, 6.0);
        let player = app
            .world_mut()
            .spawn((LocalPlayer, GlobalTransform::from_translation(feet)))
            .id();
        app.update();
        assert_eq!(held(&app), shown(HeldLight::default()), "no block bar yet");

        let bar = vec![HotbarSlot {
            block: Some(lamp),
            ..HotbarSlot::default()
        }];
        app.insert_resource(Blocks(registry))
            .insert_resource(Hotbar {
                slots: bar,
                free_items: false,
            })
            .insert_resource(SelectedBlock(0));
        app.update();
        let expected = HeldLight::of(Some(emission), Some(feet + Vec3::Y * 2.75));
        assert_ne!(expected, HeldLight::default());
        assert_eq!(held(&app), shown(expected));

        let moved = feet + Vec3::X;
        app.world_mut()
            .entity_mut(player)
            .insert(GlobalTransform::from_translation(moved));
        app.update();
        let expected = HeldLight::of(Some(emission), Some(moved + Vec3::Y * 2.75));
        assert_eq!(held(&app), shown(expected));
    }

    /// What an item says goes before the block it places; worn out, it gives nothing.
    #[test]
    fn an_item_gives_the_light_it_says() {
        use bevy::ecs::system::RunSystemOnce as _;
        let shipped = game_content::test_support::shipped();
        let item = shipped.items.id_of("mossholm_survival:stick").unwrap();
        let content = crate::content::default_content_dir();
        let mut looks = crate::content::load_server_items_in_hand(&content).unwrap();
        let red = Emission::new(9, 1, 1);
        (looks.looks.get_mut("mossholm_survival:stick").unwrap()).light = red;
        let lamp = (shipped.registry).id_of("mossholm_survival:amber_lamp[lit=true]");
        let mut app = App::new();
        app.insert_resource(Blocks(shipped.registry))
            .insert_resource(Items(shipped.items))
            .insert_resource(ItemLooks(looks))
            .insert_resource(SelectedBlock(0))
            .init_resource::<HeldLight>()
            .init_resource::<Bodies>();
        app.world_mut()
            .spawn((LocalPlayer, GlobalTransform::default()));
        let mut color = |worn_out| {
            let slots = vec![HotbarSlot {
                block: lamp,
                item: Some(item),
                worn_out,
                ..HotbarSlot::default()
            }];
            app.insert_resource(Hotbar {
                slots,
                free_items: false,
            });
            app.world_mut().run_system_once(follow_held_light).unwrap();
            app.world().resource::<HeldLight>().color
        };
        assert_eq!(color(false), HeldLight::of(red, Some(Vec3::ZERO)).color);
        assert_eq!(color(true), Vec4::ZERO);
    }
}
