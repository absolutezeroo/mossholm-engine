use super::*;

const PACK: &str = "ns";
const WARES: (&str, &str) = (PACK, "wares");
const OF: ListOf = (3, 0);
/// The bytes that may be sent in a tick.
#[derive(Clone, Copy)]
struct Budget {
    /// To each who looks.
    each: usize,
    all: usize,
}

/// What a tick of the server sends.
const BUDGET: Budget = Budget {
    each: 4_800,
    all: 256 * 1024,
};

fn player(number: u32) -> PlayerId {
    PlayerId::new(number).expect("not 0")
}

fn row(id: impl ToString, says: impl ToString) -> NewRow {
    NewRow {
        id: id.to_string(),
        refused: false,
        body: says.to_string().into_bytes().into(),
    }
}

fn rows(ids: std::ops::Range<usize>, says: &str) -> Vec<NewRow> {
    ids.map(|id| row(id, format!("{id} {says}"))).collect()
}

fn lists(rows: Vec<NewRow>) -> Lists {
    let mut lists = Lists::default();
    lists.create(WARES, OF, Audience::Everyone).expect("made");
    fill(&mut lists, WARES, &rows).expect("set");
    lists
}

/// Sets any number of rows, in as many ticks as it takes, in which nobody is told anything.
fn fill(lists: &mut Lists, name: (&str, &str), rows: &[NewRow]) -> Result<(), Refused> {
    for part in rows.chunks(MAX_CHANGES) {
        lists.set(name, part.to_vec())?;
        lists.deliver(&mut [], BUDGET.all, |_, _| {});
    }
    Ok(())
}

/// A player who looks, and what its client holds of what it was told.
struct Client {
    looking: Looking,
    rows: BTreeMap<u64, String>,
    loaded: bool,
    /// Rows received, whether new or not.
    received: usize,
}

impl Client {
    fn opens(lists: &Lists, number: u32) -> Self {
        Self {
            looking: lists.show(WARES, OF, player(number)).expect("shown"),
            rows: BTreeMap::new(),
            loaded: false,
            received: 0,
        }
    }

    fn hears(&mut self, told: &Told<'_>) {
        if told.anew {
            self.rows.clear();
            self.loaded = false;
        }
        for number in &told.gone {
            self.rows.remove(number);
        }
        for (number, says) in &told.rows {
            let says = String::from_utf8(says.to_vec()).expect("a text");
            self.rows.insert(*number, says);
        }
        self.received += told.rows.len();
        self.loaded |= told.loaded;
    }

    fn says(&self) -> Vec<&str> {
        self.rows.values().map(String::as_str).collect()
    }
}

/// A tick, which keeps within `budget`: the bytes told, as they are counted.
fn tick(lists: &mut Lists, clients: &mut [Client], budget: Budget) -> usize {
    let mut looking: Vec<Looking> = clients.iter().map(|client| client.looking).collect();
    let mut all: Vec<_> = looking.iter_mut().map(|one| (budget.each, one)).collect();
    let mut bytes = 0;
    lists.deliver(&mut all, budget.all, |at, told| {
        let rows = told.rows.iter().map(|(_, says)| says.len() + ROW_OVERHEAD);
        let own = rows.sum::<usize>() + told.gone.len() * GONE_BYTES;
        assert!(own <= budget.each);
        bytes += own;
        clients[at].hears(&told);
    });
    for (client, looking) in clients.iter_mut().zip(looking) {
        client.looking = looking;
    }
    assert!(bytes <= budget.all, "{bytes}");
    bytes
}

fn ticks_until(
    lists: &mut Lists,
    clients: &mut [Client],
    done: impl Fn(&[Client]) -> bool,
) -> usize {
    for ticks in 0..10_000 {
        if done(clients) {
            return ticks;
        }
        tick(lists, clients, BUDGET);
    }
    panic!("never done");
}

fn all_loaded(clients: &[Client]) -> bool {
    clients.iter().all(|client| client.loaded)
}

