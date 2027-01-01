//! Players' looks on this client (ADR 0043 and its amendment of 2026-12-21).
//!
//! - What this player declares: the game's defaults with the `appearance` section of
//!   `client.ron` over them ([`AppearanceSettings`], today's stand-in for an account's profile),
//!   kept as `net::appearance::DeclaredAppearance`, which the network sends.
//! - What every player looks like: the server's resolved `game_net::PlayerAppearance`, resolved again
//!   against this client's own files (another version of the pack may differ), drawn through
//!   one row of the looks buffer per distinct look ([`LookTable`]: shared, counted, freed when
//!   no character wears it; row 0 is the default and never freed). A character's row is its
//!   [`LookSlot`], which `light` writes in the high bits of its meshes' `MeshTag`. The parts of its
//!   look are its [`Worn`], which `parts` hangs from its bones, with its body shape, which `spawn` builds.
//! - The items a player wears (`game_net::PlayerWorn`, ADR 0100) are seen over that look, each as its pack says
//!   (`assets/items/`, `worn`): what is drawn is one look again, in a row of the same buffer.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use game_content::skins::WornLook;
use game_net::{PlayerAppearance, PlayerWorn};
use game_protocol::{MAX_LOOK_COLORS, MAX_LOOK_LAYERS, MAX_LOOK_NAME_BYTES, MAX_LOOK_PARTS};
use game_sim::Items;
use game_voxel::ItemTypeId;

use super::PlayerSkins;
use super::held::ItemLooks;
use super::light::LOOK_ROWS;
use super::parts::Worn;
use super::skin::LookRow;
use super::skin_material::{SkinLooks, looks_bytes};
use crate::fields::read::Rule;
use crate::net::appearance::DeclaredAppearance;
use crate::net::players::Character;

/// Rows the looks buffer is made for at first; it doubles when a new look needs more.
const FIRST_CAPACITY: usize = 64;

/// The look this player wants (`appearance` section of `client.ron`): over the game's defaults,
/// a body shape (empty: the default), a layer per category, a palette entry per channel and parts.
/// Names the game does not know are resolved to its defaults, by the server and by every
/// client; nothing here names game content (the code default is empty).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct AppearanceSettings {
    pub shape: String,
    pub layers: BTreeMap<String, String>,
    pub colors: BTreeMap<String, u8>,
    pub parts: BTreeSet<String>,
}

/// A name a look may carry: 1 to 32 bytes of `[a-z0-9_/:]` (the wire's `LookName`).
fn is_look_name(name: &str) -> bool {
    game_protocol::LookName::new(name).is_some()
}

/// The `shape` setting: empty or a look name.
pub struct ShapeName;

impl Rule<String> for ShapeName {
    fn check(&self, value: &String) -> Result<(), String> {
        if value.is_empty() || is_look_name(value) {
            Ok(())
        } else {
            Err(format!(
                "`{value}` is not 1 to {MAX_LOOK_NAME_BYTES} bytes of a-z, 0-9, _, / and :"
            ))
        }
    }

    fn describe(&self) -> Option<String> {
        Some("Empty for the game's default.".to_owned())
    }
}

/// The `layers` setting: at most 8 categories, each naming a layer.
pub struct LayerChoices;

impl Rule<BTreeMap<String, String>> for LayerChoices {
    fn check(&self, value: &BTreeMap<String, String>) -> Result<(), String> {
        if value.len() > MAX_LOOK_LAYERS {
            return Err(format!("at most {MAX_LOOK_LAYERS} categories"));
        }
        match value
            .iter()
            .flat_map(|(k, v)| [k, v])
            .find(|name| !is_look_name(name))
        {
            Some(name) => Err(format!(
                "`{name}` is not 1 to {MAX_LOOK_NAME_BYTES} bytes of a-z, 0-9, _, / and :"
            )),
            None => Ok(()),
        }
    }

    fn describe(&self) -> Option<String> {
        Some(format!(
            "At most {MAX_LOOK_LAYERS} categories, e.g. {{\"hair\": \"hair/long\"}}."
        ))
    }
}

/// The `colors` setting: at most 16 channels, each a palette entry.
pub struct ColorChoices;

