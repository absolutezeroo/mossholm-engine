//! The lines the game writes by itself of an item under the pointer: how many uses are left, what mends it, how
//! long one waits to use it again. Which ones, and in what order, is the slot's look's (`tip_facts`).

use std::fmt::Write as _;

use game_content::items::ItemRegistry;
use game_content::lang::Span;
use game_content::recipes::{Recipe, RecipeTable};
use game_content::screens::TipFact;
use game_protocol::Improved;
use game_voxel::ItemTypeId;

use super::item_name;
use crate::texts::Texts;

/// The most lines of what mends an item, and the most things one names.
const MAX_MENDS: usize = 3;

/// What is known of the items, to write of one.
#[derive(Clone, Copy)]
pub(super) struct Known<'a> {
    pub texts: &'a Texts,
    pub items: &'a ItemRegistry,
    pub recipes: Option<&'a RecipeTable>,
}

impl Known<'_> {
    /// The lines of `wanted` that say something of `kind`, worn by `wear` and `improved` so.
    pub(super) fn lines(
        self,
        wanted: &[TipFact],
        (kind, wear): (ItemTypeId, u16),
        improved: &[Improved],
    ) -> Vec<Vec<Span>> {
        let mut lines = Vec::new();
        let Some(item) = self.items.get(kind) else {
            return lines;
        };
        for fact in wanted {
            match fact {
                TipFact::Improvements => lines.extend(self.improvements(improved)),
                TipFact::Uses => lines.extend(item.uses().map(|uses| {
                    let left = uses.saturating_sub(wear);
                    if left == 0 {
                        self.texts.rich("mossholm.tip.worn_out", &[])
                    } else {
                        let args = [left.to_string(), uses.to_string()];
                        self.texts.rich("mossholm.tip.uses", &args)
                    }
                })),
                // Every recipe is read: only for what may be mended.
                TipFact::Mends if item.uses().is_some() => lines.extend(self.mends(kind)),
                TipFact::Mends => {}
                TipFact::Cooldown => lines.extend(item.cooldown.as_ref().map(|cooldown| {
                    let wait = seconds(cooldown.lasts_ms);
                    self.texts.rich("mossholm.tip.cooldown", &[wait])
                })),
            }
        }
        lines
    }

    /// What improves it, a line each: its level where there are several. Those of packs that are gone are counted.
    fn improvements(self, improved: &[Improved]) -> Vec<Vec<Span>> {
        let table = self.items.improvements();
        let mut gone = 0;
        let mut lines = Vec::new();
        for one in improved {
            let Some(known) = one.number.and_then(|number| table.get(number)) else {
                gone += 1;
                continue;
            };
            let name = self.texts.name("improvement", &known.name);
            lines.push(if known.levels > 1 {
                let args = [name, one.level.min(known.levels).to_string()];
                self.texts.rich("mossholm.tip.improved_to", &args)
            } else {
                self.texts.rich("mossholm.tip.improved", &[name])
            });
        }
        if gone > 0 {
            let args = [gone.to_string()];
            lines.push(self.texts.rich("mossholm.tip.improvements_gone", &args));
        }
        lines
    }

    /// What mends `kind`, a line a recipe: the client is told of the recipes, not of the item's `mends`.
    fn mends(self, kind: ItemTypeId) -> Vec<Vec<Span>> {
        let recipes = self.recipes.map_or(&[][..], RecipeTable::recipes);
        let mut lines = Vec::new();
        for (with, percent) in recipes.iter().filter_map(|recipe| mended_by(recipe, kind)) {
            let args = [self.names(with), percent.to_string()];
            let line = self.texts.rich("mossholm.tip.mended", &args);
            // One recipe for each kind of place may say the same.
            if !lines.contains(&line) {
                lines.push(line);
            }
            if lines.len() == MAX_MENDS {
                break;
            }
        }
        lines
    }

    /// The names of `kinds`, the first of them where they are many.
    fn names(self, kinds: &[ItemTypeId]) -> String {
        let mut names = String::new();
        for kind in kinds.iter().take(MAX_MENDS) {
            let Some(item) = self.items.get(*kind) else {
                continue;
            };
            let before = if names.is_empty() { "" } else { ", " };
            // Never refused: into a text.
            let _ = write!(names, "{before}{}", item_name(self.texts, &item.name));
        }
        if kinds.len() > MAX_MENDS {
            names.push('…');
        }
        names
    }
}

/// The things `recipe` mends `kind` with, any one of them, and the part of its uses that gives back, in a hundred.
fn mended_by(recipe: &Recipe, kind: ItemTypeId) -> Option<(&[ItemTypeId], u16)> {
    if recipe.gives.first()?.0 != kind {
        return None;
    }
    let worn = (recipe.ingredients.iter())
        .position(|ingredient| ingredient.mends > 0 && ingredient.items.contains(&kind))?;
    let with = (recipe.ingredients.iter().enumerate()).find(|&(at, _)| at != worn)?;
    let percent = recipe.ingredients.get(worn)?.mends;
    Some((with.1.items.as_slice(), percent))
}