#[test]
fn a_list_of_any_length_comes_whole_and_once() {
    for count in [0, 1, 32, 33, 1_000, MAX_ROWS] {
        let mut lists = lists(rows(0..count, "as it is"));
        let mut clients = [Client::opens(&lists, 1)];
        tick(&mut lists, &mut clients, BUDGET);
        assert_eq!(clients[0].rows.is_empty(), count == 0, "read at once");
        ticks_until(&mut lists, &mut clients, all_loaded);
        let [client] = &clients;
        assert_eq!((client.rows.len(), client.received), (count, count));
        let first = client.says().first().map(|says| (*says).to_owned());
        assert_eq!(first, (count > 0).then(|| "0 as it is".to_owned()));
        assert_eq!(tick(&mut lists, &mut clients, BUDGET), 0, "nothing more");
    }
}

/// Several changes of a row in a tick are one, and the rows that did not change are not sent again.
#[test]
fn only_what_changed_is_told_and_once() {
    let mut lists = lists(rows(0..1_000, "a"));
    let mut clients = [1, 2, 3].map(|number| Client::opens(&lists, number));
    ticks_until(&mut lists, &mut clients, all_loaded);
    for says in ["b", "c", "d"] {
        lists.set(WARES, rows(500..501, says)).unwrap();
    }
    lists.set(WARES, rows(0..10, "a")).unwrap();
    tick(&mut lists, &mut clients, BUDGET);
    for client in &clients {
        assert_eq!(client.received, 1_001);
        assert_eq!(client.says()[500], "500 d");
    }
    lists.remove(WARES, ["500", "501", "gone"]).unwrap();
    tick(&mut lists, &mut clients, BUDGET);
    for client in &clients {
        assert_eq!((client.rows.len(), client.received), (998, 1_001));
    }
    assert_eq!(tick(&mut lists, &mut clients, BUDGET), 0);
}

/// Every row changes at every tick, more than can be sent: a loading ends, and the last rows have their turn as the
/// first do.
#[test]
fn each_row_has_its_turn_however_fast_they_change() {
    let mut lists = lists(rows(0..1_000, "0"));
    let mut clients = [Client::opens(&lists, 1)];
    let mut last_told = (String::new(), String::new());
    let mut moved = 0;
    for now in 1..200 {
        lists.set(WARES, rows(0..1_000, &now.to_string())).unwrap();
        tick(&mut lists, &mut clients, BUDGET);
        let says = clients[0].says();
        let ends = (says[0].to_owned(), says[says.len() - 1].to_owned());
        if clients[0].loaded && ends.0 != last_told.0 && ends.1 != last_told.1 {
            moved += 1;
            last_told = ends;
        }
    }
    assert!(clients[0].loaded);
    assert!(moved > 5, "{moved}");
    ticks_until(&mut lists, &mut clients, |clients| {
        clients[0].says().iter().all(|says| says.ends_with(" 199"))
    });
}

/// Whatever is done to a source while it is told, all who look end up holding what it holds.
#[test]
fn all_end_up_with_what_the_source_holds() {
    let mut lists = lists(rows(0..700, "a"));
    let mut clients = Vec::new();
    // Any numbers do: each step takes others.
    for step in 0..120_usize {
        if step % 10 == 0 {
            clients.push(Client::opens(&lists, u32::try_from(step + 1).unwrap()));
        }
        let from = step * 97 % 900;
        lists
            .set(WARES, rows(from..from + step % 60, &step.to_string()))
            .unwrap();
        let ids: Vec<String> = (0..step % 23)
            .map(|id| (id * 31 % 900).to_string())
            .collect();
        lists.remove(WARES, ids.iter().map(String::as_str)).unwrap();
        tick(&mut lists, &mut clients, BUDGET);
    }
    ticks_until(&mut lists, &mut clients, all_loaded);
    for _ in 0..20 {
        tick(&mut lists, &mut clients, BUDGET);
    }
    let held: BTreeMap<u64, String> = (lists.sources.values().next().unwrap().rows.iter())
        .map(|(&number, row)| (number, String::from_utf8(row.is.body.to_vec()).unwrap()))
        .collect();
    for client in &clients {
        assert_eq!(client.rows, held);
    }
}