impl Rule<BTreeMap<String, u8>> for ColorChoices {
    fn check(&self, value: &BTreeMap<String, u8>) -> Result<(), String> {
        if value.len() > MAX_LOOK_COLORS {
            return Err(format!("at most {MAX_LOOK_COLORS} channels"));
        }
        match value.keys().find(|name| !is_look_name(name)) {
            Some(name) => Err(format!(
                "`{name}` is not 1 to {MAX_LOOK_NAME_BYTES} bytes of a-z, 0-9, _, / and :"
            )),
            None => Ok(()),
        }
    }

    fn describe(&self) -> Option<String> {
        Some(format!(
            "At most {MAX_LOOK_COLORS} channels, each an entry of its palette, e.g. {{\"hair\": 2}}."
        ))
    }
}

/// The `parts` setting: at most 6 names.
pub struct PartNames;

impl Rule<BTreeSet<String>> for PartNames {
    fn check(&self, value: &BTreeSet<String>) -> Result<(), String> {
        if value.len() > MAX_LOOK_PARTS {
            return Err(format!("at most {MAX_LOOK_PARTS} parts"));
        }
        match value.iter().find(|name| !is_look_name(name)) {
            Some(name) => Err(format!(
                "`{name}` is not 1 to {MAX_LOOK_NAME_BYTES} bytes of a-z, 0-9, _, / and :"
            )),
            None => Ok(()),
        }
    }

    fn describe(&self) -> Option<String> {
        Some(format!(
            "At most {MAX_LOOK_PARTS} names, e.g. [\"my_pack:wings\"]."
        ))
    }
}

/// The game's defaults with `settings` over them: what this player declares, within the wire's
/// caps. The categories this game knows come first (the settings' choices, then the defaults
/// of those they leave), then the ones it lacks in the room left (a look made for another game
/// keeps them for a server whose pack has them, but never crowds out this game's own). The shape's body is not declared: no look chooses it, every server puts its own.
/// The game's default parts take the slots the settings' parts leave.
/// The settings themselves are never rewritten.
#[must_use]
pub fn declared_look(
    def: &game_content::skins::SkinsDef,
    settings: &AppearanceSettings,
) -> game_content::skins::Look {
    let shape = if settings.shape.is_empty() {
        def.defaults.shape.clone()
    } else {
        settings.shape.clone()
    };
    let body = def.shapes.get(&shape).map(|s| &s.body);
    let in_body = |category: &String| body.is_some_and(|body| body.contains_key(category));
    let known = |category: &String| def.categories.contains(category);
    let choices = settings.layers.iter().filter(|(c, _)| known(c));
    let defaults = def.defaults.layers.iter();
    let foreign = settings.layers.iter().filter(|(c, _)| !known(c));
    let mut layers = BTreeMap::new();
    for (category, layer) in choices.chain(defaults).chain(foreign) {
        if layers.len() >= MAX_LOOK_LAYERS {
            break;
        }
        if !in_body(category) {
            layers
                .entry(category.clone())
                .or_insert_with(|| layer.clone());
        }
    }
    let mut colors = settings.colors.clone();
    for (channel, &entry) in &def.defaults.colors {
        if colors.len() >= MAX_LOOK_COLORS {
            break;
        }
        colors.entry(channel.clone()).or_insert(entry);
    }
    let slot = |id: &String| def.parts.get(id).map(|part| part.slot.as_str());
    let taken: BTreeSet<_> = settings.parts.iter().filter_map(slot).collect();
    let free = |id: &&String| slot(id).is_none_or(|slot| !taken.contains(slot));
    let mut parts = settings.parts.clone();
    let room = MAX_LOOK_PARTS.saturating_sub(parts.len());
    parts.extend(def.defaults.parts.iter().filter(free).take(room).cloned());
    game_content::skins::Look {
        shape,
        layers,
        colors,
        parts,
    }
}

/// A character's row in the looks buffer.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct LookSlot(pub u16);

/// The looks buffer's rows: one per distinct look worn, counted; row 0 is the default.
#[derive(Clone, Debug)]
pub struct LookTable {
    rows: Vec<LookRow>,
    /// Characters wearing each row (row 0's count is not kept: never freed).
    users: Vec<u32>,
    free: Vec<u16>,
    /// The rows changed since the buffer was last written.
    dirty: bool,
}

