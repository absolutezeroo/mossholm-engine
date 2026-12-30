use std::collections::{BTreeMap, BTreeSet};

use game_content::screens::{
    ConfirmDef, InputDef, InputKind, ListDef, ScreenDefs, ValueDef, ValueKind,
};
use game_protocol::{InputValue, RowSays, ScreenValue};

use super::super::lists::{Audience, MAX_CHANGES, MAX_ROWS, NewRow};
use super::super::{Held, OnScreen, PackScreens, Taken};
use super::*;

const PACK: &str = "ns";
const WARES: (&str, &str) = (PACK, "wares");
const OTHERS: (&str, &str) = (PACK, "others");
const SCREEN: u16 = 0;
const OFFERS: u8 = 0;
const MORE: u8 = 1;
const OFFER: u8 = 0;
const BUY: u8 = 0;
const EACH: usize = DEFAULT_LIST_BYTES_PER_PLAYER as usize;

/// A screen with two lists; `buy` commits to a row of the first.
fn definition() -> ScreenDef {
    let list = |name: &str| ListDef {
        name: name.to_owned(),
        columns: vec![ValueDef {
            name: "price".to_owned(),
            kind: ValueKind::Number { min: 0, max: 9_999 },
        }],
        reasons: vec!["sold_out".to_owned()],
        search: Vec::new(),
        orders: Vec::new(),
    };
    ScreenDef {
        actions: vec!["buy".to_owned()],
        inputs: vec![InputDef {
            name: "offer".to_owned(),
            kind: InputKind::Row {
                of: "offers".to_owned(),
            },
            reasons: Vec::new(),
        }],
        confirms: vec![ConfirmDef {
            action: "buy".to_owned(),
            of: vec!["offer".to_owned()],
        }],
        lists: vec![list("offers"), list("more")],
        ..ScreenDef::default()
    }
}

fn player(number: u32) -> PlayerId {
    PlayerId::new(number).expect("not 0")
}

fn row(id: usize, price: i32, refused: Option<u8>) -> NewRow {
    let columns = BoundedList::new(vec![ScreenValue::Number(price)]).expect("one");
    let says = RowSays { refused, columns };
    NewRow {
        id: id.to_string(),
        refused: refused.is_some(),
        body: says.encode().expect("written").into(),
    }
}

fn rows(ids: std::ops::Range<usize>, price: i32) -> Vec<NewRow> {
    ids.map(|id| row(id, price, None)).collect()
}

struct Server {
    screens: PackScreens,
    lists: Lists,
}

impl Server {
    /// With `count` rows in a source for the players 1 and 2.
    fn new(count: usize) -> Self {
        let screens = PackScreens {
            defs: ScreenDefs::new([("ns:market".to_owned(), definition())].into()),
            inventory: None,
        };
        let mut server = Self {
            screens,
            lists: Lists::default(),
        };
        server.fill(WARES, OFFERS, count);
        server
    }

    fn fill(&mut self, source: (&str, &str), list: u8, count: usize) {
        let two = Audience::Only([player(1), player(2)].into());
        self.lists
            .create(source, (SCREEN, list), two)
            .expect("made");
        for first in (0..count).step_by(MAX_CHANGES) {
            let ids = first..(first + MAX_CHANGES).min(count);
            self.lists.set(source, rows(ids, 5)).expect("set");
            tell_lists(std::iter::empty(), &mut self.lists, 0);
        }
    }

    fn on(&self) -> OnScreen<'_> {
        self.screens.on(SCREEN, &self.lists).expect("the screen")
    }

    /// The end of a tick: about how many bytes of lists the player was sent.
    fn tick(&mut self, player: &mut Player) -> usize {
        let looks = player.session.shows_lists();
        let looking = looks.then_some((EACH, &mut player.session));
        tell_lists(looking.into_iter(), &mut self.lists, 256 * 1024);
        let (told, bytes) = player.session.take_told(&self.screens, &self.lists);
        for message in told {
            player.client.hears(message);
        }
        bytes
    }

    fn load(&mut self, player: &mut Player) {
        for _ in 0..1_000 {
            self.tick(player);
            if player.client.loaded.contains(&OFFERS) {
                return;
            }
        }
        panic!("never loaded");
    }
}

