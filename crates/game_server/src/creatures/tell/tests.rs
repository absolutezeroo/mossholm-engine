//! What a client is told: that it always knows exactly the creatures near its player, and where each is.

use std::collections::BTreeMap;

use game_protocol::CreatureState;

use super::super::senses::Met;
use super::super::tests::{MORNING, Shipped, field, shipped, shipped_and};
use super::*;
use crate::creatures::TickShare;

const HOME: ChunkPos = ChunkPos::new(0, 0, 0);

/// A client as `game_client` keeps what it is told: one told twice, or one it does not know, is told wrongly.
#[derive(Default)]
struct Client {
    known: KnownCreatures,
    states: BTreeMap<CreatureId, CreatureState>,
}

impl Client {
    fn hears(
        &mut self,
        (creatures, shipped): (&Creatures, &Shipped),
        near: (ChunkPos, i32),
        holds: impl Fn(ChunkPos) -> bool,
        room: bool,
    ) -> Vec<CreatureEvent> {
        let told = (creatures, &shipped.kinds);
        let near = (Some(near.0), near.1);
        let events = self.known.follow(told, near, (holds, |_| true), room);
        for event in &events {
            match event {
                CreatureEvent::Here { id, state, .. } => {
                    assert!(self.states.insert(*id, *state).is_none(), "{event:?}");
                }
                CreatureEvent::Does { id, state, .. } => {
                    assert!(self.states.insert(*id, *state).is_some(), "{event:?}");
                }
                CreatureEvent::Acts { id, .. } => {
                    assert!(self.states.contains_key(id), "{event:?}");
                }
                CreatureEvent::Shows { id, .. } => {
                    assert!(self.states.contains_key(id), "{event:?}");
                }
                CreatureEvent::Calls { id, .. } => {
                    assert!(self.states.contains_key(id), "{event:?}");
                }
                CreatureEvent::Hurt { id, .. } => {
                    assert!(self.states.contains_key(id), "{event:?}");
                }
                CreatureEvent::Gone { id } | CreatureEvent::Dies { id } => {
                    assert!(self.states.remove(id).is_some(), "{event:?}");
                }
            }
        }
        events
    }
}

fn heard(creatures: &mut Creatures) {
    creatures.changed.clear();
    creatures.acted.clear();
    creatures.marked.clear();
    creatures.called.clear();
    creatures.hurt.clear();
    creatures.gone.clear();
    creatures.died.clear();
}

#[test]
fn one_is_told_once_its_chunk_is_held_then_when_it_changes_then_gone() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "cow", 5, 5);
    let mut client = Client::default();
    let near = (HOME, 4);
    let all = |_| true;
    assert_eq!(
        client.hears((&creatures, &shipped), near, |_| false, true),
        []
    );
    heard(&mut creatures);
    // Held later: found within a few ticks, once.
    let told: Vec<_> = (0..20)
        .flat_map(|_| client.hears((&creatures, &shipped), near, all, true))
        .collect();
    let [CreatureEvent::Here { id: here, kind, .. }] = &told[..] else {
        panic!("{told:?}");
    };
    assert_eq!((*here, kind.as_str()), (id, "mossholm_survival:cow"));

    creatures.changed.insert(id);
    let told = client.hears((&creatures, &shipped), near, all, true);
    assert!(matches!(told[..], [CreatureEvent::Does { .. }]), "{told:?}");
    heard(&mut creatures);

    creatures.unload(HOME, &shipped.kinds);
    let told = client.hears((&creatures, &shipped), near, all, true);
    assert_eq!(told, [CreatureEvent::Gone { id }]);
}

/// Who sees it is told of the harm, then that it died, never that it only left; who does not know it, nothing.
#[test]
fn a_harm_then_a_death_are_told_to_who_knows_it() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "cow", 5, 5);
    let (mut client, mut other) = (Client::default(), Client::default());
    let near = (HOME, 4);
    client.hears((&creatures, &shipped), near, |_| true, true);
    heard(&mut creatures);
    let by = game_protocol::ContentName::new("mossholm_survival:blow").unwrap();
    creatures.hurt.push((id, by.clone()));
    creatures.remove(id);
    creatures.died.insert(id);
    let told = client.hears((&creatures, &shipped), near, |_| true, true);
    assert_eq!(
        told,
        [CreatureEvent::Hurt { id, by }, CreatureEvent::Dies { id }]
    );
    assert_eq!(
        other.hears((&creatures, &shipped), near, |_| true, true),
        []
    );
}

/// No room for more: what it knows goes on, and the others are told once there is.
#[test]
fn without_room_no_new_one_is_told() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    shipped.put(&mut creatures, &world, "cow", 5, 5);
    let mut client = Client::default();
    let near = (HOME, 4);
    for _ in 0..3 {
        let told = client.hears((&creatures, &shipped), near, |_| true, false);
        assert_eq!(told, []);
        heard(&mut creatures);
    }
    client.hears((&creatures, &shipped), near, |_| true, true);
    assert_eq!(client.states.len(), 1);
}

