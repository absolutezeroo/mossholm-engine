//! What the packs show over the game of the player's gauges (ADR 0086): each display
//! ([`crate::looks::Huds`]) is built as the player enters the world, and [`follow`] keeps it in step
//! with what the server told ([`ToldGauges`]), computing what time changes. Which gauges there are is
//! the world's; where and how they show is the packs' alone.

use bevy::prelude::*;
use game_content::gauges::GaugeBounds;
use game_content::screens::{Compare, Direction, HudCondition, Mark};
use game_protocol::GaugesNow;
use game_sim::{Flow, GaugeNames, Tick};

use crate::ClientPhase;
use crate::looks::{self, Huds, Menus, Parts};
use crate::player::control::Hotbar;
use crate::schedule::ClientSet;
use crate::texts::Texts;
use crate::ui::look::opened;
use crate::ui::theme::UiTheme;

#[cfg(test)]
mod tests;

/// What the server last told of the player's gauges.
#[derive(Resource, Default, Clone, PartialEq, Eq, Debug)]
pub(crate) struct ToldGauges(pub Option<GaugesNow>);

impl ToldGauges {
    /// The value at `tick` of the gauge `number`, in thousandths; `None` when it was not told.
    fn value(&self, number: usize, tick: Tick, bounds: GaugeBounds) -> Option<i32> {
        let told = self.0.as_ref()?;
        let gauge =
            (told.gauges.as_slice().iter()).find(|gauge| usize::from(gauge.gauge) == number)?;
        // The numbers of ticks go round. A message ahead of this client's tick counts as now.
        let passed = tick.0.wrapping_sub(told.tick);
        let passed = if passed > u32::MAX / 2 { 0 } else { passed };
        let flow = Flow::moving(gauge.value, gauge.rate, 0);
        Some(flow.value(u64::from(passed), bounds))
    }
}

/// An element shown only while this holds.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HudShown {
    /// The server told the gauges.
    Told,
    /// They were told, and the player pays for the blocks it places.
    Pays,
    Gauge(usize, Compare, Mark),
}

impl HudShown {
    /// The `condition` of a display of `pack`; `None` when it is about a gauge the world has not.
    pub fn of(gauges: &GaugeNames, pack: &str, condition: &str) -> Option<Self> {
        Some(match HudCondition::parse(pack, condition)? {
            HudCondition::Pays => Self::Pays,
            HudCondition::Gauge(gauge, compare, mark) => {
                Self::Gauge(gauges.number(&gauge)?, compare, mark)
            }
        })
    }
}

/// A text saying the value of the gauge of this number.
#[derive(Component, Debug)]
pub(crate) struct HudText(pub usize);

/// The window that reveals as much of a picture or of a bar as a gauge is full.
#[derive(Component, Debug)]
pub(crate) struct HudFill {
    pub gauge: usize,
    pub toward: Direction,
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<ToldGauges>()
        .init_resource::<Huds>()
        .add_systems(OnEnter(ClientPhase::InGame), spawn)
        .add_systems(
            Update,
            follow
                .run_if(in_state(ClientPhase::InGame))
                .run_if(resource_exists::<GaugeNames>)
                // Before the interface's stage: its systems write texts and boxes too, none of these.
                .in_set(ClientSet::Scene),
        );
    crate::session::reset_on_leave::<ToldGauges>(app);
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
        let shown = match hud.look.root.visible_if.as_deref() {
            Some(condition) => HudShown::of(&gauges, &hud.pack, condition),
            None => Some(HudShown::Told),
        };
        // About a gauge the world has not: nothing of it is shown.
        let Some(shown) = shown else {
            continue;
        };
        let marks = (shown, DespawnOnExit(ClientPhase::InGame));
        looks::spawn_hud(&mut commands, hud, marks, parts, &gauges);
    }
}

/// Shows, hides, fills and writes what follows a gauge. Nothing is written that did not change.
pub(crate) fn follow(
    told: Res<'_, ToldGauges>,
    gauges: Res<'_, GaugeNames>,
    tick: Res<'_, Tick>,
    hotbar: Option<Res<'_, Hotbar>>,
    mut shown: Query<'_, '_, (&HudShown, &mut Node), Without<HudFill>>,
    mut fills: Query<'_, '_, (&HudFill, &mut Node), Without<HudShown>>,
    mut texts: Query<'_, '_, (&HudText, &mut Text)>,
) {
    // The value and the bounds of a gauge.
    let gauge = |number: usize| {
        let (_, bounds) = gauges.get(number)?;
        Some((told.value(number, *tick, bounds)?, bounds))
    };
    for (condition, mut node) in &mut shown {
        let holds = match *condition {
            HudShown::Told => told.0.is_some(),
            HudShown::Pays => told.0.is_some() && hotbar.as_ref().is_some_and(|hotbar| hotbar.paid),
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
    for (HudText(number), mut text) in &mut texts {
        let words = gauge(*number).map_or_else(String::new, |(value, _)| written(value));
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