/// What a client holds of what it was told.
#[derive(Default)]
struct Client {
    session: Option<u16>,
    /// The rows of each list shown: why each is refused, and its price.
    lists: BTreeMap<u8, BTreeMap<u64, (Option<u8>, i32)>>,
    loaded: BTreeSet<u8>,
    chosen: Option<u64>,
    offer: Option<u32>,
    messages: usize,
}

impl Client {
    fn hears(&mut self, message: UiToClient) {
        self.messages += 1;
        match message {
            UiToClient::OpenScreen { session, .. } => {
                *self = Self {
                    session: Some(session),
                    ..Self::default()
                };
            }
            UiToClient::CloseScreen { session } => {
                assert_eq!(self.session, Some(session));
                *self = Self::default();
            }
            UiToClient::ListShown { session, list, .. } => {
                assert_eq!(self.session, Some(session));
                self.lists.insert(list, BTreeMap::new());
                self.loaded.remove(&list);
            }
            UiToClient::ListRows {
                session,
                list,
                loaded,
                rows,
            } => {
                assert_eq!(self.session, Some(session));
                let held = self.lists.get_mut(&list).expect("shown first");
                for row in rows.read().expect("rows") {
                    let [ScreenValue::Number(price)] = *row.says.columns.as_slice() else {
                        panic!("a price alone");
                    };
                    held.insert(row.number.0, (row.says.refused, price));
                }
                if loaded {
                    self.loaded.insert(list);
                }
            }
            UiToClient::ListGone {
                session,
                list,
                rows,
            } => {
                assert_eq!(self.session, Some(session));
                let held = self.lists.get_mut(&list).expect("shown first");
                for row in rows.as_slice() {
                    held.remove(&row.0);
                }
            }
            UiToClient::ScreenInput { now, .. } => {
                let InputValue::Row(row) = now else {
                    panic!("the only input is a row");
                };
                self.chosen = row.map(|row| row.0);
            }
            UiToClient::ScreenOffer { offer, .. } => self.offer = offer,
            other => panic!("not told here: {other:?}"),
        }
    }

    fn offers(&self) -> Vec<(Option<u8>, i32)> {
        let offers = self.lists.get(&OFFERS);
        offers
            .into_iter()
            .flat_map(BTreeMap::values)
            .copied()
            .collect()
    }
}

struct Player {
    id: PlayerId,
    session: ScreenSession,
    client: Client,
}

impl Player {
    /// Who opens the screen, which shows the source.
    fn opens(server: &Server) -> Self {
        let mut player = Self {
            id: player(1),
            session: ScreenSession::default(),
            client: Client::default(),
        };
        player.session.open(SCREEN);
        player.shows(server, WARES, OFFERS);
        player
    }

    fn shows(&mut self, server: &Server, source: (&str, &str), list: u8) {
        self.session
            .show_list(&server.lists, self.id, source, list)
            .expect("shown");
    }

    /// The number of the row of that id, as the server knows it.
    fn number(&self, server: &Server, id: &str) -> u64 {
        let shown = self.session.shown.get(&OFFERS).expect("shown");
        server.lists.number(&shown.looking, id).expect("there")
    }

    fn chooses(&mut self, server: &Server, row: u64) -> Taken {
        let row = InputValue::Row(Some(RowNumber(row)));
        self.session.give(server.on(), OFFER, &row)
    }

    fn buys(&mut self, server: &Server, offer: Option<u32>) -> bool {
        let offer = offer.expect("an offer");
        self.session.confirm(server.on(), BUY, offer)
    }
}