/// `ms` in seconds, with no more decimals than it has.
fn seconds(ms: u32) -> String {
    let (whole, part) = (ms / 1000, ms % 1000);
    if part == 0 {
        return whole.to_string();
    }
    let decimals = format!("{part:03}");
    format!("{whole}.{}", decimals.trim_end_matches('0'))
}

#[cfg(test)]
mod tests {
    use game_content::items::{Cooldown, Durability, ItemType};
    use game_content::lang::plain;
    use game_content::recipes::Ingredient;
    use game_content::test_support::shipped;

    use super::*;

    const PICK: ItemTypeId = ItemTypeId(1);

    /// `a:bar`, and `a:pick` of 10 uses that waits half a second.
    fn items() -> ItemRegistry {
        let bar = ItemType {
            max_stack: 1,
            ..ItemType::plain("a:bar")
        };
        let pick = ItemType {
            name: "a:pick".to_owned(),
            durability: Some(Durability::of(10)),
            cooldown: Some(Cooldown {
                lasts_ms: 500,
                group: "a:pick".to_owned(),
            }),
            ..bar.clone()
        };
        ItemRegistry::new(vec![bar, pick], &shipped().registry).unwrap()
    }

    fn lines(wanted: &[TipFact], kind: ItemTypeId, wear: u16) -> Vec<String> {
        let known = Known {
            texts: &Texts::default(),
            items: &items(),
            recipes: None,
        };
        let lines = known.lines(wanted, (kind, wear), &[]);
        lines.iter().map(|line| plain(line)).collect()
    }

    #[test]
    fn what_there_is_to_say_is_said_in_the_order_asked() {
        let all = lines(&TipFact::ALL, PICK, 3);
        assert_eq!(all, ["7 of 10 uses left", "Can be used again after 0.5 s"]);
        let turned = lines(&[TipFact::Cooldown, TipFact::Uses], PICK, 10);
        assert_eq!(turned, ["Can be used again after 0.5 s", "Worn out"]);
        assert!(lines(&[], PICK, 3).is_empty());
        assert!(lines(&TipFact::ALL, ItemTypeId(0), 0).is_empty());
        assert!(lines(&TipFact::ALL, ItemTypeId(9), 0).is_empty());
    }

    /// Each with its level where there are several, a level past the highest as the highest; those that no pack has, or whose
    /// number is none, counted.
    #[test]
    fn what_improves_it_is_said_line_by_line() {
        let files = [
            (
                "keen.ron",
                r#"(on: ["mossholm_survival:stone_sword"], levels: 3)"#,
            ),
            ("lasting.ron", r#"(on: ["mossholm_survival:stone_sword"])"#),
        ];
        let items = game_content::test_support::improving(shipped(), &files).items;
        let known = Known {
            texts: &Texts::default(),
            items: &items,
            recipes: None,
        };
        let sword = items.id_of("mossholm_survival:stone_sword").unwrap();
        let one = |number, level| Improved { number, level };
        let improved = [
            one(Some(0), 2),
            one(Some(1), 1),
            one(Some(0), 9),
            one(None, 1),
            one(Some(700), 1),
        ];
        let lines = known.lines(&[TipFact::Improvements], (sword, 0), &improved);
        let lines: Vec<String> = lines.iter().map(|line| plain(line)).collect();
        let gone = "Improvements of packs that are gone: 2";
        assert_eq!(lines, ["Keen 2", "Lasting", "Keen 3", gone]);
    }

    #[test]
    fn what_mends_is_the_other_thing_of_its_recipe() {
        let one = |items: Vec<ItemTypeId>, mends| Ingredient {
            items,
            count: 1,
            wears: 0,
            leaves: None,
            keeps_data: mends > 0,
            mends,
            improves: None,
        };
        let recipe = |mends| Recipe {
            name: "a:mending".to_owned(),
            at: vec![0],
            ingredients: vec![one(vec![ItemTypeId(0)], 0), one(vec![PICK], mends)],
            shape: None,
            gives: vec![(PICK, 1)],
            group: None,
            takes_ms: None,
            chances: Vec::new(),
        };
        let mends = recipe(25);
        assert_eq!(mended_by(&mends, PICK), Some((&[ItemTypeId(0)][..], 25)));
        assert_eq!(mended_by(&mends, ItemTypeId(0)), None);
        // Made of a worn one, and mended by nothing.
        assert_eq!(mended_by(&recipe(0), PICK), None);
    }

    #[test]
    fn a_time_has_no_decimal_it_does_not_need() {
        let said = [50, 500, 1000, 1250, 90_000].map(seconds);
        assert_eq!(said, ["0.05", "0.5", "1", "1.25", "90"]);
    }
}
