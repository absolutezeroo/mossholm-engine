//! Things made and grids given back at the worst moments: an inventory with room for less than was asked, a hopper that
//! empties the chest somebody else takes from, the last use of a tool, a grid closed or cut off with stacks in it. In the
//! end each item is in the world's file as many times as it must be, and still is after a restart
//! (`docs/specs/playtesting.md`).

use game_content::recipes::{RecipeSource, RecipeTable, load_recipes};
use game_content::test_support as packs;
use game_protocol::{
    ClientIntent, FIRST_GRID_SLOT, MoveInput, RecipeStop, SlotAction, UiToClient, WorldToClient,
};
use game_server::{PackScript, insert_scripts};
use game_voxel::{BlockPos, SUB_BLOCK_UNITS, SubBlockPos};
use serde_json::json;

use crate::slots::here;
use crate::support::pair::{Pair, Who, all_of, floor, place_on, session};
use crate::support::{Case, Expected, Finding, Net, Received, Stage, hold_move, stored_stacks};

const CHEST: &str = "mossholm_survival:chest";
const HOPPER: &str = "mossholm_survival:hopper";
const LOG: &str = "mossholm_survival:oak_log";
const PLANKS: &str = "mossholm_survival:oak_planks";
/// What one log makes.
const PLANKS_OF_A_LOG: u16 = 4;
/// It never stacks: each fills a slot, and no recipe here takes it.
const FILLER: &str = "mossholm_survival:stone_pickaxe";
/// The slots of an inventory (`inventory_slots`).
const SLOTS: u16 = 36;

const TOOL: &str = "mossholm_survival:wooden_pickaxe";
const FULL_BOTTLE: &str = "mossholm_survival:honey_bottle";
const EMPTY_BOTTLE: &str = "mossholm_survival:glass_bottle";
const PRODUCT: &str = "mossholm_survival:amethyst_block";
/// A recipe of this test: no shipped one wears a tool nor leaves anything.
const TEST_RECIPE: &str = "mossholm_survival:test_last_use";

/// The most of the item `name` in one slot, and the uses it has, if it wears.
fn item(name: &str) -> (u16, Option<u16>) {
    let items = packs::shipped().items;
    let kind = items.get(items.id_of(name).unwrap()).unwrap();
    (kind.max_stack, kind.uses())
}

/// The number the wire gives to the recipe `name`.
fn number(recipes: &RecipeTable, name: &str) -> u16 {
    let place = (recipes.recipes().iter()).position(|recipe| recipe.name == name);
    u16::try_from(place.unwrap()).unwrap()
}

/// The shipped recipes and [`TEST_RECIPE`]: all the uses of a tool, and what a bottle held.
fn with_the_test_recipe() -> RecipeTable {
    let owned = |files: &[(&str, &str)]| -> Vec<(String, String)> {
        let files = files.iter();
        files
            .map(|&(name, text)| (name.to_owned(), text.to_owned()))
            .collect()
    };
    let uses = item(TOOL).1.unwrap();
    let recipe = format!(
        r#"(
            at: ["mossholm_survival:crafting"],
            takes: [
                (item: "{TOOL}", wears: {uses}),
                (item: "{FULL_BOTTLE}", leaves: "{EMPTY_BOTTLE}"),
            ],
            gives: [(item: "{PRODUCT}")],
            group: "things",
        )"#
    );
    let mut recipes = owned(&packs::GAME_RECIPE_FILES);
    recipes.push(("test_last_use.ron".to_owned(), recipe));
    let kinds = owned(&packs::GAME_RECIPE_KIND_FILES);
    let loaded = packs::shipped();
    let manifest = game_content::pack::parse_manifest(packs::GAME_MANIFEST).unwrap();
    let source = RecipeSource {
        dir: packs::GAME_DIR,
        manifest: &manifest,
        recipes: &recipes,
        kinds: &kinds,
    };
    load_recipes(&[source], &loaded, &packs::shipped_item_tags(&loaded)).unwrap()
}