/// A crowd that roams over the edge of what a client is told, whose player goes back and forth: every few
/// ticks, it knows those near it and no other.
#[test]
fn a_client_knows_those_near_its_player_whatever_way_they_go() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    for (x, z) in (-5..5).flat_map(|x| (-5..5).map(move |z| (x, z))) {
        shipped.put(&mut creatures, &world, "rabbit", 6 * x, 6 * z);
    }
    let land = shipped.land(&world);
    let mut client = Client::default();
    let radius = 1;
    for tick in 0..1200 {
        creatures.tick(&shipped.kinds, land, MORNING, &mut TickShare::of(1000));
        let at = ChunkPos::new([-2, 0, 1][tick / 100 % 3], 0, 0);
        client.hears((&creatures, &shipped), (at, radius), |_| true, true);
        heard(&mut creatures);
        if tick % 100 < 10 {
            continue;
        }
        let near = |chunk| distance_squared(at, chunk) <= 1;
        for (id, creature) in &creatures.all {
            // One that crossed since the client was last looked at is told of within that time.
            let settled = creature.input.buttons == 0 && !creatures.moving.contains_key(id);
            if settled && tick % 100 == 99 && near(creature.chunk) {
                let known = client.states.get(id);
                assert_eq!(known, Some(&creature.state.into()), "{id:?} at {tick}");
            }
        }
        let known = client.states.keys();
        assert!(known.clone().all(|id| creatures.all.contains_key(id)));
    }
}

/// What one does is told with it, then each time it changes, and where who it looks at is.
#[test]
fn what_one_does_is_told_when_it_changes() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "cow", 5, 5);
    let mut client = Client::default();
    let near = (HOME, 4);
    let mut shows = |creatures: &mut Creatures, shown: Shown| {
        creatures.all.get_mut(&id).unwrap().shown = shown;
        creatures.acted.insert(id);
        let told = client.hears((creatures, &shipped), near, |_| true, true);
        heard(creatures);
        told
    };
    let act = game_protocol::ActName::new("graze");
    let told = shows(
        &mut creatures,
        Shown {
            act: act.clone(),
            looks_at: None,
        },
    );
    let [
        CreatureEvent::Here { .. },
        CreatureEvent::Acts { act: told, .. },
    ] = &told[..]
    else {
        panic!("{told:?}");
    };
    assert_eq!(*told, act);
    let told = shows(&mut creatures, Shown::default());
    let nothing = CreatureEvent::Acts {
        id,
        act: None,
        looks_at: None,
    };
    assert_eq!(told, [nothing]);
}

/// One is not told of before what is seen of it is known, then with it, then when that changes; one whose kind shows
/// nothing waits for nothing.
#[test]
fn what_is_seen_of_one_is_told_with_it() {
    let shipped = shipped_and(&[
        (
            "clipped.ron",
            r#"(body: "cow", gauges: {"coat": (max: 100, start: 10, changes: [])},
                does: [(name: "wait", do: stand(s: 1000))],
                shows: [(name: "bare", when: gauge(name: "coat", under: 20)),
                        (name: "thin", when: gauge(name: "coat", under: 50))])"#,
        ),
        ("plain.ron", r#"(body: "cow")"#),
    ]);
    let world = field();
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "clipped", 5, 5);
    let plain = shipped.put(&mut creatures, &world, "plain", 15, 5);
    let mut client = Client::default();
    let near = (HOME, 4);
    let told = client.hears((&creatures, &shipped), near, |_| true, true);
    assert!(
        matches!(told[..], [CreatureEvent::Here { id, .. }] if id == plain),
        "{told:?}"
    );
    let shown = |told: &[CreatureEvent]| -> Vec<Option<String>> {
        let what = told.iter().filter_map(|event| match event {
            CreatureEvent::Shows { id: of, what } if *of == id => Some(what),
            _ => None,
        });
        what.map(|what| what.as_ref().map(|name| name.as_str().to_owned()))
            .collect()
    };
    let mut hears = |creatures: &mut Creatures, ticks: u32| {
        let mut all = Vec::new();
        for _ in 0..ticks {
            creatures.tick(
                &shipped.kinds,
                shipped.land(&world),
                MORNING,
                &mut TickShare::of(100),
            );
            all.extend(client.hears((creatures, &shipped), near, |_| true, true));
            heard(creatures);
        }
        all
    };
    let told = hears(&mut creatures, 40);
    let here =
        |event: &CreatureEvent| matches!(event, CreatureEvent::Here { id: of, .. } if *of == id);
    assert_eq!(told.iter().filter(|event| here(event)).count(), 1);
    assert_eq!(shown(&told), [Some("bare".to_owned())]);
    let coat = |creatures: &mut Creatures, by| {
        let gauge = ("mossholm_survival:coat", by);
        creatures.add_to_gauge(id, gauge, &shipped.kinds).unwrap();
    };
    coat(&mut creatures, 20_000);
    assert_eq!(shown(&hears(&mut creatures, 40)), [Some("thin".to_owned())]);
    coat(&mut creatures, 5000);
    assert_eq!(shown(&hears(&mut creatures, 40)), []);
    coat(&mut creatures, 50_000);
    assert_eq!(shown(&hears(&mut creatures, 40)), [None]);
}

