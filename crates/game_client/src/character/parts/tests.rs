use bevy::mesh::MeshTag;
use game_content::skins::GeometryPart;
use game_sim::Bodies;

use super::super::material::{CharacterMaterial, CharacterMaterials};
use super::*;
use crate::content::{default_content_dir, load_player_characters};
use crate::net::players::Character;
use crate::shading::ShadingSettings;

const OVERLAY: &str = "head_overlay";

/// A character's model with two bones and an overlay, in a world whose packs give it wings, already
/// loaded, a hat that hides the overlay, and a tail that is still loading.
struct Scene {
    app: App,
    character: Entity,
    model: Entity,
    bones: BTreeMap<String, Entity>,
    overlay: Entity,
}

impl Scene {
    fn new() -> Self {
        let mut skins = load_player_characters(&default_content_dir())
            .unwrap()
            .first;
        let mut part = |id: &str, slot: &str, attach: &str, hides: &[&str]| {
            let part = GeometryPart {
                slot: slot.to_owned(),
                model: "assets/models/part.glb".to_owned(),
                attach: attach.to_owned(),
                hides: hides.iter().map(|&hidden| hidden.to_owned()).collect(),
                plays: BTreeMap::new(),
                particles: Vec::new(),
                sounds: Vec::new(),
            };
            skins.def.parts.insert(id.to_owned(), part);
        };
        part("mod:wings", "back", "back_slot", &[]);
        part("mod:hat", "head", "head_slot", &[OVERLAY]);
        part("mod:tail", "tail", "back_slot", &[]);
        let ready = || Kit::Ready(Handle::default(), None);
        let kits = HashMap::from_iter([
            ("mod:wings".to_owned(), ready()),
            ("mod:hat".to_owned(), ready()),
            ("mod:tail".to_owned(), Kit::Loading(Handle::default())),
        ]);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<Assets<CharacterMaterial>>()
            .init_resource::<CharacterMaterials>()
            .init_resource::<ShadingSettings>()
            .init_resource::<Bodies>()
            .insert_resource(PlayerSkins(skins));
        plugin(&mut app);
        super::super::light::plugin(&mut app);
        // The packs' files are new at the first frame: what is on the shelf goes.
        app.update();
        app.insert_resource(Shelf {
            kits,
            ..Shelf::default()
        });
        let world = app.world_mut();
        let character = world.spawn((Character, GlobalTransform::default())).id();
        let model = world.spawn((CharacterModel, ChildOf(character))).id();
        let mut node = || world.spawn((Transform::default(), ChildOf(model))).id();
        let bones: BTreeMap<_, _> = ["back_slot", "head_slot"]
            .map(|bone| (bone.to_owned(), node()))
            .into();
        let overlay = node();
        world.entity_mut(model).insert((
            CharacterBones(bones.clone()),
            Overlays([(OVERLAY.to_owned(), overlay)].into()),
            PartsOn::default(),
        ));
        Self {
            app,
            character,
            model,
            bones,
            overlay,
        }
    }

    fn wear(&mut self, parts: &[&str]) {
        let mut worn = Worn {
            parts: parts.iter().map(|&part| part.to_owned()).collect(),
            ..Worn::default()
        };
        if parts.contains(&"mod:hat") {
            worn.overlays_hidden.insert(OVERLAY.to_owned());
        }
        self.app.world_mut().entity_mut(self.character).insert(worn);
        self.app.update();
    }

    /// What hangs from `bone`.
    fn hung(&self, bone: &str) -> Vec<Entity> {
        let children = self.app.world().get::<Children>(self.bones[bone]);
        children
            .map(|children| children.to_vec())
            .unwrap_or_default()
    }

    fn overlay_hidden(&self) -> bool {
        self.app.world().get::<Visibility>(self.overlay) == Some(&Visibility::Hidden)
    }

    fn settled(&self) -> bool {
        self.app.world().get::<PartsOn>(self.model).unwrap().settled
    }
}

