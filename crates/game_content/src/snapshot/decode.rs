//! Decodes a snapshot's payload, the bytes of a possibly hostile server, into the block and item
//! registries: every length is checked before its list is allocated.

mod types;

use game_voxel::{
    BlockFlags, BlockRegistry,
    registry::{
        BlockDef, BlockTagDef, BlockType, BlockTypeDef, MAX_BLOCK_NAME_LEN, MAX_STATES_PER_BLOCK,
        RowState,
    },
};
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;

use super::shapes::read_shape_tables;
use super::{Definitions, MAX_BLOCKS, SnapshotError};
use crate::content_hash::{CONTENT_HASH_VERSION, encode_preimage};
use game_voxel::mining::{MAX_TOOL_CLASSES, Tool};
use game_voxel::motion::LyingMotion;

use crate::blocks::MAX_WORKED_RULES;
use crate::bodies::{Body, MAX_BODIES, PackBodies};
use crate::gauges::{GaugeBounds, GaugeTable, MAX_GAUGES};
use crate::improvements::{Improvement, ImprovementTable, MAX_IMPROVED_ITEMS, MAX_IMPROVEMENTS};
use crate::items::{
    Consumed, Cooldown, Durability, ItemError, ItemRegistry, ItemType, MAX_BLOWS,
    MAX_CONSUMED_ENTRIES, MAX_ITEM_TYPES, Placing, StrikeBlow, Strikes, Throws,
};
use crate::modes::{MAX_MODES, ModeRules, ModeTable};
use crate::projectiles::{Bounces, Flight, FlightTable, MAX_PROJECTILES, MAX_THROUGH_BLOCKS};
use crate::recipes::{
    Ingredient, MAX_GIVEN, MAX_INGREDIENTS, MAX_POURED_FLUIDS, MAX_RECIPE_KINDS, MAX_RECIPES,
    MAX_WASHED_BLOCKS, MAX_WORKED_BLOCKS, MAX_WORKED_SET, Makes, PouredFluid, PoursTable, Recipe,
    RecipeKind, RecipeShape, RecipeTable, RecipeTableError, Vessel, Work, WorkedTable,
};
use crate::screens::{
    Accepts, ConfirmDef, InputDef, InputKind, ListDef, MAX_GRID_KINDS, MAX_INPUT_OPTIONS,
    MAX_INPUT_REASONS, MAX_LIST_COLUMNS, MAX_SCREEN_INPUTS, MAX_SCREEN_LISTS, MAX_SCREEN_NAMES,
    MAX_SCREENS, MAX_WORN_SLOTS, ScreenDef, ScreenDefs, SlotGroup, SlotHolder, ValueDef, ValueKind,
    WornPlace, check_definition,
};
use crate::skies::{
    BiomeSky, MAX_SKIES, MAX_SKY_BIOMES, MAX_SKY_PARTS, MAX_WEATHERS, NamedPart, PackSkies,
    Precipitation, SkyRules, WeatherRules,
};

use types::ReadTypes;