/// A row made again with the same id is another row, and so is that of a source made again: what named the one before
/// names nothing.
#[test]
fn an_old_number_is_never_another_row() {
    let mut lists = lists(rows(0..3, "a"));
    let mut clients = [Client::opens(&lists, 1)];
    tick(&mut lists, &mut clients, BUDGET);
    let looking = clients[0].looking;
    let old = lists.number(&looking, "1").unwrap();
    assert_eq!(lists.row(&looking, old), Some("1"));
    let stood = lists.stands(&looking, old).expect("told as it is");

    lists.remove(WARES, ["1"]).unwrap();
    lists.set(WARES, rows(1..2, "a")).unwrap();
    assert_eq!(lists.row(&looking, old), None);
    assert!(!lists.may_choose(&looking, old));
    assert_eq!(lists.stands(&looking, old), None);
    let new = lists.number(&looking, "1").unwrap();
    assert!(new > old);
    assert_ne!(lists.stands(&looking, new), Some(stood));

    lists.create(WARES, OF, Audience::Everyone).unwrap();
    lists.set(WARES, rows(0..3, "a")).unwrap();
    assert_eq!(
        lists.number(&looking, "1"),
        None,
        "it looks at the one before"
    );
    let again = lists.show(WARES, OF, player(1)).unwrap();
    for number in [old, new] {
        assert_eq!(lists.row(&again, number), None);
    }
}

/// An offer is of a row as its player reads it: none before it was told, another when it changes.
#[test]
fn a_row_stands_only_as_it_was_told() {
    let mut lists = lists(rows(0..MAX_ROWS, "a"));
    let mut clients = [Client::opens(&lists, 1)];
    let number = |lists: &Lists, client: &Client, id: &str| {
        lists.number(&client.looking, id).expect("there")
    };
    let (first, last) = (
        number(&lists, &clients[0], "0"),
        number(&lists, &clients[0], "4999"),
    );
    assert_eq!(lists.stands(&clients[0].looking, first), None);
    tick(&mut lists, &mut clients, BUDGET);
    let before = lists.stands(&clients[0].looking, first);
    assert!(before.is_some(), "told, though the rest is still to come");
    assert_eq!(lists.stands(&clients[0].looking, last), None);
    assert!(lists.may_choose(&clients[0].looking, last));

    // Changed: nothing stands until it is told, then something else does.
    lists.set(WARES, rows(0..1, "b")).unwrap();
    assert_eq!(lists.stands(&clients[0].looking, first), None);
    ticks_until(&mut lists, &mut clients, all_loaded);
    tick(&mut lists, &mut clients, BUDGET);
    let after = lists.stands(&clients[0].looking, first);
    assert!(after.is_some() && after != before);
    assert_eq!(clients[0].says()[0], "0 b");

    let refused = NewRow {
        refused: true,
        ..row(0, "0 b")
    };
    lists.set(WARES, vec![refused]).unwrap();
    tick(&mut lists, &mut clients, BUDGET);
    assert!(!lists.may_choose(&clients[0].looking, first));
    assert_eq!(lists.stands(&clients[0].looking, first), None);
}

/// Private to one, or for a set that changes: nothing is shown to another, and who is forbidden while looking holds
/// nothing more.
#[test]
fn a_source_is_told_to_those_it_is_for_alone() {
    let mut lists = Lists::default();
    let two = Audience::Only([player(1), player(2)].into());
    lists.create(WARES, OF, two).unwrap();
    lists.set(WARES, rows(0..3, "a")).unwrap();
    assert_eq!(
        lists.show(WARES, OF, player(3)).unwrap_err(),
        Refused::NotForThem
    );
    let mut clients = [1, 2].map(|number| Client::opens(&lists, number));
    tick(&mut lists, &mut clients, BUDGET);
    let first = lists.number(&clients[1].looking, "0").unwrap();
    assert!(lists.stands(&clients[1].looking, first).is_some());

    lists.allow(WARES, player(2), false).unwrap();
    // In the tick of the change, before anything is told.
    assert_eq!(lists.stands(&clients[1].looking, first), None);
    assert!(!lists.may_choose(&clients[1].looking, first));
    lists.set(WARES, rows(0..3, "b")).unwrap();
    tick(&mut lists, &mut clients, BUDGET);
    assert_eq!(clients.each_ref().map(|client| client.rows.len()), [3, 0]);
    assert_eq!(clients[1].received, 3, "none of those set since");
    assert_eq!(tick(&mut lists, &mut clients, BUDGET), 0);

    // Allowed again, it is shown again: it does not come back by itself.
    lists.allow(WARES, player(2), true).unwrap();
    assert_eq!(tick(&mut lists, &mut clients, BUDGET), 0);
    clients[1] = Client::opens(&lists, 2);
    tick(&mut lists, &mut clients, BUDGET);
    assert_eq!(clients[1].says(), ["0 b", "1 b", "2 b"]);

    lists.create(WARES, OF, Audience::Everyone).unwrap();
    let everyone = lists.allow(WARES, player(1), false);
    assert_eq!(everyone, Err(Refused::ForEveryone));
}