/// What a client puts together of the messages is the source, as it loads and as it changes.
#[test]
fn the_messages_say_what_the_source_holds() {
    let mut server = Server::new(2_500);
    let mut player = Player::opens(&server);
    assert!(server.tick(&mut player) > 0);
    let held = player.client.offers().len();
    assert!((1..2_500).contains(&held), "some at once: {held}");
    server.load(&mut player);
    assert_eq!(player.client.offers(), vec![(None, 5); 2_500]);

    let before = player.client.messages;
    assert_eq!(server.tick(&mut player), 0);
    assert_eq!(player.client.messages, before, "nothing changed");
    server.lists.set(WARES, vec![row(3, 9, Some(0))]).unwrap();
    server.tick(&mut player);
    assert_eq!(player.client.messages, before + 1);
    assert_eq!(
        player.client.offers()[2..5],
        [(None, 5), (Some(0), 9), (None, 5)]
    );

    // More of them than a message takes.
    let ids: Vec<String> = (0..MAX_GONE_ROWS + 1).map(|id| id.to_string()).collect();
    server
        .lists
        .remove(WARES, ids.iter().map(String::as_str))
        .unwrap();
    server.tick(&mut player);
    assert_eq!(player.client.offers().len(), 2_500 - ids.len());
}

/// What it shows already goes on: a script may say it again at each tick.
#[test]
fn a_source_shown_again_does_not_start_again() {
    let mut server = Server::new(3);
    let mut player = Player::opens(&server);
    server.load(&mut player);
    let before = player.client.messages;
    player.shows(&server, WARES, OFFERS);
    server.tick(&mut player);
    assert_eq!(player.client.messages, before);
}

#[test]
fn a_row_is_bought_as_it_reads() {
    let mut server = Server::new(3);
    let mut player = Player::opens(&server);
    server.load(&mut player);
    assert_eq!(player.client.offer, None, "nothing is chosen");
    let row_0 = player.number(&server, "0");
    assert_eq!(player.chooses(&server, row_0), Taken::New);
    server.tick(&mut player);
    assert_eq!(player.client.chosen, Some(row_0));
    let first = player.client.offer;
    // Another row changes nothing of it.
    server.lists.set(WARES, rows(1..2, 7)).unwrap();
    server.tick(&mut player);
    assert_eq!(player.client.offer, first);

    // Another price: the press that crosses it buys nothing.
    server.lists.set(WARES, rows(0..1, 6)).unwrap();
    assert!(!player.buys(&server, first));
    server.tick(&mut player);
    assert_eq!(player.client.offers()[0], (None, 6));
    let second = player.client.offer;
    assert_ne!(second, first);
    assert!(player.buys(&server, second));
    assert!(!player.buys(&server, second), "a second press");
    server.tick(&mut player);

    // Sold out in the tick of the press: it stays chosen, and there is no offer.
    let third = player.client.offer;
    server.lists.set(WARES, vec![row(0, 6, Some(0))]).unwrap();
    assert!(!player.buys(&server, third));
    assert_eq!(player.chooses(&server, row_0), Taken::No);
    server.tick(&mut player);
    assert_eq!(
        (player.client.chosen, player.client.offer),
        (Some(row_0), None)
    );
    server.lists.set(WARES, rows(0..1, 6)).unwrap();
    server.tick(&mut player);
    assert!(
        player
            .client
            .offer
            .is_some_and(|offer| Some(offer) != third)
    );
}

