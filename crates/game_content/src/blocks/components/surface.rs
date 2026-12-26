//! `surface` and `climbable` (ADR 0051): how each state of a block moves the bodies on it.

use super::{Component, Height, Speed, of_state};
use crate::blocks::BlockEntry;

/// A `surface` component's values, ordinary ground's for a field left out; `None` for any
/// other component.
fn surface_of(component: &Component) -> Option<game_voxel::surface::Surface> {
    let Component::Surface {
        slip,
        speed,
        jump,
        bounce,
        sneak_bounce,
        bounce_max,
        sprint,
    } = component
    else {
        return None;
    };
    let ground = game_voxel::surface::Surface::DEFAULT;
    Some(game_voxel::surface::Surface {
        slip: slip.unwrap_or(ground.slip),
        speed: speed.unwrap_or(ground.speed),
        jump: jump.unwrap_or(ground.jump),
        bounce: bounce.unwrap_or(ground.bounce),
        sneak_bounce: sneak_bounce.unwrap_or(ground.sneak_bounce),
        // One out of range is no cap here, and an error of `surface_problems`.
        bounce_max: bounce_max
            .and_then(|Height(blocks)| thousandths(blocks, game_voxel::surface::MAX_BOUNCE_HEIGHT))
            .unwrap_or(ground.bounce_max),
        sprint: sprint.unwrap_or(ground.sprint),
    })
}

/// What is wrong with a `surface` component's values (ADR 0051), one message per field out of
/// its range.
pub(super) fn surface_problems(component: &Component) -> Vec<String> {
    let Some(surface) = surface_of(component) else {
        return Vec::new();
    };
    let mut problems = Vec::new();
    if !(game_voxel::surface::MIN_SLIP..=game_voxel::surface::MAX_SLIP).contains(&surface.slip) {
        problems.push(format!(
            "`slip: {}` is not a slipperiness from {} (ordinary ground) to {}",
            surface.slip,
            game_voxel::surface::MIN_SLIP,
            game_voxel::surface::MAX_SLIP
        ));
    }
    for (field, value) in [("speed", surface.speed), ("jump", surface.jump)] {
        if value > game_voxel::surface::MAX_SURFACE_FACTOR {
            problems.push(format!(
                "`{field}: {value}` is past {} (thousandths of the ordinary)",
                game_voxel::surface::MAX_SURFACE_FACTOR
            ));
        }
    }
    for (field, value) in [
        ("bounce", surface.bounce),
        ("sneak_bounce", surface.sneak_bounce),
    ] {
        if value > game_voxel::surface::MAX_BOUNCE {
            problems.push(format!(
                "`{field}: {value}` is past {} (hundredths of the landing speed)",
                game_voxel::surface::MAX_BOUNCE
            ));
        }
    }
    if let Component::Surface {
        bounce_max: Some(Height(blocks)),
        ..
    } = component
        && thousandths(*blocks, game_voxel::surface::MAX_BOUNCE_HEIGHT).is_none()
    {
        problems.push(format!(
            "`bounce_max: {blocks}` is not a height from 0 to {} blocks",
            f64::from(game_voxel::surface::MAX_BOUNCE_HEIGHT) / 1000.0
        ));
    }
    problems
}

/// Each state's movement surface (ADR 0051), in state index order: its `surface` component,
/// or ordinary ground. The registry keeps none when every state is ordinary ground.
pub(in crate::blocks) fn type_surface(
    block: &BlockEntry,
    def: &game_voxel::registry::BlockTypeDef,
) -> Vec<game_voxel::surface::Surface> {
    (0..def.state_keys().len())
        .map(|index| {
            of_state(block, def, index)
                .into_iter()
                .find_map(surface_of)
                .unwrap_or(game_voxel::surface::Surface::DEFAULT)
        })
        .collect()
}

/// The speed a file wrote in field `name` in thousandths of a block per second, `ordinary` when
/// left out; past `max` (or below 0, or no number), a message in `problems`.
pub(super) fn speed_of(
    name: &str,
    written: Option<Speed>,
    ordinary: u16,
    max: u16,
    problems: &mut Vec<String>,
) -> u16 {
    let Some(Speed(value)) = written else {
        return ordinary;
    };
    thousandths(value, max).unwrap_or_else(|| {
        problems.push(format!(
            "`{name}: {value}` is not a speed from 0 to {} blocks per second",
            f64::from(max) / 1000.0
        ));
        ordinary
    })
}

/// `value` in thousandths, to the nearest; `None` outside 0 to `max` thousandths, or no number.
pub(super) fn thousandths(value: f64, max: u16) -> Option<u16> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked to lie in 0 to `max`, a `u16`, which a NaN does not"
    )]
    (0.0..=f64::from(max) / 1000.0)
        .contains(&value)
        .then(|| (value * 1000.0).round() as u16)
}

/// A `climbable` component's climb, the ordinary one's value for a field left out, or one
/// message per speed out of range; `None` for any other component.
pub(super) fn climb_of(
    component: &Component,
) -> Option<Result<game_voxel::surface::Climb, Vec<String>>> {
    let Component::Climbable {
        up,
        down,
        sideways,
        sneak_down,
        push,
        jump,
    } = component
    else {
        return None;
    };
    let ordinary = game_voxel::surface::Climb::DEFAULT;
    let mut problems = Vec::new();
    let mut speed = |name: &str, written: Option<Speed>, ordinary: u16| {
        speed_of(
            name,
            written,
            ordinary,
            game_voxel::surface::MAX_CLIMB_SPEED,
            &mut problems,
        )
    };
    let climb = game_voxel::surface::Climb {
        up: speed("up", *up, ordinary.up),
        down: speed("down", *down, ordinary.down),
        sideways: speed("sideways", *sideways, ordinary.sideways),
        sneak_down: speed("sneak_down", *sneak_down, ordinary.sneak_down),
        push: push.unwrap_or(ordinary.push),
        jump: jump.unwrap_or(ordinary.jump),
    };
    Some(if problems.is_empty() {
        Ok(climb)
    } else {
        Err(problems)
    })
}

/// How each state is climbed (ADR 0051), in state index order: its `climbable` component. The
/// registry keeps none when no state is.
pub(in crate::blocks) fn type_climb(
    block: &BlockEntry,
    def: &game_voxel::registry::BlockTypeDef,
) -> Vec<Option<game_voxel::surface::Climb>> {
    (0..def.state_keys().len())
        .map(|index| {
            of_state(block, def, index)
                .into_iter()
                .find_map(climb_of)
                .and_then(Result::ok)
        })
        .collect()
}
