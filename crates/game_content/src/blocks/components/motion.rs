//! The components that move bodies: `drag`, `carries` and `lift` (ADR 0051), and `field` (ADR 0093),
//! checked and compiled into each state's [`Motion`], their directions turned as the state is.

use std::ops::RangeInclusive;

use game_voxel::{
    Face,
    motion::{
        Carry, Drag, FIELD_SPEEDS, FIELD_STRENGTHS, Field, Lift, MAX_DRAG_SPEED, MAX_FIELD_REACH,
        MAX_LIFT_REACH, MAX_LIFT_TIME_MS, MAX_MOTION_SPEED, Motion,
    },
    registry::BlockTypeDef,
    shape::CellTurn,
};

use super::surface::{speed_of, thousandths};
use super::{Component, FieldFalloff, FieldMode, Speed, of_state, state_values};
use crate::blocks::BlockEntry;
use crate::blocks::shapes::{LocalFace, turn_of};

/// What is wrong with a component's values, one message per field; nothing for a component
/// that moves no body.
pub(super) fn problems(component: &Component) -> Vec<String> {
    let mut problems = Vec::new();
    add(
        component,
        CellTurn::IDENTITY,
        &mut Motion::default(),
        &mut problems,
    );
    if let Component::Carries {
        direction: Some(direction @ (LocalFace::Up | LocalFace::Down)),
        ..
    } = component
    {
        problems.push(format!(
            "`direction: {}` is not a side: a block carries what stands on it sideways",
            direction.name()
        ));
    }
    problems
}

/// What each state of `def` does to a body's motion, in state index order. The registry keeps
/// none when no state does anything.
pub(in crate::blocks) fn type_motion(block: &BlockEntry, def: &BlockTypeDef) -> Vec<Motion> {
    (0..def.state_keys().len())
        .map(|index| {
            let turn = turn_of(&state_values(def, index));
            let mut motion = Motion::NONE;
            for component in of_state(block, def, index) {
                add(component, turn, &mut motion, &mut Vec::new());
            }
            motion
        })
        .collect()
}

/// Adds to `motion` what `component` does in a state turned by `turn`, a field left out taking
/// its ordinary value, and to `problems` a message per value out of range.
fn add(component: &Component, turn: CellTurn, motion: &mut Motion, problems: &mut Vec<String>) {
    let toward = |direction: Option<LocalFace>, ordinary: LocalFace| {
        turn.face(direction.unwrap_or(ordinary).face())
    };
    match component {
        Component::Drag {
            speed,
            fall,
            rise,
            jump,
            sprint,
            sneaking,
        } => {
            let none = Drag::NONE;
            for (name, value) in [("speed", speed), ("jump", jump)] {
                if let Some(value) = value.filter(|value| *value > 1000) {
                    problems.push(format!(
                        "`{name}: {value}` is past 1000 (thousandths of the ordinary)"
                    ));
                }
            }
            let drag = Drag {
                speed: speed.unwrap_or(none.speed),
                fall: speed_of("fall", *fall, none.fall, MAX_DRAG_SPEED, problems),
                rise: speed_of("rise", *rise, none.rise, MAX_DRAG_SPEED, problems),
                jump: jump.unwrap_or(none.jump),
                sprint: sprint.unwrap_or(none.sprint),
                sneaking: sneaking.unwrap_or(none.sneaking),
            };
            motion.drag = Some(drag);
        }
        Component::Carries {
            speed,
            direction,
            walking,
            sneaking,
        } => {
            let carry = Carry {
                toward: toward(*direction, LocalFace::Front),
                speed: speed_of("speed", *speed, 2000, MAX_MOTION_SPEED, problems),
                walking: walking.unwrap_or(true),
                sneaking: sneaking.unwrap_or(true),
            };
            // A block facing up or down has no side to carry to.
            motion.carry = (!matches!(carry.toward, Face::NegY | Face::PosY)).then_some(carry);
        }
        Component::Lift {
            speed,
            direction,
            time_ms,
            reach,
            fades,
            floats,
            sneaking,
        } => {
            if let Some(time) = time_ms.filter(|time| *time > MAX_LIFT_TIME_MS) {
                problems.push(format!(
                    "`time_ms: {time}` is past {MAX_LIFT_TIME_MS} milliseconds"
                ));
            }
            if let Some(reach) = reach.filter(|reach| *reach > MAX_LIFT_REACH) {
                problems.push(format!("`reach: {reach}` is past {MAX_LIFT_REACH} cells"));
            }
            motion.lift = Some(Lift {
                toward: toward(*direction, LocalFace::Up),
                speed: speed_of("speed", *speed, 5000, MAX_MOTION_SPEED, problems),
                time_ms: time_ms.unwrap_or(500),
                reach: reach.unwrap_or(0),
                fades: fades.unwrap_or(false),
                floats: floats.unwrap_or(false),
                sneaking: sneaking.unwrap_or(true),
            });
        }
        Component::Field {
            mode,
            reach,
            strength,
            falloff,
            max_speed,
        } => {
            let repels = *mode == FieldMode::Repel;
            if !(1..=MAX_FIELD_REACH).contains(reach) {
                problems.push(format!(
                    "`reach: {reach}` is not from 1 to {MAX_FIELD_REACH} blocks"
                ));
            }
            if repels && *falloff == Some(FieldFalloff::None) {
                problems.push(
                    "`falloff: none` beside `mode: repel`: what falls on the edge of its reach would \
                     jump there for ever; leave it out"
                        .to_owned(),
                );
            }
            let field = Field {
                repels,
                reach: *reach,
                strength: in_range("strength", *strength, &FIELD_STRENGTHS, problems),
                fades: repels || *falloff != Some(FieldFalloff::None),
                max_speed: max_speed.map_or(4000, |speed| {
                    in_range("max_speed", speed, &FIELD_SPEEDS, problems)
                }),
            };
            // One out of range is an error of the block already.
            motion.field = field.is_valid().then_some(field);
        }
        _ => {}
    }
}

/// The number a file wrote in field `name`, in thousandths; outside `range` (or no number), the least of it
/// and a message in `problems`.
fn in_range(
    name: &str,
    Speed(value): Speed,
    range: &RangeInclusive<u16>,
    problems: &mut Vec<String>,
) -> u16 {
    let (least, most) = (*range.start(), *range.end());
    thousandths(value, most)
        .filter(|thousandths| range.contains(thousandths))
        .unwrap_or_else(|| {
            problems.push(format!(
                "`{name}: {value}` is not from {} to {}",
                f64::from(least) / 1000.0,
                f64::from(most) / 1000.0
            ));
            least
        })
}