/// However a loading ends early, the next opening starts from nothing and ends with all there is.
#[test]
fn a_loading_cut_short_leaves_nothing_behind() {
    let mut lists = lists(rows(0..2_000, "a"));
    let mut clients = [Client::opens(&lists, 1)];
    tick(&mut lists, &mut clients, BUDGET);
    assert!(!clients[0].loaded);
    // Closed, and opened again.
    clients[0] = Client::opens(&lists, 1);
    ticks_until(&mut lists, &mut clients, all_loaded);
    assert_eq!(clients[0].rows.len(), 2_000);

    // The source goes half way: an empty list, whole, and nothing after it.
    for drop in [
        |lists: &mut Lists| assert!(lists.drop_source(PACK, "wares")),
        |lists: &mut Lists| lists.drop_pack(PACK),
    ] {
        clients[0] = Client::opens(&lists, 1);
        tick(&mut lists, &mut clients, BUDGET);
        drop(&mut lists);
        tick(&mut lists, &mut clients, BUDGET);
        assert!(clients[0].loaded && clients[0].rows.is_empty());
        assert_eq!(tick(&mut lists, &mut clients, BUDGET), 0);
        assert_eq!(
            lists.show(WARES, OF, player(1)).unwrap_err(),
            Refused::NoSource
        );
        lists.create(WARES, OF, Audience::Everyone).unwrap();
        fill(&mut lists, WARES, &rows(0..2_000, "a")).unwrap();
    }
}

/// More rows removed than are remembered while a player waits: it starts again, and holds none that is gone.
#[test]
fn who_is_too_late_starts_again() {
    let mut lists = lists(rows(0..100, "a"));
    let mut clients = [Client::opens(&lists, 1)];
    tick(&mut lists, &mut clients, BUDGET);
    for round in 0..3 {
        fill(&mut lists, WARES, &rows(100..4_000, &round.to_string())).unwrap();
        let ids: Vec<String> = (50..4_000).map(|id| id.to_string()).collect();
        for part in ids.chunks(MAX_CHANGES) {
            lists
                .remove(WARES, part.iter().map(String::as_str))
                .unwrap();
            lists.deliver(&mut [], BUDGET.all, |_, _| {});
        }
    }
    ticks_until(&mut lists, &mut clients, |clients| {
        clients[0].rows.len() == 50
    });
    assert_eq!(clients[0].received, 150, "all of them, from the first");
    let source = lists.sources.values().next().unwrap();
    assert_eq!(source.gone.len(), MAX_CHANGES, "more than its rows");
}

