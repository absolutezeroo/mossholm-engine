//! How large the stacks of a world are and who holds them, for a check of what other packs would make of
//! them: read only, by item, never a stack's data.

use game_protocol::ItemId;

use super::WorldProbe;
use crate::item::{LYING, MAX_ITEM_NAME_LEN, owner_from_db};
use crate::{DbError, ItemOwner};

/// The largest stack of an item there is, in the slots of somebody or something or inside a stack.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LargestStack {
    pub item: String,
    /// The type of the stacks it is inside of; `None` for a slot of a player or a container.
    pub inside: Option<String>,
    pub quantity: u64,
}

/// The stacks of one item that one holder has, alike in wear and in data: those that may be one.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AlikeStacks {
    /// Who has them, or the stack they are inside of.
    pub holder: ItemOwner,
    /// How many slots they take, and how many items they are together.
    pub slots: u64,
    pub total: u64,
}

impl WorldProbe {
    /// The largest stack of each item, apart in each type of holder. Not of what lies in the world, which takes no slot. A
    /// name no server writes is left out.
    pub fn largest_stacks(&mut self) -> Result<Vec<LargestStack>, DbError> {
        self.read(async |connection| {
            let rows: Vec<(String, Option<String>, i64)> = sqlx::query_as(
                "SELECT i.type_name, h.type_name, MAX(i.quantity) FROM item i \
                 LEFT JOIN item h ON i.owner_kind = 2 AND h.item_id = i.owner_id \
                 WHERE i.owner_kind <> ?1 AND length(CAST(i.type_name AS BLOB)) <= ?2 \
                 GROUP BY i.type_name, h.type_name ORDER BY i.type_name, h.type_name",
            )
            .bind(LYING)
            .bind(i64::try_from(MAX_ITEM_NAME_LEN).unwrap_or(i64::MAX))
            .fetch_all(&mut *connection)
            .await?;
            Ok(rows
                .into_iter()
                .map(|(item, inside, quantity)| LargestStack {
                    item,
                    inside,
                    quantity: u64::try_from(quantity).unwrap_or(0),
                })
                .collect())
        })
    }

    /// The stacks of `item`, inside those of the type `inside` or in slots, of each holder that has one of more than `past`:
    /// those alike together, `most` at most, in the holders' order.
    pub fn stacks_past(
        &mut self,
        (item, inside): (&str, Option<&str>),
        past: u16,
        most: u32,
    ) -> Result<Vec<AlikeStacks>, DbError> {
        self.read(async |connection| {
            let rows: Vec<(i64, i64, i64, i64)> = sqlx::query_as(
                "SELECT i.owner_kind, i.owner_id, COUNT(*), SUM(i.quantity) FROM item i \
                 LEFT JOIN item h ON i.owner_kind = 2 AND h.item_id = i.owner_id \
                 WHERE i.type_name = ?1 AND h.type_name IS ?2 AND i.owner_kind <> ?3 \
                 GROUP BY i.owner_kind, i.owner_id, i.wear, i.data HAVING MAX(i.quantity) > ?4 \
                 ORDER BY i.owner_kind, i.owner_id LIMIT ?5",
            )
            .bind(item)
            .bind(inside)
            .bind(LYING)
            .bind(i64::from(past))
            .bind(i64::from(most))
            .fetch_all(&mut *connection)
            .await?;
            rows.into_iter()
                .map(|(kind, id, slots, total)| {
                    Ok(AlikeStacks {
                        holder: owner_from_db(kind, id)?,
                        slots: u64::try_from(slots).unwrap_or(0),
                        total: u64::try_from(total).unwrap_or(0),
                    })
                })
                .collect()
        })
    }