/// A call is told once, to who knows the caller; and what tells one from another stays the same.
#[test]
fn a_call_is_told_to_who_knows_the_caller() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "cow", 5, 5);
    let call = game_protocol::ActName::new("alarm").unwrap();
    let calls = |creatures: &mut Creatures| creatures.called.push((id, call.clone()));
    let (mut near, mut far) = (Client::default(), Client::default());
    let known = (HOME, 4);
    let away = (ChunkPos::new(40, 0, 0), 4);
    calls(&mut creatures);
    assert_eq!(far.hears((&creatures, &shipped), away, |_| true, true), []);
    let told = near.hears((&creatures, &shipped), known, |_| true, true);
    let [CreatureEvent::Here { own: first, .. }] = told[..] else {
        panic!("told of a call before it was near: {told:?}");
    };
    heard(&mut creatures);
    calls(&mut creatures);
    let told = near.hears((&creatures, &shipped), known, |_| true, true);
    let call = call.clone();
    assert_eq!(told, [CreatureEvent::Calls { id, call }]);
    heard(&mut creatures);
    let mut again = Client::default();
    let told = again.hears((&creatures, &shipped), known, |_| true, true);
    assert!(matches!(told[..], [CreatureEvent::Here { own, .. }] if own == first));
}

/// Where a player is that a creature looks at, only to a client that receives that player.
#[test]
fn a_client_is_not_told_where_a_player_is_that_it_does_not_receive() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    let id = shipped.put(&mut creatures, &world, "cow", 5, 5);
    let [seen, hidden] = [1, 2].map(|id| PlayerId::new(id).unwrap());
    let feet = creatures.all[&id].state.pos;
    for (who, x) in [(seen, 1), (hidden, 2)] {
        creatures.players.push(Met {
            who: Other::Player(who),
            kind: None,
            feet: game_voxel::SubBlockPos { x, ..feet },
            eyes: 0,
            half: 1229,
            loud: 0.0,
            works: 0.0,
            sneaks: false,
            is_nothing: false,
            lit: None,
            holds: None,
        });
    }
    for (player, told) in [(seen, true), (hidden, false)] {
        let shown = Shown {
            act: None,
            looks_at: Some(Other::Player(player)),
        };
        creatures.all.get_mut(&id).unwrap().shown = shown;
        let creature = &creatures.all[&id];
        let event = acts(&creatures, (id, creature), |player| player == seen);
        let CreatureEvent::Acts { looks_at, .. } = &event else {
            panic!("{event:?}");
        };
        let place = game_voxel::SubBlockPos { x: 1, ..feet };
        assert_eq!(*looks_at, told.then_some(Looked::Player(place)));
    }
}

/// A client is told what may be used on a kind once, with the first of it, and nothing of a kind that takes nothing.
#[test]
fn a_client_is_told_what_a_kind_takes_with_its_first() {
    let (shipped, world) = (shipped(), field());
    let mut creatures = Creatures::default();
    shipped.put(&mut creatures, &world, "crab", 9, 9);
    shipped.put(&mut creatures, &world, "cow", 5, 5);
    let mut client = Client::default();
    let near = (HOME, 4);
    client.hears((&creatures, &shipped), near, |_| true, true);
    let named = |client: &mut Client| -> Vec<_> {
        std::mem::take(&mut client.known.new_kinds)
            .into_iter()
            .filter_map(|kind| shipped.kinds.get(kind)?.takes())
            .collect()
    };
    let told = named(&mut client);
    let [CreaturesToClient::Takes { kind, items, bare }] = &told[..] else {
        panic!("{told:?}");
    };
    // To milk it, and to feed it.
    let taken = ["bucket", "hay"].map(|name| {
        let name = format!("mossholm_survival:{name}");
        shipped.items.id_of(&name).unwrap()
    });
    assert_eq!(kind.as_str(), "mossholm_survival:cow");
    assert_eq!((items.as_slice(), *bare), (&taken[..], true));
    heard(&mut creatures);
    shipped.put(&mut creatures, &world, "cow", 1, 5);
    client.hears((&creatures, &shipped), near, |_| true, true);
    assert_eq!(named(&mut client), []);
}