/// How often a recipe was made and what stopped it, each time the client was told.
fn made(pair: &Pair<'_>, who: Who) -> Vec<(u16, Option<RecipeStop>)> {
    let ui = &pair.app(who).world().resource::<Received>().ui;
    let told = ui.iter().filter_map(|message| match message {
        UiToClient::RecipeMade { times, stop, .. } => Some((*times, *stop)),
        _ => None,
    });
    told.collect()
}

/// The host is given `count` of `item`.
fn give(pair: &mut Pair<'_>, item: &str, count: u16) {
    pair.command(&format!("give {item} {count}"));
}

/// The host opens its inventory, and lays what the recipe of that number takes in its grid, for `times` times.
fn lay(pair: &mut Pair<'_>, recipe: u16, times: u16) {
    let before = session(pair.app(Who::Host));
    pair.send(Who::Host, ClientIntent::OpenInventory);
    pair.until("the inventory is open", |pair| {
        let open = session(pair.app(Who::Host));
        open.is_some() && open != before
    });
    pair.send(
        Who::Host,
        ClientIntent::Slot(SlotAction::FillGrid { recipe, times }),
    );
    pair.until("the grid is filled", |pair| in_the_grid(pair) > 0);
}

/// Server: how many items lie in the grid of the host.
fn in_the_grid(pair: &mut Pair<'_>) -> u16 {
    let carried = pair.carried(Who::Host);
    let laid = carried.range(FIRST_GRID_SLOT..);
    laid.map(|(_, (_, count))| count.get()).sum()
}

fn craft(recipe: u16, times: u16) -> ClientIntent {
    ClientIntent::Slot(SlotAction::Craft {
        recipe,
        times,
        to: None,
    })
}

/// Ends the case unless the host was told, the last time, that the recipe was made so many times, stopped by that.
#[track_caller]
fn expect_made(pair: &mut Pair<'_>, item: &str, expected: (u16, Option<RecipeStop>)) {
    let found = made(pair, Who::Host).last().copied();
    let told = |(times, stop): (u16, Option<RecipeStop>)| json!({ "times": times, "stop": format!("{stop:?}") });
    let wrong = (found != Some(expected)).then(|| Finding {
        rule: "recipe.told",
        item: item.to_owned(),
        shape: "other",
        when: "as it was made".to_owned(),
        expected: told(expected),
        found: found.map_or(serde_json::Value::Null, told),
    });
    pair.case.judge(wrong);
}

/// The host leaves its inventory's screen.
fn close_inventory(pair: &mut Pair<'_>) {
    let session = session(pair.app(Who::Host)).unwrap();
    pair.send(Who::Host, ClientIntent::CloseScreen { session });
}

