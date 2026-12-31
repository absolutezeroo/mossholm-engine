//! What the packs show over the game of the player's gauges (ADR 0086): each display
//! ([`crate::looks::Huds`]) is built as the player enters the world, and [`follow`] keeps it in step
//! with what the server told ([`ToldGauges`]), computing what time changes. Which gauges there are is
//! the world's; where and how they show is the packs' alone.

use bevy::prelude::*;
use game_content::gauges::GaugeBounds;
use game_sim::{GaugeNames, Tick};

use crate::ClientPhase;
use crate::looks::{
    self, DrawAgain, DrawnAgain, Facts, HudFill, HudShown, HudText, Huds, MenuLook, Menus, Parts,
};
use crate::player::control::OwnMode;
use crate::schedule::ClientSet;
use crate::session::ToldGauges;
use crate::texts::Texts;
use crate::ui::look::opened;
use crate::ui::places::{CROWDED, LeftOut};
use crate::ui::theme::UiTheme;

#[cfg(test)]
mod tests;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ToldGauges>()
        .init_resource::<Huds>()
        .add_systems(OnEnter(ClientPhase::InGame), spawn)
        .add_systems(DrawAgain, spawn.run_if(in_state(ClientPhase::InGame)))
        .add_systems(
            Update,
            follow
                .run_if(in_state(ClientPhase::InGame))
                .run_if(resource_exists::<GaugeNames>)
                // Before the interface's stage: its systems write texts and boxes too, none of these.
                .in_set(ClientSet::Scene),
        )
        .init_resource::<LeftOut>()
        .add_systems(
            Update,
            tell_left_out
                .run_if(in_state(ClientPhase::InGame))
                .in_set(ClientSet::Ui),
        );
    crate::session::reset_on_leave::<ToldGauges>(app);
}

/// When `hud` is shown; `None` for one about a gauge the world has not, of which nothing is.
fn shown(hud: &MenuLook, gauges: &GaugeNames) -> Option<HudShown> {
    match hud.look.root.visible_if.as_deref() {
        Some(condition) => HudShown::of(gauges, &hud.pack, condition),
        None => Some(HudShown::Told),
    }
}

/// The displays that this world may show.
pub(crate) fn of_this_world<'a>(
    huds: &'a Huds,
    gauges: &'a GaugeNames,
) -> impl Iterator<Item = &'a MenuLook> {
    (huds.0.iter()).filter(|hud| shown(hud, gauges).is_some())
}

fn spawn(
    mut commands: Commands<'_, '_>,
    huds: Res<'_, Huds>,
    gauges: Option<Res<'_, GaugeNames>>,
    menus: Res<'_, Menus>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
    server: Option<Res<'_, AssetServer>>,
) {
    let Some(gauges) = gauges else {
        return;
    };
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    for hud in &huds.0 {
        let Some(shown) = shown(hud, &gauges) else {
            continue;
        };
        let marks = (shown, DespawnOnExit(ClientPhase::InGame), DrawnAgain);
        looks::spawn_hud(&mut commands, hud, marks, parts, &gauges);
    }
}

/// On what says how many displays have no room: how many it says.
#[derive(Component)]
struct SaysLeftOut(usize);

/// Says how many displays there is no room for, in the look `crowded`.
fn tell_left_out(
    left_out: Res<'_, LeftOut>,
    (menus, theme, texts): (Res<'_, Menus>, Res<'_, UiTheme>, Res<'_, Texts>),
    server: Option<Res<'_, AssetServer>>,
    shown: Query<'_, '_, (Entity, &SaysLeftOut)>,
    mut commands: Commands<'_, '_>,
) {
    let LeftOut(count) = *left_out;
    let same = shown.iter().all(|(_, said)| said.0 == count) && shown.is_empty() == (count == 0);
    if same && !(menus.is_changed() || theme.is_changed() || texts.is_changed()) {
        return;
    }
    for (root, _) in &shown {
        commands.entity(root).despawn();
    }
    if count == 0 {
        return;
    }
    let value = |name: &str| match name {
        "words" => Some(texts.say("mossholm.hud.crowded", &[&count])),
        "count" => Some(count.to_string()),
        _ => None,
    };
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let facts = Facts {
        value: &value,
        ..Facts::quiet(Color::NONE)
    };
    let despawn = DespawnOnExit(ClientPhase::InGame);
    if let Some(root) = looks::spawn_over_game(&mut commands, CROWDED, despawn, parts, facts) {
        commands.entity(root).insert(SaysLeftOut(count));
    }
}

/// Shows, hides, fills and writes what follows a gauge. Nothing is written that did not change.
pub(crate) fn follow(
    told: Res<'_, ToldGauges>,
    gauges: Res<'_, GaugeNames>,
    tick: Res<'_, Tick>,
    mode: OwnMode<'_, '_>,
    mut shown: Query<'_, '_, (&HudShown, &mut Node), Without<HudFill>>,
    mut fills: Query<'_, '_, (&HudFill, &mut Node), Without<HudShown>>,
    mut texts: Query<'_, '_, (&HudText, &mut Text)>,
) {
    // The value of a gauge, and between which it is for this player now.
    let gauge = |number: usize| {
        let (_, bounds) = gauges.get(number)?;
        told.value(number, *tick, bounds)
    };
    for (condition, mut node) in &mut shown {
        let holds = match *condition {
            HudShown::Told => told.0.is_some(),
            HudShown::Mode(rule) => told.0.is_some() && rule.holds(mode.rules()),
            HudShown::Gauge(number, compare, mark) => {
                gauge(number).is_some_and(|(value, bounds)| compare.holds(value, mark.on(bounds)))
            }
        };
        let display = if holds { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    for (fill, mut node) in &mut fills {
        let fraction = gauge(fill.gauge).map_or(0.0, |(value, bounds)| share(value, bounds));
        let (width, height) = opened(fill.toward, fraction);
        if node.width != width || node.height != height {
            node.width = width;
            node.height = height;
        }
    }
    for (says, mut text) in &mut texts {
        let words = gauge(says.gauge).map_or_else(String::new, |(value, bounds)| {
            written(if says.max { bounds.max } else { value })
        });
        if text.0 != words {
            text.0 = words;
        }
    }
}

/// How full a gauge is, 0 to 1.
fn share(value: i32, bounds: GaugeBounds) -> f32 {
    let room = f64::from(bounds.max) - f64::from(bounds.min);
    if room <= 0.0 {
        return 0.0;
    }
    ((f64::from(value) - f64::from(bounds.min)) / room) as f32
}

/// A value as a player reads it, in whole numbers: what is left of a last one still counts.
fn written(value: i32) -> String {
    let whole = value.div_euclid(1000) + i32::from(value.rem_euclid(1000) != 0);
    whole.to_string()
}