/// The registries a preimage describes: the version byte, a bounded decode with nothing left,
/// the registries' rules, then the canonical re-encoding.
pub(super) fn decode_preimage(preimage: &[u8]) -> Result<Definitions, SnapshotError> {
    let (&version, body) = preimage.split_first().ok_or(SnapshotError::Empty)?;
    if version != CONTENT_HASH_VERSION {
        return Err(SnapshotError::UnsupportedContentVersion(version));
    }
    let mut reader = Reader(body);
    let defs = reader.list("blocks", MAX_BLOCKS, |reader| {
        Ok(BlockDef {
            name: reader.take()?,
            flags: BlockFlags(reader.take()?),
            color: reader.take()?,
        })
    })?;
    let ids = defs.len();
    let types = ReadTypes::read(&mut reader, ids)?;
    let rows = reader.list("rows", ids, |reader| {
        let row: Option<(u16, u16)> = reader.take()?;
        Ok(row.map(|(block, index)| RowState {
            block: BlockType(block),
            index,
        }))
    })?;
    let tables = read_shape_tables(&mut reader, ids, types.most_shapes(ids))?;
    let types = types.with_shapes(&tables)?;
    let tags = decode_tags(&mut reader, ids, &types)?;
    let items = decode_items(&mut reader)?;
    let hand = reader.option(decode_strikes)?;
    let flights = decode_flights(&mut reader)?;
    let improvements = decode_improvements(&mut reader)?;
    let body_count = reader.len("bodies", MAX_BODIES)?;
    // Not reserved ahead, as the items.
    let mut bodies = Vec::new();
    for _ in 0..body_count {
        bodies.push((reader.text()?, reader.take::<Body>()?));
    }
    let bodies = PackBodies::new(bodies, reader.take()?)?;
    let screens = decode_screens(&mut reader)?;
    let skies = decode_skies(&mut reader)?;
    let gauges = decode_gauges(&mut reader)?;
    let (kinds, recipes) = decode_recipes(&mut reader)?;
    let worked = decode_worked(&mut reader)?;
    let pours = decode_pours(&mut reader)?;
    let modes = decode_modes(&mut reader)?;
    if !reader.0.is_empty() {
        return Err(SnapshotError::TrailingBytes(reader.0.len()));
    }
    let registry = if types.is_empty() && rows.is_empty() && tags.is_empty() {
        BlockRegistry::new(defs)?
    } else {
        BlockRegistry::with_states_and_tags(defs, types, tags, rows)?
    };
    let items = ItemRegistry::new(items, &registry)?;
    let mut items = (items.with_hand(hand)?).with_flights(flights)?;
    let improvements = ImprovementTable::new(improvements, items.len());
    items.set_improvements(improvements.map_err(ItemError::BadImprovements)?);
    let worked = WorkedTable::new(worked, &registry, &items).map_err(RecipeTableError::Worked)?;
    let pours = PoursTable::new(pours, &registry, &items).map_err(RecipeTableError::Pours)?;
    let recipes = RecipeTable::new(kinds, recipes, &items)?.with_worked(worked.with_pours(pours));
    let again = encode_preimage(
        &registry, &items, &bodies, &screens, &skies, &gauges, &recipes, &modes,
    );
    if again != preimage {
        return Err(SnapshotError::NonCanonical);
    }
    Ok((
        registry, items, bodies, screens, skies, gauges, recipes, modes,
    ))
}

/// The block tags shared code reads (ADR 0040) in a snapshot of `ids` block ids: at most one per id, their members all
/// together at most one per id (the loader keeps the same bound), each one of `types`. The registry checks names and
/// order.
fn decode_tags(
    reader: &mut Reader<'_>,
    ids: usize,
    types: &[BlockTypeDef],
) -> Result<Vec<BlockTagDef>, SnapshotError> {
    let mut left = Budget::of("block tag members", ids);
    reader.list("block tags", ids, |reader| {
        let name = reader.text()?;
        let members = reader.len("members of a block tag", types.len())?;
        left.spend(members)?;
        let members = reader.many(members, |reader| {
            let number: u16 = reader.take()?;
            let member = types.get(usize::from(number));
            let member = member.ok_or(SnapshotError::BadTagMember(number))?;
            Ok(member.name.clone())
        })?;
        Ok(BlockTagDef { name, members })
    })
}

/// The item types; [`ItemRegistry::new`] holds them to the loader's rules.
fn decode_items(reader: &mut Reader<'_>) -> Result<Vec<ItemType>, SnapshotError> {
    let count = reader.len("item types", MAX_ITEM_TYPES)?;
    // Not reserved ahead: each entry takes bytes of the preimage, so the list only grows with
    // what was really sent.
    let mut items = Vec::new();
    for _ in 0..count {
        // Fields are read in the order they are written here, which is the order of the bytes.
        items.push(ItemType {
            name: reader.text()?,
            max_stack: reader.take()?,
            durability: reader.take::<Option<u16>>()?.map(Durability::of),
            places: reader.option(Reader::text)?,
            placing: decode_placing(reader)?,
            tools: decode_tools(reader)?,
            consumed: reader.option(decode_consumed)?,
            cooldown: reader.option(|reader| {
                Ok(Cooldown {
                    lasts_ms: reader.take()?,
                    group: reader.text()?,
                })
            })?,
            holds: None,
            spares_blocks: reader.flag()?,
            strikes: reader.option(decode_strikes)?,
            lies: LyingMotion {
                gravity: reader.take()?,
                floats: reader.take()?,
                bounce: reader.take()?,
                slides: reader.take()?,
            },
            drawn: reader.take()?,
            throws: reader.option(|reader| {
                let mut takes = Vec::new();
                for _ in 0..reader.len("items that another throws", MAX_ITEM_TYPES)? {
                    takes.push(reader.take()?);
                }
                Ok(Throws {
                    takes,
                    speed: reader.take()?,
                })
            })?,
            projectile: reader.take()?,
        });
    }
    Ok(items)
}