/// Past a bound nothing of the command is done.
#[test]
fn what_is_past_a_bound_is_refused_whole() {
    let mut lists = lists(rows(0..2, "a"));
    let looking = lists.show(WARES, OF, player(1)).unwrap();
    let large = "x".repeat(MAX_ROW_BYTES);
    for (wrong, why) in [
        (vec![row(9, "a"), row(9, "b")], Refused::Twice),
        (vec![row(9, format!("{large}x"))], Refused::RowTooLarge),
        (rows(9..10 + MAX_CHANGES, "a"), Refused::TooManyChanges),
    ] {
        assert_eq!(lists.set(WARES, wrong), Err(why));
        assert_eq!(lists.number(&looking, "9"), None);
    }
    let full = |lists: &mut Lists, name: &str, count: usize| {
        lists.create((PACK, name), OF, Audience::Everyone).unwrap();
        let rows: Vec<NewRow> = (0..count).map(|id| row(id, &large)).collect();
        fill(lists, (PACK, name), &rows)
    };
    assert_eq!(full(&mut lists, "a", 4_050), Err(Refused::SourceTooLarge));
    assert!(lists.drop_source(PACK, "a"));
    for source in 0..8 {
        let done = full(&mut lists, &source.to_string(), 4_000);
        assert_eq!(done, Ok(()), "{source}");
    }
    assert_eq!(full(&mut lists, "a", 4_000), Err(Refused::PackTooLarge));
    // What is dropped, removed or made smaller makes room.
    assert!(lists.drop_source(PACK, "0"));
    assert_eq!(full(&mut lists, "a", 4_000), Ok(()));
    fill(&mut lists, (PACK, "1"), &rows(0..4_000, "a")).unwrap();
    assert_eq!(full(&mut lists, "b", 3_000), Ok(()));

    let crowd = |count| Audience::Only((1..=count).map(player).collect());
    assert_eq!(
        lists.create(WARES, OF, crowd(1_025)),
        Err(Refused::TooManyPlayers)
    );
    lists.create(WARES, OF, crowd(1_024)).unwrap();
    assert_eq!(
        lists.allow(WARES, player(2_000), true),
        Err(Refused::TooManyPlayers)
    );
    assert_eq!(
        lists.show(WARES, (3, 1), player(1)).unwrap_err(),
        Refused::OtherList
    );
    lists.create(WARES, OF, Audience::Everyone).unwrap();
    let too_many = fill(&mut lists, WARES, &rows(0..MAX_ROWS + 1, "a"));
    assert_eq!(too_many, Err(Refused::TooManyRows));
    let mut other = Lists::default();
    for source in 0..MAX_SOURCES {
        let name = source.to_string();
        other.create((PACK, &name), OF, Audience::Everyone).unwrap();
    }
    let more = other.create((PACK, "more"), OF, Audience::Everyone);
    assert_eq!(more, Err(Refused::TooManySources));
    other.create((PACK, "7"), OF, Audience::Everyone).unwrap();
    other
        .create(("other", "7"), OF, Audience::Everyone)
        .unwrap();
}

/// Rows that say nothing take memory too: they are counted, and those removed are not remembered for ever.
#[test]
fn the_smallest_rows_of_a_pack_are_bounded_too() {
    let mut lists = Lists::default();
    let small: Vec<NewRow> = (0..MAX_ROWS).map(|id| row(id, "")).collect();
    let names: Vec<String> = (0..=MAX_PACK_ROWS / MAX_ROWS)
        .map(|n| n.to_string())
        .collect();
    for name in &names {
        lists.create((PACK, name), OF, Audience::Everyone).unwrap();
    }
    let (last, full) = names.split_last().unwrap();
    for name in full {
        fill(&mut lists, (PACK, name), &small).unwrap();
    }
    let one = || vec![row("one", "")];
    let refused = Err(Refused::TooManyInPack);
    assert_eq!(lists.set((PACK, last), one()), refused);
    lists
        .set((PACK, &full[0]), vec![row(0, "a")])
        .expect("in place of one");
    lists.remove((PACK, &full[0]), ["1", "1"]).unwrap();
    lists
        .set((PACK, last), one())
        .expect("the place of the one removed");
    assert_eq!(lists.set((PACK, last), vec![row(2, "")]), refused);
    assert!(lists.drop_source(PACK, &full[1]));
    lists
        .set((PACK, last), vec![row(2, "")])
        .expect("room again");

    // Set and removed again and again: what is remembered of them does not grow.
    let mut lists = Lists::default();
    lists.create(WARES, OF, Audience::Everyone).unwrap();
    for _ in 0..5 {
        fill(&mut lists, WARES, &small[..MAX_CHANGES]).unwrap();
        let ids = small[..MAX_CHANGES].iter().map(|row| row.id.as_str());
        lists.remove(WARES, ids).unwrap();
        lists.deliver(&mut [], BUDGET.all, |_, _| {});
    }
    let source = lists.sources.values().next().unwrap();
    assert_eq!((source.rows.len(), source.gone.len()), (0, MAX_CHANGES));
    assert_eq!(lists.held.get(PACK), Some(&Held::default()));
}

