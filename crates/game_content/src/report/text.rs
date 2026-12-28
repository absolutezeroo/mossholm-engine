//! The report as text, for `cargo xtask content-report`.

use std::fmt::Write as _;

use game_voxel::registry::{MAX_BLOCK_NAME_LEN, MAX_SNAPSHOT_LEN};

use super::types::describe_mesh;
use super::{ContentReport, MAX_IDS, TypeReport, describe_cells, describe_fluid};
use crate::appearance::MAX_TEXTURE_LAYERS;
use crate::describe::state_summary;

impl ContentReport {
    /// The canonical text: the packs, totals against their caps, then each block type by
    /// name. Same registry, same text, on every machine (`\n` line ends).
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        // `write!` into a `String` cannot fail: its `Result` is dropped with `let _`.
        let _ = writeln!(out, "content report, format {}", self.format);
        if self.packs.is_empty() {
            out.push_str("packs: not recorded\n");
        } else {
            let packs: Vec<String> = self
                .packs
                .iter()
                .map(|pack| format!("{} {}", pack.id, pack.version))
                .collect();
            // In load order (ADR 0011): a later pack's definitions come after.
            let _ = writeln!(out, "packs: {}", packs.join(", "));
        }
        let _ = writeln!(out, "ids: {} / {MAX_IDS}", self.ids);
        let _ = writeln!(out, "block types: {}", self.types);
        let _ = writeln!(out, "item types: {}", self.items);
        let _ = writeln!(out, "bodies: {}", self.bodies.len());
        let _ = writeln!(out, "skies: {}", self.skies.len());
        let _ = writeln!(out, "gauges: {}", self.gauges);
        let _ = writeln!(out, "recipes: {}", self.recipes);
        let _ = writeln!(out, "modes: {}", self.modes);
        let _ = writeln!(
            out,
            "preimage: {} / {MAX_SNAPSHOT_LEN} bytes (shared {}, shape tables {}, tag table {}, \
             item table {}, body table {}, screen table {}, sky table {}, \
             gauge table {}, recipe table {}, mode table {})",
            self.preimage_bytes,
            self.shared_bytes,
            self.shape_table_bytes,
            self.tag_table_bytes,
            self.item_table_bytes,
            self.body_table_bytes,
            self.screen_table_bytes,
            self.sky_table_bytes,
            self.gauge_table_bytes,
            self.recipe_table_bytes,
            self.mode_table_bytes
        );
        if self.untyped_rows > 0 {
            let _ = writeln!(
                out,
                "untyped rows: {} ({} bytes)",
                self.untyped_rows, self.untyped_bytes
            );
        }
        let _ = writeln!(
            out,
            "longest key: {} / {MAX_BLOCK_NAME_LEN} bytes, {}",
            self.longest_key.len(),
            self.longest_key
        );
        let _ = writeln!(
            out,
            "shape tables: {} shapes, {} footprints, {} sets",
            self.shapes, self.footprints, self.shape_sets
        );
        // Ties: the first by name, as the types are sorted.
        let heaviest = self
            .blocks
            .iter()
            .rev()
            .filter_map(|block| Some((block.box_faces?, &block.name)))
            .max_by_key(|(faces, _)| *faces);
        if let Some((faces, name)) = heaviest {
            let _ = writeln!(out, "heaviest mesh: {name}, {}", describe_mesh(faces));
        }
        match self.texture_layers {
            Some(layers) => {
                let _ = writeln!(out, "texture layers: {layers} / {MAX_TEXTURE_LAYERS}");
            }
            None => out.push_str("texture layers: not checked\n"),
        }
        for block in &self.blocks {
            block.write_text(&mut out);
        }
        for body in &self.bodies {
            let _ = writeln!(out, "\nbody {}", body.name);
            if body.players {
                out.push_str("  the players' body\n");
            }
            if body.values.is_empty() {
                out.push_str("  the engine's own in everything\n");
            }
            for (value, said) in &body.values {
                let _ = writeln!(out, "  {value}: {said}");
            }
        }
        for sky in &self.skies {
            let _ = writeln!(out, "\nsky {}", sky.name);
            if sky.world {
                out.push_str("  the sky of worlds\n");
            }
            for (value, said) in &sky.values {
                let _ = writeln!(out, "  {value}: {said}");
            }
        }
        for tag in &self.tags {
            let _ = writeln!(out, "\ntag {}\n  declared in {}", tag.id, tag.declared_in);
            if !tag.description.is_empty() {
                let _ = writeln!(out, "  {}", tag.description);
            }
            if tag.members.is_empty() {
                out.push_str("  members: none (no block joins it: a reader sees an empty set)\n");
            } else {
                let _ = writeln!(out, "  members: {}", tag.members.join(", "));
            }
        }
        out
    }
}