/// What flies, each list's length checked before it is allocated; [`FlightTable::new`] holds them to the loader's rules.
fn decode_flights(reader: &mut Reader<'_>) -> Result<FlightTable, SnapshotError> {
    let mut flights = Vec::new();
    for _ in 0..reader.len("projectiles", MAX_PROJECTILES)? {
        let name = reader.text()?;
        let (gravity, drag) = (reader.take()?, reader.take()?);
        let (size, lasts_ms) = (reader.take()?, reader.take()?);
        let bounces = reader.option(|reader| {
            Ok(Bounces {
                percent: reader.take()?,
                times: reader.take()?,
            })
        })?;
        let mut through = Vec::new();
        for _ in 0..reader.len("blocks a projectile goes through", MAX_THROUGH_BLOCKS)? {
            through.push(reader.text()?);
        }
        let flight = Flight {
            gravity,
            drag,
            size,
            lasts_ms,
            bounces,
            through,
            shows: reader.option(Reader::text)?,
        };
        flights.push((name, flight));
    }
    FlightTable::new(flights)
        .map_err(|problem| SnapshotError::InvalidItems(ItemError::BadFlights(problem)))
}

/// What stacks may carry, each list's length checked before it is allocated; [`ImprovementTable::new`] holds them to the
/// loader's rules, once it is known how many items there are.
fn decode_improvements(reader: &mut Reader<'_>) -> Result<Vec<Improvement>, SnapshotError> {
    let mut improvements = Vec::new();
    for _ in 0..reader.len("improvements", MAX_IMPROVEMENTS)? {
        let (name, levels) = (reader.text()?, reader.take()?);
        let mut on = Vec::new();
        for _ in 0..reader.len("items an improvement is on", MAX_IMPROVED_ITEMS)? {
            on.push(reader.take()?);
        }
        let mut excludes = Vec::new();
        for _ in 0..reader.len("what an improvement excludes", MAX_IMPROVEMENTS)? {
            excludes.push(reader.take()?);
        }
        improvements.push(Improvement {
            name,
            levels,
            on,
            excludes,
        });
    }
    Ok(improvements)
}

/// What an item asks to place its block, the names it goes on counted before they are read.
fn decode_placing(reader: &mut Reader<'_>) -> Result<Placing, SnapshotError> {
    let (consumes, range) = (reader.take()?, reader.take()?);
    let mut on = Vec::new();
    for _ in 0..reader.len("blocks an item is placed on", MAX_BLOCKS)? {
        on.push(reader.text()?);
    }
    Ok(Placing {
        consumes,
        range,
        on,
    })
}

/// The tools an item is, their count checked before anything is allocated.
fn decode_tools(reader: &mut Reader<'_>) -> Result<Vec<Tool>, SnapshotError> {
    let count = reader.len("classes of a tool", MAX_TOOL_CLASSES)?;
    let mut tools = Vec::with_capacity(count);
    for _ in 0..count {
        tools.push(Tool {
            class: reader.text()?,
            tier: reader.take()?,
            speed: reader.take()?,
        });
    }
    Ok(tools)
}

/// How an item is consumed; [`ItemRegistry::new`] holds it to the loader's rules.
fn decode_consumed(reader: &mut Reader<'_>) -> Result<Consumed, SnapshotError> {
    let takes_ms = reader.take()?;
    let count = reader.len("gauges a consumed item asks for", MAX_CONSUMED_ENTRIES)?;
    let mut while_under = Vec::with_capacity(count);
    for _ in 0..count {
        while_under.push((reader.text()?, reader.take()?));
    }
    Ok(Consumed {
        takes_ms,
        while_under,
    })
}