/// Each part hangs from the bone its file names, once, and goes with the look that wore it; what it
/// hides of the body comes back.
#[test]
fn a_look_wears_its_parts_from_their_bones() {
    let mut scene = Scene::new();
    scene.app.update();
    assert!(scene.hung("back_slot").is_empty());
    scene.wear(&["mod:wings"]);
    let wings = scene.hung("back_slot");
    assert_eq!(wings.len(), 1);
    assert!(scene.hung("head_slot").is_empty() && !scene.overlay_hidden());
    scene.wear(&["mod:hat", "mod:wings"]);
    assert_eq!(scene.hung("back_slot"), wings, "not hung again");
    assert_eq!(scene.hung("head_slot").len(), 1);
    assert!(scene.overlay_hidden());
    scene.wear(&["mod:wings"]);
    assert!(scene.hung("head_slot").is_empty() && !scene.overlay_hidden());
    scene.wear(&[]);
    assert!(scene.hung("back_slot").is_empty());
}

/// A part still loading holds back none of the others, and is hung as soon as it is there.
#[test]
fn a_part_that_is_loading_comes_later() {
    let mut scene = Scene::new();
    scene.wear(&["mod:hat", "mod:tail"]);
    assert_eq!(scene.hung("head_slot").len(), 1);
    assert!(scene.hung("back_slot").is_empty() && !scene.settled());
    let mut shelf = scene.app.world_mut().resource_mut::<Shelf>();
    let ready = Kit::Ready(Handle::default(), None);
    shelf.kits.insert("mod:tail".to_owned(), ready);
    scene.app.update();
    assert_eq!(scene.hung("back_slot").len(), 1);
    assert!(scene.settled());
}

/// One that cannot be loaded, or whose bone the model has not, is not drawn, and nothing is tried again
/// each frame for it.
#[test]
fn a_part_that_cannot_be_drawn_is_left_out() {
    let mut scene = Scene::new();
    // Without an asset server, nothing is loaded.
    scene.app.world_mut().resource_mut::<Shelf>().kits.clear();
    scene.wear(&["mod:wings"]);
    assert!(scene.hung("back_slot").is_empty() && scene.settled());
    let mut scene = Scene::new();
    let mut bones = scene
        .app
        .world_mut()
        .get_mut::<CharacterBones>(scene.model)
        .unwrap();
    bones.0.remove("back_slot");
    scene.wear(&["mod:wings", "mod:hat"]);
    assert!(scene.hung("back_slot").is_empty() && scene.settled());
    assert_eq!(scene.hung("head_slot").len(), 1);
}

/// The meshes of a part take the light of who wears it, and its material is let go with the packs' files.
#[test]
fn a_part_is_lit_as_its_wearer() {
    let mut scene = Scene::new();
    scene.wear(&["mod:wings"]);
    let part = scene.hung("back_slot")[0];
    let world = scene.app.world_mut();
    let source = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial::default());
    let mesh = world
        .spawn((
            Mesh3d::default(),
            MeshMaterial3d(source),
            PointLight::default(),
            ChildOf(part),
        ))
        .id();
    world
        .run_system_cached_with(light_part, (part, scene.character))
        .unwrap();
    scene.app.update();
    let world = scene.app.world_mut();
    let drawn = world.entity(mesh);
    assert!(drawn.contains::<MeshMaterial3d<CharacterMaterial>>());
    assert!(!drawn.contains::<MeshMaterial3d<StandardMaterial>>());
    assert!(!drawn.contains::<PointLight>());
    assert!(drawn.contains::<MeshTag>());
    let built = |world: &World| world.resource::<CharacterMaterials>().materials().count();
    assert_eq!(built(world), 1);
    world.run_system_cached(forget_parts).unwrap();
    assert_eq!(built(world), 0);
    assert!(world.resource::<Shelf>().kits.is_empty());
}

/// A look that changes the body and brings a part at once: nothing is hung from the model going away,
/// which would leave the part alone in the world.
#[test]
fn a_part_never_hangs_from_a_body_being_replaced() {
    let mut scene = Scene::new();
    scene
        .app
        .insert_resource(super::super::assets::CharacterKit {
            scene: Handle::default(),
            clips: None,
            material: Handle::default(),
            others: BTreeMap::new(),
        });
    super::super::spawn::plugin(&mut scene.app);
    scene.wear(&["mod:wings"]);
    let world = scene.app.world_mut();
    assert!(world.get_entity(scene.model).is_err(), "it was replaced");
    let mut models = world.query_filtered::<&ChildOf, With<CharacterModel>>();
    let models: Vec<_> = models.iter(world).map(ChildOf::parent).collect();
    assert_eq!(models, [scene.character]);
    let mut lost = world.query_filtered::<(), (With<WorldAssetRoot>, Without<ChildOf>)>();
    assert_eq!(lost.iter(world).count(), 0);
}