    /// Who has the stack `item`, and in which of its slots; `None` for one that is not there.
    pub fn place_of(&mut self, item: ItemId) -> Result<Option<(ItemOwner, u16)>, DbError> {
        let id = i64::try_from(item.get()).unwrap_or(0);
        self.read(async |connection| {
            let row: Option<(i64, i64, i64)> =
                sqlx::query_as("SELECT owner_kind, owner_id, slot FROM item WHERE item_id = ?1")
                    .bind(id)
                    .fetch_optional(&mut *connection)
                    .await?;
            row.map(|(kind, owner, slot)| {
                let slot = u16::try_from(slot)
                    .map_err(|_| DbError::corrupt("item", format!("slot {slot}")))?;
                Ok((owner_from_db(kind, owner)?, slot))
            })
            .transpose()
        })
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU8;

    use game_protocol::PlayerId;
    use game_voxel::{BlockPos, ChunkPos};

    use super::*;
    use crate::RealmId;
    use crate::test_support::{TempDir, Value, block_on, execute, open};

    fn player() -> ItemOwner {
        ItemOwner::Player(PlayerId::new(1).unwrap())
    }

    /// Every owner there is, read back from its columns.
    #[test]
    fn an_owner_is_read_back_from_its_columns() {
        let edge = game_voxel::WORLD_HALF_EXTENT;
        for owner in [
            player(),
            ItemOwner::Block(RealmId::MAIN, BlockPos::new(5, -3, -700)),
            ItemOwner::Block(
                RealmId::MAIN,
                BlockPos::new(-edge, game_voxel::WORLD_MIN_Y, edge - 1),
            ),
            ItemOwner::Item(ItemId::new(77).unwrap()),
            ItemOwner::Lying(RealmId::MAIN, ChunkPos::new(-4, 2, 9)),
            ItemOwner::Aside(PlayerId::new(9).unwrap(), NonZeroU8::new(3).unwrap()),
        ] {
            let (kind, id) = owner.columns();
            assert_eq!(owner_from_db(kind, id).unwrap(), owner);
        }
        for (kind, id) in [(0, 0), (1, 0), (1, i64::MAX), (2, -1), (4, 256), (9, 1)] {
            assert!(owner_from_db(kind, id).is_err(), "{kind}/{id}");
        }
    }

    #[test]
    fn stacks_alike_are_counted_together_by_holder() {
        let temp = TempDir::new("probe-stacks");
        let chest = ItemOwner::Block(RealmId::MAIN, BlockPos::new(1, 2, 3));
        let bag = ItemOwner::Item(ItemId::new(1).unwrap());
        const INSERT: &str = "INSERT INTO item (item_id, type_name, quantity, owner_kind, owner_id, slot, data) \
                              VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
        block_on(async {
            let db = open(&temp).await;
            for (item, owner, slot, name, quantity, data) in [
                (1, player(), 0, "a:bag", 1, None),
                (2, player(), 1, "a:dust", 33, None),
                (3, player(), 2, "a:dust", 5, None),
                (4, player(), 3, "a:dust", 40, Some(vec![1])),
                (5, chest, 0, "a:dust", 64, None),
                (6, bag, 0, "a:dust", 200, None),
                (7, player(), 5, "a:rod", 1, None),
            ] {
                let (kind, id) = owner.columns();
                let values = vec![
                    Value::Int(item),
                    Value::Text(name),
                    Value::Int(quantity),
                    Value::Int(kind),
                    Value::Int(id),
                    Value::Int(slot),
                    data.map_or(Value::Null, Value::Blob),
                ];
                execute(&db, INSERT, values).await.unwrap();
            }
            db.close().await.unwrap();
        });
        let mut probe = WorldProbe::open(&temp.db()).unwrap().unwrap();
        let largest: Vec<(String, Option<String>, u64)> = (probe.largest_stacks().unwrap())
            .into_iter()
            .map(|one| (one.item, one.inside, one.quantity))
            .collect();
        let named = |name: &str| Some(name.to_owned());
        assert_eq!(
            largest,
            [
                ("a:bag".to_owned(), None, 1),
                ("a:dust".to_owned(), None, 64),
                ("a:dust".to_owned(), named("a:bag"), 200),
                ("a:rod".to_owned(), None, 1),
            ]
        );
        let alike = |holder, slots, total| AlikeStacks {
            holder,
            slots,
            total,
        };
        // The one that carries something is counted alone.
        let mut slots = probe.stacks_past(("a:dust", None), 16, 10).unwrap();
        slots.sort_by_key(|one| one.total);
        assert_eq!(
            slots,
            [
                alike(player(), 2, 38),
                alike(player(), 1, 40),
                alike(chest, 1, 64)
            ]
        );
        assert_eq!(
            probe
                .stacks_past(("a:dust", Some("a:bag")), 64, 10)
                .unwrap(),
            [alike(bag, 1, 200)]
        );
        assert_eq!(probe.stacks_past(("a:dust", None), 64, 10).unwrap(), []);
        assert_eq!(probe.stacks_past(("a:dust", None), 16, 1).unwrap().len(), 1);
        let holder = ItemId::new(1).unwrap();
        assert_eq!(probe.place_of(holder).unwrap(), Some((player(), 0)));
        assert_eq!(probe.place_of(ItemId::new(99).unwrap()).unwrap(), None);
    }
}
