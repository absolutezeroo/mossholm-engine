use game_content::{Filled, MineClip};
use game_voxel::Tool;

use super::super::clips::tests::{shipped_animations, shipped_with};
use super::*;

fn item(name: &str, class: &str) -> ItemType {
    ItemType {
        name: name.to_owned(),
        max_stack: 1,
        durability: None,
        places: None,
        tool: Some(Tool {
            class: class.to_owned(),
            tier: 1,
            speed: 100,
        }),
    }
}

fn mine(clip: &str, contact: f32, with: MinedWith) -> (MinedWith, Filled<MineClip>) {
    let entry = Filled {
        clip: MineClip {
            clip: clip.to_owned(),
            model: None,
            contact,
            with: with.clone(),
        },
        file: "content/mod/assets/animations/player.ron".to_owned(),
        replaced: Vec::new(),
    };
    (with, entry)
}

/// The item itself, then its class, then anything.
#[test]
fn the_most_precise_swing_is_played() {
    let mut said = shipped_animations();
    said.mine.extend([
        mine("land", 0.1, MinedWith::Class("mod:digger".into())),
        mine("walk", 0.2, MinedWith::Item("mod:gold_digger".into())),
    ]);
    let (clips, problems) = shipped_with(&said);
    let clips = clips.unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    let contact = |item: Option<&ItemType>| {
        let place = clips.swing_with(item).unwrap();
        clips.swing(place).unwrap().contact
    };
    let own = said.mine[&MinedWith::Anything].clip.contact;
    for (item, expected) in [
        (None, own),
        (Some(item("mod:cutter", "mod:cutter")), own),
        (Some(item("mod:digger", "mod:digger")), 0.1),
        (Some(item("mod:gold_digger", "mod:digger")), 0.2),
    ] {
        let found = contact(item.as_ref());
        assert!((found - expected).abs() < 1e-6, "{item:?}: {found}");
    }
}

/// What cannot be played is told with its file, and its slot plays its neighbour.
#[test]
fn an_entry_that_cannot_be_played_is_told_and_left_out() {
    let mut said = shipped_animations();
    let run = said.body.get_mut(&BodySlot::Run).unwrap();
    run.clip.clip = "rnu".to_owned();
    let fly = said.body.get_mut(&BodySlot::Fly).unwrap();
    fly.clip.model = Some("mod/models/none.glb".to_owned());
    said.mine
        .extend([mine("land", 9.0, MinedWith::Item("mod:late".into()))]);
    let (clips, problems) = shipped_with(&said);
    let clips = clips.unwrap();
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(problems[0].contains("run: `rnu`"), "{problems:?}");
    assert!(problems[1].contains("not loaded"), "{problems:?}");
    assert!(problems[2].contains("a contact at 9 s"), "{problems:?}");
    let walk = said.body[&BodySlot::Walk].clip.stride;
    assert_eq!(clips.of(BodySlot::Run).stride, walk);
    assert!(
        clips
            .swing_with(Some(&item("mod:late", "mod:none")))
            .is_some()
    );

    said.body.get_mut(&BodySlot::Idle).unwrap().clip.clip = "none".to_owned();
    assert!(shipped_with(&said).0.is_none(), "nothing to stand in");
}

/// The clips the game ships are played as they are, without a remark.
#[test]
fn the_shipped_animations_hold() {
    let (clips, problems) = shipped_with(&shipped_animations());
    assert!(clips.is_some());
    assert!(problems.is_empty(), "{problems:?}");
}