impl LookTable {
    /// A table holding only `default` (row 0).
    #[must_use]
    pub fn new(default: LookRow) -> Self {
        Self {
            rows: vec![default],
            users: vec![0],
            free: Vec::new(),
            dirty: false,
        }
    }

    /// The rows, as the buffer holds them.
    #[must_use]
    pub fn rows(&self) -> &[LookRow] {
        &self.rows
    }

    /// The slot of `row` for one more character: a row already worn, else a free one, else a
    /// new one; the default (row 0) past what a mesh's tag may name.
    pub fn acquire(&mut self, row: &LookRow) -> u16 {
        if self.rows.first() == Some(row) {
            return 0;
        }
        let worn = (1..self.rows.len())
            .find(|&i| self.users.get(i).is_some_and(|&n| n > 0) && self.rows.get(i) == Some(row));
        let index = match worn {
            Some(i) => i,
            None => {
                let i = match self.free.pop() {
                    Some(i) => usize::from(i),
                    None if self.rows.len() < LOOK_ROWS => {
                        self.rows.push(*row);
                        self.users.push(0);
                        self.rows.len() - 1
                    }
                    None => return 0,
                };
                if let Some(slot) = self.rows.get_mut(i) {
                    *slot = *row;
                }
                self.dirty = true;
                i
            }
        };
        if let Some(n) = self.users.get_mut(index) {
            *n += 1;
        }
        u16::try_from(index).unwrap_or(0)
    }

    /// One character less wears `slot`; a row nobody wears becomes free.
    pub fn release(&mut self, slot: u16) {
        if slot == 0 {
            return;
        }
        if let Some(n) = self.users.get_mut(usize::from(slot))
            && *n > 0
        {
            *n -= 1;
            if *n == 0 {
                self.free.push(slot);
            }
        }
    }

    /// Whether rows changed since they were last written.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Whether rows changed since the last call.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<AppearanceSettings>()
        .init_resource::<ItemLooks>()
        .add_systems(
            Update,
            (
                declare_look,
                (wear_looks, write_looks)
                    .chain()
                    .run_if(resource_exists::<SkinLooks>),
            )
                .in_set(crate::schedule::ClientSet::Scene),
        )
        .add_observer(release_look);
}

/// Keeps [`DeclaredAppearance`] in step with the settings and the world's game (at start, then on
/// each change).
pub(super) fn declare_look(
    mut commands: Commands<'_, '_>,
    settings: Res<'_, AppearanceSettings>,
    skins: Res<'_, PlayerSkins>,
    declared: Option<Res<'_, DeclaredAppearance>>,
    mut tried: Local<'_, bool>,
) {
    // Once per change: a failure is told once, never every frame.
    if *tried && !settings.is_changed() && !skins.is_changed() {
        return;
    }
    *tried = true;
    match game_sim::appearance_of(&declared_look(&skins.0.def, &settings)) {
        Some(appearance) => {
            if declared.as_deref().map(|d| &d.0) != Some(&appearance) {
                commands.insert_resource(DeclaredAppearance(appearance));
            }
        }
        // The settings are checked as the wire's names; the defaults by `validate_skins`.
        None => warn!("the appearance settings do not fit a look: not declared"),
    }
}

/// What each player looks like, and whether it was drawn so already.
type Seen<'a> = (
    Entity,
    Option<Ref<'a, PlayerAppearance>>,
    Option<Ref<'a, PlayerWorn>>,
    Has<LookSlot>,
);

