use std::sync::Arc;

use game_content::creature_looks::CreatureLook;
use game_content::sounds::ClipSounds;
use game_protocol::{CreatureEvent, CreatureId, CreatureState, MoveInput};
use game_sim::VoxelWorld;
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};

use super::*;
use crate::net::CreaturesTold;
use crate::sounds::voices::Plays;

/// One of `t:walker`, whose `alarm` is two sounds, and what its call starts.
fn started(calls: &[&str]) -> Vec<(String, f32)> {
    let sound = |sound: &str, at_s| ClipSounds {
        sound: sound.to_owned(),
        from: None,
        at_s,
        every_s: None,
    };
    let look = CreatureLook {
        model: "t/assets/models/walker.glb".to_owned(),
        plays: Default::default(),
        acts: Default::default(),
        fidgets: Default::default(),
        head: None,
        gives: Default::default(),
        calls: [(
            "alarm".to_owned(),
            vec![sound("t:bark", 0.0), sound("t:nobody_has", 0.0)],
        )]
        .into(),
        steps: Default::default(),
        coats: Vec::new(),
        sizes: (1.0, 1.0),
        glides: None,
        leans: 0.0,
        swarm: None,
        shown: Default::default(),
    };
    let sounds = crate::sounds::tests::sounds(&[("bark", r#"(files: ["bark_1"])"#)]);
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(Looks([("t:walker".to_owned(), Arc::new(look))].into()))
        .insert_resource(crate::sounds::looks::Looks(sounds))
        .insert_resource(Blocks(game_content::test_support::shipped_registry()))
        .init_resource::<Bodies>()
        .init_resource::<VoxelWorld>()
        .init_resource::<CreaturesTold>()
        .init_resource::<Creatures>()
        .init_resource::<Called>()
        .init_resource::<ShownCreatures>()
        .init_resource::<Plays>()
        .add_systems(Update, (crate::creatures::follow, call).chain());
    let id = CreatureId(1);
    let mut told = vec![CreatureEvent::Here {
        id,
        kind: CreatureName::new("t:walker").unwrap(),
        body: 0,
        state: CreatureState {
            pos: SubBlockPos::new(100 * SUB_BLOCK_UNITS, 0, 0),
            ..CreatureState::default()
        },
        input: MoveInput::default(),
        own: 0,
    }];
    told.extend(calls.iter().map(|call| CreatureEvent::Calls {
        id,
        call: ActName::new(call).unwrap(),
    }));
    app.world_mut().resource_mut::<CreaturesTold>().0 = told;
    app.update();
    // Once: nothing of it is left in the next frame.
    app.update();
    let plays = app.world().resource::<Plays>();
    let started = plays.started();
    started
        .map(|(name, loud)| (name.to_owned(), loud))
        .collect()
}

/// It is not drawn: nothing here loads its model.
#[test]
fn a_call_is_heard_once_from_one_that_is_not_drawn() {
    assert_eq!(started(&["alarm"]), [("t:bark".to_owned(), 1.0)]);
}

#[test]
fn a_call_its_look_says_nothing_of_is_not_heard() {
    assert_eq!(started(&["other"]), []);
    assert_eq!(started(&[]), []);
}