/// Each pack has its own count of changes, over all its sources, whatever it does with them; it starts again at the next
/// tick, or as its scripts are read again.
#[test]
fn a_pack_changes_so_many_rows_in_a_tick() {
    let mut lists = lists(rows(0..10, "a"));
    let more = (PACK, "more");
    lists.create(more, OF, Audience::Everyone).unwrap();
    lists.remove(WARES, ["0", "1"]).unwrap();
    lists
        .set(more, rows(0..MAX_CHANGES - 3, "a"))
        .expect("one short of it");
    let refused = Err(Refused::TooManyChanges);
    assert_eq!(lists.set(WARES, rows(2..4, "b")), refused);
    assert_eq!(lists.remove(WARES, ["2", "3"]), refused);
    lists.create(more, OF, Audience::Everyone).unwrap();
    assert_eq!(lists.set(more, rows(0..2, "a")), refused);
    lists.remove(WARES, ["2"]).expect("the last one");
    assert_eq!(lists.remove(WARES, ["3"]), refused);

    let other = ("other", "wares");
    lists.create(other, OF, Audience::Everyone).unwrap();
    lists.set(other, rows(0..MAX_CHANGES, "a")).unwrap();

    tick(&mut lists, &mut [], BUDGET);
    lists.set(WARES, rows(0..MAX_CHANGES, "b")).unwrap();
    lists.drop_pack(PACK);
    lists.create(WARES, OF, Audience::Everyone).unwrap();
    lists.set(WARES, rows(0..MAX_CHANGES, "b")).unwrap();
}

/// Many load at once, and one row changes at each tick: who has loaded is told of it at once, the loadings all go on
/// within what the server may send.
#[test]
fn the_loadings_of_many_share_what_there_is() {
    let mut lists = lists(rows(0..1_000, "a"));
    let mut clients = vec![Client::opens(&lists, 1)];
    ticks_until(&mut lists, &mut clients, all_loaded);
    clients.extend((2..=500).map(|number| Client::opens(&lists, number)));
    let budget = Budget {
        all: 64 * 1024,
        ..BUDGET
    };
    let mut ticks = 0;
    while !all_loaded(&clients) {
        ticks += 1;
        assert!(ticks < 2_000, "never done");
        lists.set(WARES, rows(0..1, &ticks.to_string())).unwrap();
        tick(&mut lists, &mut clients, budget);
        assert_eq!(clients[0].says()[0], format!("0 {ticks}"));
        if ticks == 100 {
            assert!(clients.iter().all(|client| !client.rows.is_empty()));
        }
    }
}

/// The server's part of the lists: `cargo test -p game_server --profile profiling --lib measure_the_lists -- --ignored
/// --nocapture`, with the machine idle.
#[test]
#[ignore = "measurement: run it by hand, with --nocapture"]
fn measure_the_lists_told_to_many_players() {
    const TICKS: usize = 300;
    let says = |now: usize| format!("{now:-<30}");
    println!("players | rows changed a tick | bytes a tick | p50 us | p95 us | longest us");
    for players in [100, 500] {
        for changed in [0, 1, 50, MAX_CHANGES] {
            let mut lists = lists(rows(0..MAX_ROWS, &says(0)));
            let mut looking: Vec<Looking> = (1..=players)
                .map(|number| lists.show(WARES, OF, player(number)).unwrap())
                .collect();
            let deliver = |lists: &mut Lists, looking: &mut [Looking]| {
                let mut all: Vec<_> = (looking.iter_mut()).map(|one| (BUDGET.each, one)).collect();
                let mut bytes = 0;
                lists.deliver(&mut all, BUDGET.all, |_, told| {
                    bytes += told.rows.iter().map(|(_, says)| says.len()).sum::<usize>();
                });
                bytes
            };
            let report = |what: &str, mut times: Vec<u128>, bytes: usize| {
                times.sort_unstable();
                let at = |part: usize| times[(times.len() - 1) * part / 100];
                let mean = bytes / times.len();
                println!(
                    "{players} | {what} | {mean} | {} | {} | {}",
                    at(50),
                    at(95),
                    at(100)
                );
            };
            let (mut times, mut bytes) = (Vec::new(), 0);
            while looking.iter().any(|one| !one.reading.loaded) {
                let start = std::time::Instant::now();
                bytes += deliver(&mut lists, &mut looking);
                times.push(start.elapsed().as_micros());
            }
            if changed == 0 {
                report("all loading", times, bytes);
            }
            let (mut times, mut bytes) = (Vec::new(), 0);
            for now in 1..=TICKS {
                let rows = rows(0..changed, &says(now));
                let start = std::time::Instant::now();
                lists.set(WARES, rows).unwrap();
                bytes += deliver(&mut lists, &mut looking);
                // Each presses for a row in the tick of the change.
                for one in &looking {
                    let number = lists.number(one, "7").unwrap();
                    std::hint::black_box(lists.stands(one, number));
                }
                times.push(start.elapsed().as_micros());
            }
            report(&changed.to_string(), times, bytes);
        }
    }
}