/// How an item strikes, its count of blows checked before anything is allocated; the registry holds it to the
/// loader's rules.
fn decode_strikes(reader: &mut Reader<'_>) -> Result<Strikes, SnapshotError> {
    let (reach, chain_ms) = (reader.take()?, reader.take()?);
    let count = reader.len("blows of an item", MAX_BLOWS)?;
    let mut blows = Vec::with_capacity(count);
    for _ in 0..count {
        blows.push(StrikeBlow {
            arc: reader.take()?,
            every_ms: reader.take()?,
            lands_ms: reader.take()?,
        });
    }
    Ok(Strikes {
        reach,
        chain_ms,
        blows,
    })
}

/// The gauges, their count checked before anything is allocated, then held to the loader's rules.
fn decode_gauges(reader: &mut Reader<'_>) -> Result<GaugeTable, SnapshotError> {
    let count = reader.len("gauges", MAX_GAUGES)?;
    let mut gauges = Vec::with_capacity(count);
    for _ in 0..count {
        gauges.push((reader.text()?, reader.take::<GaugeBounds>()?));
    }
    Ok(GaugeTable::new(gauges)?)
}

/// The modes and the one a new world proposes, their count checked before anything is allocated, then held to the
/// loader's rules.
fn decode_modes(reader: &mut Reader<'_>) -> Result<ModeTable, SnapshotError> {
    let count = reader.len("modes", MAX_MODES)?;
    let mut modes = Vec::with_capacity(count);
    for _ in 0..count {
        modes.push((reader.text()?, reader.take::<ModeRules>()?));
    }
    Ok(ModeTable::new(modes, reader.take()?)?)
}

/// What things in hand make of blocks, each list's length checked before it is allocated; [`WorkedTable::new`] holds
/// the rules to the loader's.
fn decode_worked(reader: &mut Reader<'_>) -> Result<Vec<(String, Vec<Work>)>, SnapshotError> {
    // Not reserved ahead, as the items.
    let mut blocks = Vec::new();
    for _ in 0..reader.len("blocks that are worked", MAX_WORKED_BLOCKS)? {
        let name = reader.text()?;
        let mut rules = Vec::new();
        for _ in 0..reader.len("rules of a worked block", MAX_WORKED_RULES)? {
            let mut by = Vec::new();
            for _ in 0..reader.len("items that work a block", MAX_ITEM_TYPES)? {
                by.push(reader.take()?);
            }
            let takes = reader.take()?;
            let mut faces = Vec::new();
            for _ in 0..reader.len("states of a worked block", MAX_STATES_PER_BLOCK)? {
                faces.push(reader.take()?);
            }
            let clear = reader.take()?;
            let makes = match reader.take::<u8>()? {
                0 => Makes::Block(reader.text()?),
                1 => {
                    let mut values = Vec::new();
                    for _ in 0..reader.len("properties a rule sets", MAX_WORKED_SET)? {
                        values.push(reader.take()?);
                    }
                    Makes::Set(values)
                }
                tag => return Err(SnapshotError::BadOption(tag)),
            };
            rules.push(Work {
                by,
                takes,
                faces,
                clear,
                makes,
                leaves: None,
                gives: None,
            });
        }
        blocks.push((name, rules));
    }
    Ok(blocks)
}

/// What things in hand take and pour, each list's length checked before it is allocated; [`PoursTable::new`] holds
/// it to the loader's rules.
fn decode_pours(reader: &mut Reader<'_>) -> Result<Vec<PouredFluid>, SnapshotError> {
    let mut fluids = Vec::new();
    for _ in 0..reader.len("fluids that are poured", MAX_POURED_FLUIDS)? {
        let fluid = reader.text()?;
        let mut washes = Vec::new();
        for _ in 0..reader.len("blocks a poured fluid washes away", MAX_WASHED_BLOCKS)? {
            washes.push(reader.text()?);
        }
        let mut vessels = Vec::new();
        for _ in 0..reader.len("items that hold a fluid", MAX_ITEM_TYPES)? {
            vessels.push(Vessel {
                full: reader.take()?,
                empty: reader.take()?,
                taken_sound: None,
                poured_sound: None,
            });
        }
        fluids.push(PouredFluid {
            fluid,
            washes,
            vessels,
        });
    }
    Ok(fluids)
}