/// However the row goes, in the tick of a press: nothing is bought, nor chosen, nor is a late choice of it taken.
#[test]
fn a_row_that_is_gone_is_neither_chosen_nor_bought() {
    let ways: [(&str, fn(&mut Server, &mut Player)); 6] = [
        ("removed", |server, _| {
            server.lists.remove(WARES, ["0"]).unwrap();
        }),
        ("made again with the same id", |server, _| {
            server.lists.remove(WARES, ["0"]).unwrap();
            server.lists.set(WARES, rows(0..1, 5)).unwrap();
        }),
        ("no longer for them", |server, player| {
            server.lists.allow(WARES, player.id, false).unwrap();
        }),
        ("the source dropped", |server, _| {
            assert!(server.lists.drop_source(PACK, "wares"));
        }),
        ("the source made again", |server, player| {
            server.fill(WARES, OFFERS, 3);
            player.shows(server, WARES, OFFERS);
        }),
        ("another source shown", |server, player| {
            server.fill(OTHERS, OFFERS, 3);
            player.shows(server, OTHERS, OFFERS);
        }),
    ];
    for (how, goes) in ways {
        let mut server = Server::new(3);
        let mut player = Player::opens(&server);
        server.load(&mut player);
        let old = player.number(&server, "0");
        player.chooses(&server, old);
        server.tick(&mut player);
        let offer = player.client.offer;
        let by_id = [Held::Row(Some("0".to_owned()))];
        assert_eq!(player.session.inputs(server.on()), by_id);
        goes(&mut server, &mut player);
        assert!(!player.buys(&server, offer), "{how}");
        assert_eq!(player.chooses(&server, old), Taken::No, "{how}");
        let held = player.session.input(server.on().definition, OFFER);
        assert_eq!(held, Some(InputValue::Row(None)), "{how}");
        assert_eq!(
            player.session.inputs(server.on()),
            [Held::Row(None)],
            "{how}"
        );
        server.tick(&mut player);
        server.load(&mut player);
        assert_eq!(
            (player.client.chosen, player.client.offer),
            (None, None),
            "{how}"
        );
    }
}

/// A row still on its way may be chosen, but commits to nothing before it is read.
#[test]
fn an_offer_waits_for_its_row_to_be_told() {
    let mut server = Server::new(MAX_ROWS);
    let mut player = Player::opens(&server);
    let last = player.number(&server, &(MAX_ROWS - 1).to_string());
    assert_eq!(player.chooses(&server, last), Taken::New);
    assert_eq!(player.chooses(&server, last + 1), Taken::No, "never given");
    server.tick(&mut player);
    assert_eq!(
        (player.client.chosen, player.client.offer),
        (Some(last), None)
    );
    server.load(&mut player);
    assert!(player.client.offer.is_some());
}

/// Closed or opened again half way, all in one tick: nothing of the session before is told, and the list comes whole.
#[test]
fn a_loading_cut_short_goes_with_its_screen() {
    let mut server = Server::new(2_000);
    let mut player = Player::opens(&server);
    server.tick(&mut player);
    assert!(!player.client.loaded.contains(&OFFERS));
    let closed = player.session.current().is_some() && player.session.dismiss();
    assert!(closed && !player.session.shows_lists());
    player.session.open(SCREEN);
    player.shows(&server, WARES, OFFERS);
    server.load(&mut player);
    assert_eq!(player.client.offers().len(), 2_000);

    assert!(player.session.dismiss());
    assert_eq!(server.tick(&mut player), 0);
    assert!(player.client.lists.is_empty());
}

#[test]
fn a_source_is_shown_to_those_it_is_for_alone() {
    let server = Server::new(3);
    let mut session = ScreenSession::default();
    let show = |session: &mut ScreenSession, who, list| {
        session.show_list(&server.lists, player(who), WARES, list)
    };
    assert_eq!(show(&mut session, 1, OFFERS), Err(Refused::NoScreen));
    session.open(SCREEN);
    assert_eq!(show(&mut session, 3, OFFERS), Err(Refused::NotForThem));
    assert_eq!(show(&mut session, 1, MORE), Err(Refused::OtherList));
    assert!(!session.shows_lists());
}

/// The lists of one screen share what its player may be sent in a tick.
#[test]
fn two_lists_of_a_screen_come_together_within_one_share() {
    let mut server = Server::new(1_000);
    server.fill(OTHERS, MORE, 1_000);
    let mut player = Player::opens(&server);
    player.shows(&server, OTHERS, MORE);
    let bytes = server.tick(&mut player);
    assert!((1..=EACH).contains(&bytes), "{bytes}");
    let both = [OFFERS, MORE].map(|list| player.client.lists[&list].len());
    assert!(both.into_iter().all(|rows| rows > 0), "{both:?}");
    server.load(&mut player);
}
