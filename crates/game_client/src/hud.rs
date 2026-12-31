//! What the packs show over the game of the player's gauges (ADR 0086) and of what scripts say to them
//! (`docs/specs/displays.md`): each display ([`crate::looks::Huds`]) is built as the player enters the world, and
//! [`follow`] keeps it in step with what the server told ([`ToldGauges`], [`ToldDisplays`]), computing what time
//! changes. Which gauges there are, and what scripts may say, is the world's; where and how they show is the packs'
//! alone.

use bevy::prelude::*;
use game_content::screens::ValueKind;
use game_protocol::{ScreenValue, printable};
use game_sim::{GaugeNames, Tick};

use crate::ClientPhase;
use crate::looks::{
    self, DrawAgain, DrawnAgain, Facts, HudFill, HudShown, HudText, HudWords, Huds, Measure,
    MenuLook, Menus, Parts, Reads, Said,
};
use crate::net::inventory::ServerScreens;
use crate::player::control::OwnMode;
use crate::schedule::ClientSet;
use crate::session::{ToldDisplays, ToldGauges};
use crate::texts::Texts;
use crate::ui::look::opened;
use crate::ui::places::{CROWDED, LeftOut};
use crate::ui::rich::Worded;
use crate::ui::theme::UiTheme;

#[cfg(test)]
mod tests;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ToldGauges>()
        .init_resource::<ToldDisplays>()
        .init_resource::<ServerScreens>()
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

/// What `hud` reads and when it is shown; `None` for one about a gauge or a screen the world has not, of which nothing
/// is.
fn shown<'a>(
    hud: &'a MenuLook,
    gauges: &'a GaugeNames,
    screens: &'a ServerScreens,
) -> Option<(Reads<'a>, HudShown)> {
    let reads = Reads::of(hud, gauges, &screens.0)?;
    let shown = reads.whole(hud.look.root.visible_if.as_deref())?;
    Some((reads, shown))
}

/// The displays that this world may show.
pub(crate) fn of_this_world<'a>(
    huds: &'a Huds,
    gauges: &'a GaugeNames,
    screens: &'a ServerScreens,
) -> impl Iterator<Item = &'a MenuLook> {
    (huds.0.iter()).filter(move |hud| shown(hud, gauges, screens).is_some())
}

fn spawn(
    mut commands: Commands<'_, '_>,
    huds: Res<'_, Huds>,
    (gauges, screens): (Option<Res<'_, GaugeNames>>, Res<'_, ServerScreens>),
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
        let Some((reads, shown)) = shown(hud, &gauges, &screens) else {
            // One of a gauge the world has not is of a pack that is not played: only a name of a file may be wrong.
            if let Some(shows) = &hud.shows {
                warn!(
                    hud = %hud.id,
                    "not shown: this world has no screen `{shows}` of values alone"
                );
            }
            continue;
        };
        let marks = (shown, DespawnOnExit(ClientPhase::InGame), DrawnAgain);
        looks::spawn_hud(&mut commands, hud, marks, parts, reads);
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

/// What a number is now.
struct Reading {
    now: i32,
    /// Between which it is for this player.
    bounds: (i32, i32),
    /// How much of it a player reads as 1: a gauge is in thousandths.
    unit: i32,
}

/// Shows, hides, fills and writes what follows a gauge, or what a script says. Nothing is written that did not change.
pub(crate) fn follow(
    (told, displays): (Res<'_, ToldGauges>, Res<'_, ToldDisplays>),
    gauges: Res<'_, GaugeNames>,
    tick: Res<'_, Tick>,
    mode: OwnMode<'_, '_>,
    mut shown: Query<'_, '_, (&HudShown, &mut Node), Without<HudFill>>,
    mut fills: Query<'_, '_, (&HudFill, &mut Node), Without<HudShown>>,
    mut texts: Query<'_, '_, (&HudText, &mut Text)>,
    mut sentences: Query<'_, '_, (&HudWords, &mut Worded)>,
) {
    let said = |said: Said| displays.value(said.screen, said.value);
    let read = |measure: Measure| match measure {
        Measure::Gauge(number) => {
            let (_, bounds) = gauges.get(number)?;
            let (now, bounds) = told.value(number, *tick, bounds)?;
            Some(Reading {
                now,
                bounds: (bounds.min, bounds.max),
                unit: 1000,
            })
        }
        Measure::Said(of) => match (of.kind, said(of)?) {
            (ValueKind::Number { min, max }, ScreenValue::Number(now)) => Some(Reading {
                now: *now,
                bounds: (min, max),
                unit: 1,
            }),
            _ => None,
        },
    };
    for (condition, mut node) in &mut shown {
        let holds = match *condition {
            HudShown::Told => told.0.is_some(),
            HudShown::Display(screen) => displays.is_shown(screen),
            HudShown::Mode(rule) => told.0.is_some() && rule.holds(mode.rules()),
            HudShown::Flag(flag) => said(flag) == Some(&ScreenValue::Flag(true)),
            HudShown::Compares(measure, compare, mark) => read(measure).is_some_and(|number| {
                compare.holds(number.now.into(), mark.between(number.bounds, number.unit))
            }),
        };
        let display = if holds { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    for (fill, mut node) in &mut fills {
        let fraction = read(fill.by).map_or(0.0, |number| share(number.now, number.bounds));
        let (width, height) = opened(fill.toward, fraction);
        if node.width != width || node.height != height {
            node.width = width;
            node.height = height;
        }
    }
    let words = |follows: &HudText| {
        if let Measure::Said(of) = follows.says
            && let Some(ScreenValue::Text(words)) = said(of)
        {
            // On one line, whatever a mod writes: it wraps where the look says.
            return printable(words.as_str());
        }
        read(follows.says).map_or_else(String::new, |number| {
            let now = if follows.max {
                number.bounds.1
            } else {
                number.now
            };
            written(now, number.unit)
        })
    };
    for (follows, mut text) in &mut texts {
        let words = words(follows);
        if text.0 != words {
            text.0 = words;
        }
    }
    for (HudWords(follows), mut sentence) in &mut sentences {
        let args: Vec<String> = follows.iter().map(words).collect();
        if sentence.args != args {
            sentence.args = args;
        }
    }
}

/// How far `value` is from the first of `bounds` to the second, 0 to 1.
fn share(value: i32, (min, max): (i32, i32)) -> f32 {
    let room = f64::from(max) - f64::from(min);
    if room <= 0.0 {
        return 0.0;
    }
    ((f64::from(value) - f64::from(min)) / room) as f32
}

/// A value as a player reads it, in whole numbers of `unit`: what is left of a last one still counts.
fn written(value: i32, unit: i32) -> String {
    let whole = value.div_euclid(unit) + i32::from(value.rem_euclid(unit) != 0);
    whole.to_string()
}
