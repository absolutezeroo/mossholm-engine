use game_content::animations::{Filled, StrikeClip};
use game_voxel::mining::Tool;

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
        consumed: None,
        cooldown: None,
        holds: None,
        spares_blocks: false,
        strikes: None,
    }
}

fn mine(clip: &str, contact: f32, with: InHand) -> (InHand, Filled<StrikeClip>) {
    let entry = Filled {
        clip: StrikeClip {
            clip: clip.to_owned(),
            model: None,
            contact,
            first_person: None,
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
        mine("land", 0.1, InHand::Class("mod:digger".into())),
        mine("walk", 0.2, InHand::Item("mod:gold_digger".into())),
    ]);
    let (clips, problems) = shipped_with(&said);
    let clips = clips.unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    let contact = |item: Option<&ItemType>| {
        let place = clips.swing_with(Does::Mine, item).unwrap();
        clips.swing(place).unwrap().contact
    };
    let own = said.mine[&InHand::Anything].clip.contact;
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
    fly.clip.model = Some("mod/assets/models/none.glb".to_owned());
    said.mine
        .extend([mine("land", 9.0, InHand::Item("mod:late".into()))]);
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
            .swing_with(Does::Mine, Some(&item("mod:late", "mod:none")))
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

/// An item with a clip to mine and none to use strikes with the one there is for any use; without
/// one at all, as it mines.
#[test]
fn an_item_is_used_as_its_most_precise_use_says_or_as_it_mines() {
    let mut said = shipped_animations();
    let own = said.uses[&InHand::Anything].clip.contact;
    let digger = item("mod:digger", "mod:digger");
    said.mine
        .extend([mine("land", 0.1, InHand::Item("mod:digger".into()))]);
    let contact = |said: &game_content::animations::CharacterAnimations| {
        let clips = shipped_with(said).0.unwrap();
        let place = clips.swing_with(Does::Use, Some(&digger)).unwrap();
        clips.swing(place).unwrap().contact
    };
    assert!((contact(&said) - own).abs() < 1e-6);
    said.uses
        .extend([mine("walk", 0.2, InHand::Class("mod:digger".into()))]);
    assert!((contact(&said) - 0.2).abs() < 1e-6);
    said.uses.clear();
    assert!((contact(&said) - 0.1).abs() < 1e-6);
}

/// Its item first, then its blow; a blow no entry is for is struck as the arm mines.
#[test]
fn a_blow_plays_the_clip_of_its_place_in_the_chain() {
    let mut said = shipped_animations();
    said.strike.clear();
    let blow = |clip, contact, with: InHand, blow| {
        let (with, entry) = mine(clip, contact, with);
        ((with, blow), entry)
    };
    let digger = || InHand::Item("mod:digger".into());
    said.strike.extend([
        blow("land", 0.1, digger(), Some(1)),
        blow("walk", 0.2, InHand::Anything, Some(2)),
        blow("run", 0.3, digger(), None),
    ]);
    let clips = shipped_with(&said).0.unwrap();
    let contact = |item: Option<&ItemType>, blow| {
        let place = clips.swing_with(Does::Strike(Some(blow)), item).unwrap();
        clips.swing(place).unwrap().contact
    };
    let item = item("mod:digger", "mod:digger");
    let own = said.mine[&InHand::Anything].clip.contact;
    for (item, blow, expected) in [
        (Some(&item), 1, 0.1),
        (Some(&item), 2, 0.3),
        (None, 2, 0.2),
        (None, 1, own),
    ] {
        let found = contact(item, blow);
        assert!((found - expected).abs() < 1e-6, "blow {blow}: {found}");
    }
}

/// The game's blades: a clip for each blow, that its own player sees too, in time to strike again and never so
/// hurried that it lands late.
#[test]
fn the_shipped_blades_have_a_clip_for_each_blow() {
    let clips = shipped_with(&shipped_animations()).0.unwrap();
    let shipped = game_content::test_support::shipped();
    let blades = (shipped.items.iter()).filter(|(_, item)| item.strikes.is_some());
    let mut seen = 0;
    for (_, item) in blades {
        let blows = &item.strikes.as_ref().unwrap().blows;
        let mut places = std::collections::BTreeSet::new();
        for (number, blow) in (1..).zip(blows) {
            let place = clips.swing_with(Does::Strike(Some(number)), Some(item));
            let swing = clips.swing(place.unwrap()).unwrap();
            assert!(swing.first_person.is_some(), "{}, {number}", item.name);
            let [lands, every] = [blow.lands_ms, blow.every_ms].map(|ms| ms as f32 / 1000.0);
            assert!(swing.contact / swing.fastest <= lands, "{}", item.name);
            let over = lands + swing.clip.length() - swing.contact;
            assert!(over <= every + 0.02, "{}, {number}: {over}", item.name);
            places.insert(place);
            seen += 1;
        }
        assert_eq!(places.len(), blows.len(), "{}: each its own", item.name);
    }
    assert_eq!(seen, 15);
}