impl TypeReport {
    fn write_text(&self, out: &mut String) {
        let _ = writeln!(out, "\nblock {}", self.name);
        if let Some(file) = &self.defined_in {
            let _ = writeln!(out, "  defined in {file}");
        }
        let product: Vec<String> = self
            .properties
            .iter()
            .map(|p| format!("{} {}", p.name, p.values.len()))
            .collect();
        if product.is_empty() {
            let _ = writeln!(out, "  states: {}", self.states);
        } else {
            let _ = writeln!(out, "  states: {} = {}", self.states, product.join(" x "));
        }
        for property in &self.properties {
            let _ = writeln!(
                out,
                "  property {}: {} (default {})",
                property.name,
                property.values.join(" "),
                property.default
            );
        }
        let _ = writeln!(out, "  ids: {}", self.ids);
        let _ = writeln!(
            out,
            "  longest key: {} bytes, {}",
            self.longest_key.len(),
            self.longest_key
        );
        let _ = writeln!(out, "  preimage: {} bytes", self.preimage_bytes);
        let origin = if self.declared_shapes {
            "declared"
        } else {
            "from flags"
        };
        let _ = writeln!(
            out,
            "  shape sets: {}, {origin}, digest {}",
            self.shape_sets, self.shapes_digest
        );
        if let Some(faces) = self.box_faces {
            let _ = writeln!(out, "  mesh: {}", describe_mesh(faces));
        }
        let _ = writeln!(out, "  support: {}", self.support);
        if !self.support_on.is_empty() {
            let _ = writeln!(out, "  on: {}", self.support_on.join(", "));
        }
        if let Some(group) = &self.connects {
            let _ = writeln!(out, "  connects: {group}");
        }
        if let Some(cap) = self.sky_cap {
            let _ = writeln!(out, "  sky cap: {cap}");
        }
        if let Some(solid_from) = self.branching {
            let _ = writeln!(out, "  branching: collides from radius {solid_from}");
        }
        if let Some(fluid) = &self.fluid {
            let _ = writeln!(out, "  fluid: {}", describe_fluid(fluid));
        }
        if self.holds_fluid {
            let _ = writeln!(out, "  holds fluid");
        }
        if let Some(leaves) = &self.leaves {
            let _ = writeln!(out, "  leaves: {leaves}");
        }
        if let Some(mining) = &self.mining {
            let _ = writeln!(out, "  mining: {mining}");
        }
        if !self.cells.is_empty() {
            let _ = writeln!(
                out,
                "  other cells: {}; placed by {}",
                describe_cells(&self.cells),
                self.placed_by
            );
        }
        for (component, written) in &self.components {
            let _ = writeln!(out, "  component {component}: {written}");
        }
        if let Some(slots) = self.slots {
            let _ = writeln!(out, "  holds stacks: {slots} slots");
        }
        for alias in &self.aliases {
            let _ = writeln!(out, "  alias: {alias}");
        }
        for alias in &self.property_aliases {
            let _ = writeln!(out, "  property alias: {} -> {}", alias.from, alias.to);
        }
        for alias in &self.value_aliases {
            let _ = writeln!(
                out,
                "  value alias: {} {} -> {}",
                alias.property, alias.from, alias.to
            );
        }
        for state in &self.state_details {
            let _ = writeln!(
                out,
                "  state {} {}: {}",
                state.id,
                state.key,
                state_summary(
                    &state.flags,
                    &state.support,
                    [state.emits, state.dampens],
                    state.surface,
                    state.climb,
                    &state.motion
                )
            );
        }
    }
}
