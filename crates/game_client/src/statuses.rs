//! What is seen of statuses and harms (ADR 0086), as the packs' `assets/statuses/` and `assets/harms/`
//! say ([`looks`]): the list of the player's own over the game ([`list`]), the colour laid over its view
//! and how that view leans when it is struck ([`veil`]). The harm that strikes each player is noticed
//! once, for all who show it ([`struck`]). What is laid over the bodies, and what they give off and
//! make heard, is in `character::statuses`.
//!
//! All of it is only shown: a player's statuses, and what struck it, are the server's.

use bevy::prelude::*;
use game_content::particles::Rgb;
use game_content::status_looks::{Flash, Tint};

mod list;
pub(crate) mod looks;
pub(crate) mod struck;
mod veil;

use crate::ClientPhase;
use crate::schedule::ClientSet;

/// The `statuses` section (INV-22): `Default` is the code default.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct StatusSettings {
    /// How much of the colours laid over the view, from 0 to 1.
    pub veil: f32,
    /// How much the view leans when its player is struck, from 0 to 1.
    pub lean: f32,
}

impl Default for StatusSettings {
    fn default() -> Self {
        Self {
            veil: 1.0,
            lean: 1.0,
        }
    }
}

/// The windowed client's alone.
pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<looks::Looks>()
        .init_resource::<looks::Reading>()
        .init_resource::<StatusSettings>()
        .add_systems(
            Update,
            (looks::ask_again, looks::take_again)
                .chain()
                .in_set(ClientSet::Controls),
        )
        .add_systems(
            Update,
            (
                // Another player is struck when this frame draws it so.
                struck::notice.after(crate::net::players::smoothing::draw_other_players),
                (
                    veil::lay,
                    veil::lean,
                    (list::show, list::follow)
                        .chain()
                        // It writes the texts of the packs' displays, none of these.
                        .after(crate::hud::follow),
                )
                    .run_if(in_state(ClientPhase::InGame)),
            )
                .chain()
                .in_set(ClientSet::Scene),
        );
}

/// Colours laid one over the other: a linear colour, and how much of it.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Laid {
    pub color: Vec3,
    pub strength: f32,
}

impl Laid {
    /// This, with `strength` of `color` over it.
    fn over(self, color: Rgb, strength: f32) -> Self {
        let strength = strength.clamp(0.0, 1.0);
        let under = self.strength * (1.0 - strength);
        let all = under + strength;
        if all <= 0.0 {
            return self;
        }
        let [red, green, blue] = color;
        let color = Color::srgb_u8(red, green, blue).to_linear();
        let color = Vec3::new(color.red, color.green, color.blue);
        Self {
            color: (self.color * under + color * strength) / all,
            strength: all,
        }
    }

    /// This, with what a status lays over it: at the same moment for all who have it.
    pub fn tint(self, tint: &Tint, seconds: f32) -> Self {
        let share = tint.every_s.map_or(1.0, |every| {
            0.5 - 0.5 * (seconds / every * std::f32::consts::TAU).cos()
        });
        self.over(tint.color, tint.strength * share)
    }

    /// This, with what a harm that struck `ago` seconds ago still lays over it.
    pub fn flash(self, flash: &Flash, ago: f32) -> Self {
        self.over(flash.color, flash.strength * left(ago, flash.for_s))
    }
}

/// How much is left, `ago` seconds after it began, of what goes in `for_s`: from 1 to 0.
fn left(ago: f32, for_s: f32) -> f32 {
    (1.0 - ago / for_s).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests;