/// The kinds of places and the recipes, each list's length checked before it is allocated;
/// [`RecipeTable::new`] holds them to the loader's rules.
fn decode_recipes(
    reader: &mut Reader<'_>,
) -> Result<(Vec<RecipeKind>, Vec<Recipe>), SnapshotError> {
    // Not reserved ahead, as the items.
    let mut kinds = Vec::new();
    for _ in 0..reader.len("kinds of places", MAX_RECIPE_KINDS)? {
        kinds.push(RecipeKind {
            name: reader.text()?,
            icon: reader.take()?,
        });
    }
    let mut recipes = Vec::new();
    for _ in 0..reader.len("recipes", MAX_RECIPES)? {
        let name = reader.text()?;
        let mut at = Vec::new();
        for _ in 0..reader.len("places of a recipe", MAX_RECIPE_KINDS)? {
            at.push(reader.take()?);
        }
        let mut ingredients = Vec::new();
        for _ in 0..reader.len("ingredients of a recipe", MAX_INGREDIENTS)? {
            let mut items = Vec::new();
            for _ in 0..reader.len("items of an ingredient", MAX_ITEM_TYPES)? {
                items.push(reader.take()?);
            }
            ingredients.push(Ingredient {
                items,
                count: reader.take()?,
                wears: reader.take()?,
                leaves: reader.take()?,
                keeps_data: reader.take()?,
                mends: reader.take()?,
                improves: reader.take()?,
            });
        }
        let shape = reader.option(|reader| {
            Ok(RecipeShape {
                columns: reader.take()?,
                places: reader.list("places of a shape", MAX_INGREDIENTS, Reader::take)?,
                mirrored: reader.take()?,
            })
        })?;
        let mut gives = Vec::new();
        for _ in 0..reader.len("stacks a recipe gives", MAX_GIVEN)? {
            gives.push(reader.take()?);
        }
        let group = reader.option(Reader::text)?;
        recipes.push(Recipe {
            name,
            at,
            ingredients,
            shape,
            gives,
            group,
            takes_ms: None,
            chances: Vec::new(),
        });
    }
    Ok((kinds, recipes))
}

/// The rules of the skies, each list's length checked before it is allocated, then all held to the
/// loader's rules.
fn decode_skies(reader: &mut Reader<'_>) -> Result<PackSkies, SnapshotError> {
    let count = reader.len("skies", MAX_SKIES)?;
    // Not reserved ahead, as the items.
    let mut skies = Vec::new();
    for _ in 0..count {
        let name = reader.text()?;
        let part_count = reader.len("parts of a day", MAX_SKY_PARTS)?;
        let mut parts = Vec::with_capacity(part_count);
        for _ in 0..part_count {
            parts.push(NamedPart {
                name: reader.text()?,
                from: reader.take()?,
                lasts_s: reader.take()?,
            });
        }
        let starts_at = reader.take()?;
        let cycle_days = reader.take()?;
        let biome_count = reader.len("biomes of a sky", MAX_SKY_BIOMES)?;
        let mut biomes = Vec::new();
        for _ in 0..biome_count {
            let name = reader.text()?;
            let sky = BiomeSky {
                precipitation: reader.take::<Precipitation>()?,
                cold_above: reader.take()?,
            };
            biomes.push((name, sky));
        }
        let first_weather = reader.take()?;
        let weather_count = reader.len("weathers of a sky", MAX_WEATHERS)?;
        let mut weathers = Vec::new();
        for _ in 0..weather_count {
            let name = reader.text()?;
            let lasts_s = reader.take()?;
            let comes_s = reader.take()?;
            let precipitation = reader.take()?;
            let after_count = reader.len("weathers one comes after", MAX_WEATHERS)?;
            let mut after = Vec::with_capacity(after_count);
            for _ in 0..after_count {
                after.push(reader.take::<(u8, u16)>()?);
            }
            let weather = WeatherRules {
                lasts_s,
                comes_s,
                precipitation,
                after,
            };
            weathers.push((name, weather));
        }
        let rules = SkyRules {
            parts,
            starts_at,
            cycle_days,
            biomes,
            first_weather,
            weathers,
        };
        skies.push((name, rules));
    }
    Ok(PackSkies::new(skies, reader.take()?)?)
}