/// Gives each character the row of what is drawn of it, its body shape and its parts: its look, the replicated one
/// resolved against this client's files (the default without one), and what it wears over it. The default's row (0)
/// when the skin cannot be drawn here.
pub(super) fn wear_looks(
    mut commands: Commands<'_, '_>,
    mut looks: ResMut<'_, SkinLooks>,
    skins: Res<'_, PlayerSkins>,
    (items, item_looks): (Option<Res<'_, Items>>, Res<'_, ItemLooks>),
    characters: Query<'_, '_, Seen<'_>, With<Character>>,
) {
    let def = &skins.0.def;
    // The numbers are of other items, or the items are worn otherwise.
    let otherwise =
        item_looks.is_changed() || items.as_ref().is_some_and(|items| items.is_changed());
    for (character, appearance, worn, drawn) in &characters {
        let changed = appearance.as_ref().is_some_and(|look| look.is_changed())
            || (worn.as_ref()).is_some_and(|worn| {
                worn.is_changed() || (otherwise && !worn.items.as_slice().is_empty())
            });
        if drawn && !changed {
            continue;
        }
        let look = appearance.map_or_else(
            || def.defaults.clone(),
            |appearance| game_content::skins::resolve_look(def, &game_sim::look_of(&appearance.0)),
        );
        // A shape whose model cannot be drawn here, told when it was loaded, is the default one.
        let look = if looks.bodies.contains_key(&look.shape) {
            look
        } else {
            let shape = def.defaults.shape.clone();
            game_content::skins::resolve_look(def, &game_content::skins::Look { shape, ..look })
        };
        let on = (worn.iter().flat_map(|worn| worn.each()))
            .filter_map(|worn| worn_look(worn, items.as_deref(), &item_looks));
        let dressed = def.dressed(&look, on);
        let row = (looks.bodies.get(&look.shape))
            .and_then(|body| body.drawn_row(def, &dressed.look).ok());
        // Acquired now, the old slot given back by `release_look` when this one replaces it
        // (later): a look worn again keeps its row.
        let index = row.map_or(0, |row| looks.table.acquire(&row));
        // A character despawned before this command applies (never today: replicated entities
        // go in `PreUpdate`) keeps its row counted: a row, never a wrong look.
        let worn = Worn {
            overlays_hidden: dressed.hidden,
            shape: dressed.look.shape,
            parts: dressed.look.parts,
        };
        commands
            .entity(character)
            .try_insert((LookSlot(index), worn));
    }
}

/// What the packs of this client say is seen of the item `number` on who wears it, `improved` or not.
fn worn_look<'a>(
    (number, improved): (ItemTypeId, bool),
    items: Option<&Items>,
    looks: &'a ItemLooks,
) -> Option<&'a WornLook> {
    let item = items?.0.get(number)?;
    let look = looks.0.looks.get(&item.name)?;
    let better = look.worn_improved.as_ref().filter(|_| improved);
    Some(better.unwrap_or(&look.worn))
}

/// A slot replaced or removed (the character gone) gives its row back (`Discard`, Bevy 0.20's
/// `Replace`): one release per slot
/// ever inserted, whatever happens in between.
fn release_look(
    trigger: On<'_, '_, bevy::ecs::lifecycle::Discard<LookSlot>>,
    slots: Query<'_, '_, &LookSlot>,
    looks: Option<ResMut<'_, SkinLooks>>,
) {
    if let (Ok(slot), Some(mut looks)) = (slots.get(trigger.entity), looks) {
        looks.table.release(slot.0);
    }
}

/// Writes the rows into the looks buffer when they changed: in place while they fit, a buffer
/// twice as large when they do not (rare: one growth per doubling of distinct looks).
pub(crate) fn write_looks(
    mut looks: ResMut<'_, SkinLooks>,
    mut buffers: ResMut<'_, Assets<ShaderBuffer>>,
) {
    if !looks.table.is_dirty() {
        return;
    }
    let bytes = buffer_bytes(looks.table.rows());
    // Written, then clean: a buffer not there yet is written at its first frame.
    if let Some(mut buffer) = buffers.get_mut(&looks.buffer) {
        match buffer.cast_slice_mut::<u8>() {
            Some(held) if held.len() == bytes.len() => held.copy_from_slice(&bytes),
            _ => *buffer = ShaderBuffer::from(bytes),
        }
        looks.table.take_dirty();
    }
}

/// The looks buffer's bytes for `rows`: a power of two of rows, at least [`FIRST_CAPACITY`],
/// the unused ones zero.
#[must_use]
pub fn buffer_bytes(rows: &[LookRow]) -> Vec<u8> {
    let capacity = rows.len().max(FIRST_CAPACITY).next_power_of_two();
    let mut bytes = looks_bytes(rows);
    bytes.resize(capacity * size_of::<LookRow>(), 0);
    bytes
}

#[cfg(test)]
mod tests;