/// So many of each of these items in all, wherever they are.
fn in_all<const N: usize>(items: [(&'static str, u16); N]) -> [Expected<'static>; N] {
    items.map(|(item, total)| Expected {
        item,
        total: i64::from(total),
        place: None,
    })
}

/// Leaves the world, and looks at its file.
fn close(mut pair: Pair<'_>) {
    // A player held in place is looked for at each step, and it leaves.
    pair.net.hold = None;
    pair.close();
}

fn check(case: &mut Case, when: &str, expected: &[Expected<'_>]) {
    let stored = stored_stacks(&case.world_file());
    case.check_total(when, &stored, expected);
}

/// Every client reads what the server holds of its inventory.
fn settle(pair: &mut Pair<'_>) {
    pair.case.stage(Stage::Settle);
    pair.until("each client reads what is", Pair::agree);
}

/// The planks the host has at first, with room for what `times` logs make and no more.
fn planks_with_room_for(times: u16) -> u16 {
    item(PLANKS).0 - times * PLANKS_OF_A_LOG
}

/// Every slot of the host taken: logs, planks with room for three logs' worth, and fillers. Eight logs in its grid.
fn nearly_full(pair: &mut Pair<'_>, recipe: u16) {
    give(pair, LOG, 64);
    give(pair, PLANKS, planks_with_room_for(3));
    give(pair, FILLER, SLOTS - 2);
    lay(pair, recipe, 8);
}

/// Eight times asked, room for three: three logs go, twelve planks come, and the host is told what stopped it.
#[test]
fn as_many_are_made_as_there_is_room_for() {
    let mut case = Case::new(
        "craft::as_many_are_made_as_there_is_room_for",
        "CRAFT-01",
        "recipe.make",
        json!({ "asked": 8, "room": 3 }),
    );
    let recipe = number(&packs::shipped_recipes(), PLANKS);
    let expected = in_all([(LOG, 64 - 3), (PLANKS, item(PLANKS).0), (FILLER, SLOTS - 2)]);

    let mut pair = Pair::open(&mut case, None, |_| Vec::new());
    nearly_full(&mut pair, recipe);
    pair.case.stage(Stage::Play);
    pair.send(Who::Host, craft(recipe, 8));
    pair.until("the host is told what was made", |pair| {
        !made(pair, Who::Host).is_empty()
    });
    expect_made(&mut pair, PLANKS, (3, Some(RecipeStop::NoRoom)));
    // What was left in the grid has room again beside the other logs.
    close_inventory(&mut pair);
    pair.until("the grid is given back", |pair| in_the_grid(pair) == 0);
    settle(&mut pair);
    close(pair);
    check(&mut case, "once closed", &expected);

    let mut pair = Pair::open(&mut case, None, |_| Vec::new());
    settle(&mut pair);
    close(pair);
    check(&mut case, "opened and closed again", &expected);
}

/// A script hears what was made and how often, not how often it was asked.
#[test]
fn a_script_hears_how_often_a_recipe_was_made() {
    let mut case = Case::new(
        "craft::a_script_hears_how_often_a_recipe_was_made",
        "CRAFT-01",
        "recipe.heard",
        json!({ "asked": 8, "room": 3 }),
    );
    let recipe = number(&packs::shipped_recipes(), PLANKS);
    let expected = in_all([(LOG, 64 - 3), (PLANKS, item(PLANKS).0), (FILLER, SLOTS - 2)]);
    let script = PackScript {
        name: "ns:test".to_owned(),
        source: r#"items.on_crafted(function(event)
            players.tell(event.player, event.recipe .. " " .. event.times)
        end)"#
            .to_owned(),
        data_version: 0,
        realms: false,
    };

    let mut pair = Pair::open(&mut case, None, |net| {
        insert_scripts(&mut net.server, &[script], &[]);
        Vec::new()
    });
    nearly_full(&mut pair, recipe);
    pair.case.stage(Stage::Play);
    pair.send(Who::Host, craft(recipe, 8));
    let heard = format!("{PLANKS} 3");
    pair.until("the script tells what it heard", |pair| {
        let received = pair.app(Who::Host).world().resource::<Received>();
        (received.messages.iter()).any(
            |message| matches!(message, WorldToClient::Notice { text, .. } if text.as_str() == heard),
        )
    });
    close_inventory(&mut pair);
    pair.until("the grid is given back", |pair| in_the_grid(pair) == 0);
    settle(&mut pair);
    close(pair);
    check(&mut case, "once closed", &expected);
}

/// A script is asked once for all that would be made at once: refused, everything stays in the grid; allowed, it is
/// made as without it.
#[test]
fn a_script_refuses_a_recipe_before_anything_is_taken() {
    let mut case = Case::new(
        "craft::a_script_refuses_a_recipe_before_anything_is_taken",
        "CRAFT-01",
        "recipe.refused",
        json!({ "asked": 8, "room": 3 }),
    );
    let recipe = number(&packs::shipped_recipes(), PLANKS);
    let expected = in_all([(LOG, 64 - 3), (PLANKS, item(PLANKS).0), (FILLER, SLOTS - 2)]);
    let script = PackScript {
        name: "ns:test".to_owned(),
        source: format!(
            r#"local asked = 0
            items.on_crafting(function(event)
                assert(event.recipe == "{PLANKS}" and event.times == 3)
                asked += 1
                if asked == 1 then items.refuse("not yet") end
            end)"#
        ),
        data_version: 0,
        realms: false,
    };

    let mut pair = Pair::open(&mut case, None, |net| {
        insert_scripts(&mut net.server, &[script], &[]);
        Vec::new()
    });
    nearly_full(&mut pair, recipe);
    pair.case.stage(Stage::Play);
    pair.send(Who::Host, craft(recipe, 8));
    pair.until("the host is told that nothing was made", |pair| {
        made(pair, Who::Host).len() == 1
    });
    expect_made(&mut pair, PLANKS, (0, Some(RecipeStop::Refused)));
    assert_eq!(in_the_grid(&mut pair), 8, "nothing is taken");
    pair.send(Who::Host, craft(recipe, 8));
    pair.until("the host is told what was made", |pair| {
        made(pair, Who::Host).len() == 2
    });
    expect_made(&mut pair, PLANKS, (3, Some(RecipeStop::NoRoom)));
    close_inventory(&mut pair);
    pair.until("the grid is given back", |pair| in_the_grid(pair) == 0);
    settle(&mut pair);
    close(pair);
    check(&mut case, "once closed", &expected);
}

/// A chest over a hopper over a chest, from the lowest.
fn column(net: &mut Net) -> [BlockPos; 3] {
    let floor = floor(net, 3);
    let sink = place_on(net, 0, floor, CHEST);
    let hopper = place_on(net, 1, sink, HOPPER);
    [sink, hopper, place_on(net, 2, hopper, CHEST)]
}

/// The host makes what it can while a hopper empties the chest the guest takes from. What the guest asks on what it
/// read before the hopper took one more is refused whole; what it asks next it gets. After a restart the hopper goes on.
#[test]
fn a_hopper_and_two_players_share_what_there_is() {
    let mut case = Case::new(
        "craft::a_hopper_and_two_players_share_what_there_is",
        "CRAFT-01",
        "recipe.make",
        json!({ "asked": 8, "room": 3, "hopper": true }),
    );
    let recipe = number(&packs::shipped_recipes(), PLANKS);
    let logs = 2 * 64 - 3;
    let expected = in_all([(LOG, logs), (PLANKS, item(PLANKS).0), (FILLER, SLOTS - 2)]);

    let mut cells = None;
    let mut pair = Pair::open(&mut case, None, |net| cells.insert(column(net)).to_vec());
    let [sink, _, source] = cells.unwrap();
    give(&mut pair, LOG, 64);
    for who in Who::BOTH {
        pair.use_container(who, source, CHEST);
    }
    let put = all_of(pair.app(Who::Host), here(0), pair.there(Who::Host, 0));
    pair.send(Who::Host, put);
    pair.until("the logs are in the chest", |pair| {
        pair.shown(Who::Guest) > 0 && pair.carries(Who::Host, LOG) == 0
    });
    nearly_full(&mut pair, recipe);

    pair.case.stage(Stage::Play);
    let taken = |pair: &Pair<'_>| all_of(pair.app(Who::Guest), pair.there(Who::Guest, 0), here(0));
    let (stale, read) = (taken(&pair), pair.shown(Who::Guest));
    pair.until("the hopper took one more", |pair| {
        pair.shown(Who::Guest) < read
    });
    let wholes = pair.wholes(Who::Guest);
    pair.send(Who::Guest, stale);
    pair.send(Who::Host, craft(recipe, 8));
    pair.until(
        "the guest is refused and the host is told what was made",
        |pair| pair.wholes(Who::Guest) > wholes && !made(pair, Who::Host).is_empty(),
    );
    assert_eq!(pair.carries(Who::Guest, LOG), 0, "refused whole");
    expect_made(&mut pair, PLANKS, (3, Some(RecipeStop::NoRoom)));
    // Asked again on what it reads now, unless the hopper is quicker once more.
    for _ in 0..10 {
        let wholes = pair.wholes(Who::Guest);
        let asked = taken(&pair);
        pair.send(Who::Guest, asked);
        pair.until("the guest is answered", |pair| {
            pair.wholes(Who::Guest) > wholes || pair.carries(Who::Guest, LOG) > 0
        });
        if pair.carries(Who::Guest, LOG) > 0 {
            break;
        }
    }
    assert!(
        pair.carries(Who::Guest, LOG) > 0,
        "the hopper won ten times"
    );
    close_inventory(&mut pair);
    pair.until("the grid is given back", |pair| in_the_grid(pair) == 0);
    settle(&mut pair);
    let held = Who::BOTH.map(|who| pair.carries(who, LOG));
    close(pair);
    check(&mut case, "once closed", &expected);

    let mut pair = Pair::open(&mut case, None, |_| vec![sink]);
    settle(&mut pair);
    let again = Who::BOTH.map(|who| pair.carries(who, LOG));
    assert_eq!(again, held, "what the host then the guest had");
    pair.use_container(Who::Guest, sink, CHEST);
    pair.until("the hopper brought down all that nobody took", |pair| {
        pair.shown(Who::Guest) == logs - held[0] - held[1]
    });
    close(pair);
    check(&mut case, "opened and closed again", &expected);
}

/// All the uses of a tool asked at once, and a bottle that is left empty. `room`: a slot is free for what is made.
fn last_use(test: &str, room: bool) {
    let mut case = Case::new(
        &format!("craft::{test}"),
        "CRAFT-01",
        "recipe.make",
        json!({ "asked": 1, "room": u16::from(room) }),
    );
    let recipes = with_the_test_recipe();
    let recipe = number(&recipes, TEST_RECIPE);
    let uses = item(TOOL).1.unwrap();
    let fillers = SLOTS - 2 + u16::from(!room);
    let made_once = u16::from(room);
    let expected = in_all([
        (TOOL, 1),
        (FULL_BOTTLE, 2 - made_once),
        (EMPTY_BOTTLE, made_once),
        (PRODUCT, made_once),
        (FILLER, fillers),
    ]);

    let mut pair = Pair::open(&mut case, Some(recipes.clone()), |_| Vec::new());
    give(&mut pair, TOOL, 1);
    give(&mut pair, FULL_BOTTLE, 2);
    give(&mut pair, FILLER, SLOTS - 2);
    // The tool leaves its slot, one of the two bottles stays in its own.
    lay(&mut pair, recipe, 1);
    if !room {
        give(&mut pair, FILLER, 1);
    }
    pair.case.stage(Stage::Play);
    let before = pair.carried(Who::Host);
    pair.send(Who::Host, craft(recipe, 1));
    pair.until("the host is told what was made", |pair| {
        !made(pair, Who::Host).is_empty()
    });
    if room {
        expect_made(&mut pair, PRODUCT, (1, None));
        // Something mends it, so its last use leaves it worn out: there is nothing more to make with it.
        assert_eq!(pair.wear_of(Who::Host, TOOL), [uses]);
        pair.send(Who::Host, craft(recipe, 1));
        pair.until("the host is told again", |pair| {
            made(pair, Who::Host).len() == 2
        });
        expect_made(&mut pair, PRODUCT, (0, Some(RecipeStop::Changed)));
    } else {
        expect_made(&mut pair, PRODUCT, (0, Some(RecipeStop::NoRoom)));
        assert_eq!(pair.wear_of(Who::Host, TOOL), [0]);
        assert_eq!(pair.carried(Who::Host), before, "nothing is taken");
    }
    close_inventory(&mut pair);
    // What has no room any more is thrown, and whoever has room may pick it up.
    pair.until("the grid is given back", |pair| in_the_grid(pair) == 0);
    settle(&mut pair);
    close(pair);
    check(&mut case, "once closed", &expected);

    let mut pair = Pair::open(&mut case, Some(recipes), |_| Vec::new());
    settle(&mut pair);
    close(pair);
    check(&mut case, "opened and closed again", &expected);
}

#[test]
fn the_last_use_of_a_tool_makes_one_and_leaves_what_it_leaves() {
    last_use(
        "the_last_use_of_a_tool_makes_one_and_leaves_what_it_leaves",
        true,
    );
}

#[test]
fn without_room_the_last_use_is_not_spent() {
    last_use("without_room_the_last_use_is_not_spent", false);
}

/// The host stands on a hopper, its inventory full, and closes a grid with eight logs in it: they fall at its feet, the
/// hopper gathers them, and the guest sees them come in the chest under it.
#[test]
fn a_grid_closed_without_room_falls_into_the_hopper() {
    let mut case = Case::new(
        "craft::a_grid_closed_without_room_falls_into_the_hopper",
        "CRAFT-01",
        "grid.close",
        json!({ "laid": 8, "room": 0 }),
    );
    let recipe = number(&packs::shipped_recipes(), PLANKS);
    let expected = in_all([(LOG, 8), (PLANKS, 0), (FILLER, SLOTS)]);

    let mut cells = None;
    let mut pair = Pair::open(&mut case, None, |net| {
        // The two blocks, and the host on them up to its head: what leaves it inside a block goes aside.
        let floor = floor(net, 4);
        let sink = place_on(net, 0, floor, CHEST);
        cells
            .insert([sink, place_on(net, 1, sink, HOPPER)])
            .to_vec()
    });
    let [sink, hopper] = cells.unwrap();
    give(&mut pair, LOG, 8);
    give(&mut pair, FILLER, SLOTS - 1);
    lay(&mut pair, recipe, 8);
    // The slot the logs left.
    give(&mut pair, FILLER, 1);
    pair.use_container(Who::Guest, sink, CHEST);
    let half = SUB_BLOCK_UNITS / 2;
    let on_it = SubBlockPos::from_block(BlockPos::new(hopper.x, hopper.y + 1, hopper.z));
    pair.net.hold = Some(SubBlockPos::new(on_it.x + half, on_it.y, on_it.z + half));
    let down = MoveInput {
        pitch: -127,
        ..MoveInput::default()
    };
    hold_move(&mut pair.net, down);
    for _ in 0..10 {
        pair.step();
    }

    pair.case.stage(Stage::Play);
    close_inventory(&mut pair);
    pair.until("the grid is given back", |pair| in_the_grid(pair) == 0);
    pair.until("the hopper brought every log down", |pair| {
        pair.shown(Who::Guest) == 8
    });
    settle(&mut pair);
    close(pair);
    check(&mut case, "once closed", &expected);

    let mut pair = Pair::open(&mut case, None, |_| vec![sink]);
    pair.use_container(Who::Guest, sink, CHEST);
    assert_eq!(pair.shown(Who::Guest), 8, "still in the chest");
    settle(&mut pair);
    close(pair);
    check(&mut case, "opened and closed again", &expected);
}

/// The host's link is cut with eight logs in its grid: they are saved with it, and are in its inventory when it comes
/// back.
#[test]
fn a_grid_cut_off_is_given_back_when_its_player_returns() {
    let mut case = Case::new(
        "craft::a_grid_cut_off_is_given_back_when_its_player_returns",
        "CRAFT-01",
        "grid.close",
        json!({ "laid": 8, "cut": true }),
    );
    let recipe = number(&packs::shipped_recipes(), PLANKS);
    let expected = in_all([(LOG, 8), (PLANKS, 0)]);

    let mut pair = Pair::open(&mut case, None, |_| Vec::new());
    give(&mut pair, LOG, 8);
    lay(&mut pair, recipe, 8);
    pair.case.stage(Stage::Play);
    pair.cut(Who::Host);
    pair.given_up();
    settle(&mut pair);
    close(pair);
    check(&mut case, "once closed", &expected);

    let mut pair = Pair::open(&mut case, None, |_| Vec::new());
    pair.until("the logs are out of the grid", |pair| {
        in_the_grid(pair) == 0 && pair.carries(Who::Host, LOG) == 8
    });
    settle(&mut pair);
    close(pair);
    check(&mut case, "opened and closed again", &expected);
}