/// The screen definitions, each list's length checked before it is allocated, and each held to
/// the loader's rules. Names out of order or twice are caught by the canonical re-encoding.
fn decode_screens(reader: &mut Reader<'_>) -> Result<ScreenDefs, SnapshotError> {
    let count = reader.len("screens", MAX_SCREENS)?;
    let mut screens = BTreeMap::new();
    for _ in 0..count {
        let name = reader.text()?;
        let slot_count = reader.len("slot groups of a screen", MAX_SCREEN_NAMES)?;
        let mut slots = Vec::with_capacity(slot_count);
        for _ in 0..slot_count {
            let (name, count) = (reader.text()?, reader.take()?);
            let (from, columns) = (reader.take::<SlotHolder>()?, reader.take()?);
            let kinds = reader.len("kinds of a grid", MAX_GRID_KINDS)?;
            let mut makes = Vec::with_capacity(kinds);
            for _ in 0..kinds {
                makes.push(reader.text()?);
            }
            let shown = reader.len("slots where things are worn", usize::from(MAX_WORN_SLOTS))?;
            let mut worn = Vec::with_capacity(shown);
            for _ in 0..shown {
                worn.push(WornPlace {
                    number: reader.take()?,
                    slot: reader.text()?,
                });
            }
            slots.push(SlotGroup {
                name,
                count,
                from,
                columns,
                makes,
                accepts: Accepts::default(),
                slots: Vec::new(),
                worn,
            });
        }
        let values = decode_values(reader, "values of a screen", MAX_SCREEN_NAMES)?;
        let action_count = reader.len("actions of a screen", MAX_SCREEN_NAMES)?;
        let mut actions = Vec::with_capacity(action_count);
        for _ in 0..action_count {
            actions.push(reader.text()?);
        }
        let input_count = reader.len("inputs of a screen", MAX_SCREEN_INPUTS)?;
        let mut inputs = Vec::with_capacity(input_count);
        for _ in 0..input_count {
            inputs.push(decode_input(reader)?);
        }
        let confirm_count = reader.len("confirmations of a screen", MAX_SCREEN_NAMES)?;
        let mut confirms = Vec::with_capacity(confirm_count);
        for _ in 0..confirm_count {
            let action = reader.text()?;
            let most = MAX_SCREEN_NAMES + MAX_SCREEN_INPUTS;
            let of = decode_names(reader, "names of a confirmation", most)?;
            confirms.push(ConfirmDef { action, of });
        }
        let list_count = reader.len("lists of a screen", MAX_SCREEN_LISTS)?;
        let mut lists = Vec::with_capacity(list_count);
        for _ in 0..list_count {
            lists.push(ListDef {
                name: reader.text()?,
                columns: decode_values(reader, "columns of a list", MAX_LIST_COLUMNS)?,
                reasons: decode_names(reader, "reasons of a list", MAX_INPUT_REASONS)?,
                search: decode_names(reader, "searched columns of a list", MAX_LIST_COLUMNS)?,
                orders: decode_names(reader, "orders of a list", MAX_LIST_COLUMNS)?,
            });
        }
        let screen = ScreenDef {
            slots,
            values,
            actions,
            inputs,
            confirms,
            lists,
        };
        let mut errors = Vec::new();
        check_definition(&name, &screen, &mut errors);
        if let Some(error) = errors.first() {
            return Err(SnapshotError::InvalidScreen(error.to_string()));
        }
        screens.insert(name, screen);
    }
    Ok(ScreenDefs::new(screens))
}

fn decode_input(reader: &mut Reader<'_>) -> Result<InputDef, SnapshotError> {
    let name = reader.text()?;
    let kind = match reader.take::<u32>()? {
        0 => InputKind::Choice {
            options: decode_names(reader, "options of an input", MAX_INPUT_OPTIONS)?,
            // An option is written as whether it is there, then what it is.
            start: if reader.take::<bool>()? {
                Some(reader.text()?)
            } else {
                None
            },
        },
        1 => InputKind::Row { of: reader.text()? },
        variant => {
            let message = format!("`{name}`: no input of kind {variant}");
            return Err(SnapshotError::InvalidScreen(message));
        }
    };
    Ok(InputDef {
        name,
        kind,
        reasons: decode_names(reader, "reasons of an input", MAX_INPUT_REASONS)?,
    })
}

fn decode_values(
    reader: &mut Reader<'_>,
    what: &'static str,
    most: usize,
) -> Result<Vec<ValueDef>, SnapshotError> {
    let count = reader.len(what, most)?;
    let mut values = Vec::with_capacity(count);
    for _ in 0..count {
        values.push(ValueDef {
            name: reader.text()?,
            kind: reader.take::<ValueKind>()?,
        });
    }
    Ok(values)
}

fn decode_names(
    reader: &mut Reader<'_>,
    what: &'static str,
    most: usize,
) -> Result<Vec<String>, SnapshotError> {
    let count = reader.len(what, most)?;
    let mut names = Vec::with_capacity(count);
    for _ in 0..count {
        names.push(reader.text()?);
    }
    Ok(names)
}

/// Reads postcard values one at a time from the bytes left.
pub(super) struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    /// The next value (a string allocates at most the bytes left).
    pub(super) fn take<T: DeserializeOwned>(&mut self) -> Result<T, SnapshotError> {
        let (value, rest) = postcard::take_from_bytes(self.0).map_err(SnapshotError::Decode)?;
        self.0 = rest;
        Ok(value)
    }

    /// A type's, property's or value's text: borrowed, refused past `MAX_BLOCK_NAME_LEN`
    /// before it is copied (each is a part of a state key, within that bound), so a long one
    /// never reaches an error message, a log or the registry.
    fn text(&mut self) -> Result<String, SnapshotError> {
        let text: &str = self.take_borrowed()?;
        if text.len() > MAX_BLOCK_NAME_LEN {
            return Err(SnapshotError::TooLarge {
                what: "block type text",
                len: text.len(),
                max: MAX_BLOCK_NAME_LEN,
            });
        }
        Ok(text.to_owned())
    }

    fn take_borrowed<T: serde::Deserialize<'a>>(&mut self) -> Result<T, SnapshotError> {
        let (value, rest) = postcard::take_from_bytes(self.0).map_err(SnapshotError::Decode)?;
        self.0 = rest;
        Ok(value)
    }

    /// A list's length (postcard's varint), refused past `max` before anything is allocated.
    pub(super) fn len(&mut self, what: &'static str, max: usize) -> Result<usize, SnapshotError> {
        let len: u64 = self.take()?;
        usize::try_from(len)
            .ok()
            .filter(|len| *len <= max)
            .ok_or(SnapshotError::TooMany { what, max })
    }

    /// `count` values, each read by `read`. Room is made for them all at once: `count` comes from [`Self::len`].
    fn many<T>(
        &mut self,
        count: usize,
        mut read: impl FnMut(&mut Self) -> Result<T, SnapshotError>,
    ) -> Result<Vec<T>, SnapshotError> {
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(read(self)?);
        }
        Ok(values)
    }

    /// A list of at most `max` values, each read by `read`.
    fn list<T>(
        &mut self,
        what: &'static str,
        max: usize,
        read: impl FnMut(&mut Self) -> Result<T, SnapshotError>,
    ) -> Result<Vec<T>, SnapshotError> {
        let count = self.len(what, max)?;
        self.many(count, read)
    }

    /// What `read` reads, if the byte before it says it is there.
    fn option<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Result<T, SnapshotError>,
    ) -> Result<Option<T>, SnapshotError> {
        Ok(if self.flag()? {
            Some(read(self)?)
        } else {
            None
        })
    }

    /// A byte that is 0 or 1.
    fn flag(&mut self) -> Result<bool, SnapshotError> {
        match self.take::<u8>()? {
            0 => Ok(false),
            1 => Ok(true),
            tag => Err(SnapshotError::BadOption(tag)),
        }
    }
}

/// What the lists of one kind may still hold, all of them together: a bound on each alone lets many of them through.
struct Budget {
    what: &'static str,
    left: usize,
    max: usize,
}

impl Budget {
    fn of(what: &'static str, max: usize) -> Self {
        Self {
            what,
            left: max,
            max,
        }
    }

    /// Takes `count` from what is left, before a list of that length is allocated.
    fn spend(&mut self, count: usize) -> Result<(), SnapshotError> {
        let (what, max) = (self.what, self.max);
        self.left = (self.left.checked_sub(count)).ok_or(SnapshotError::TooMany { what, max })?;
        Ok(())
    }
}

pub(super) fn check_len(what: &'static str, len: usize, max: usize) -> Result<(), SnapshotError> {
    if len > max {
        return Err(SnapshotError::TooLarge { what, len, max });
    }
    Ok(())
}
