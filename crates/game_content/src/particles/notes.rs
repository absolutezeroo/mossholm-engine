//! Warnings that stopped being some as another pack took their place, for the content report. What the files say is
//! compared, not what is drawn: whether smoke reads as danger is for the eyes of who made it.

use super::{Effect, Emitter, Matters, Particles};

/// How much later a warning may be seen than the one it replaces, in seconds: what one does not notice.
const LATER_S: f32 = 0.1;
/// The least share of its length, and of how far it is seen from, that it keeps.
const LEAST_LENGTH: f32 = 0.5;
const LEAST_FAR: f32 = 0.75;
/// Under this, what fades in is not seen yet.
const SEEN_OPACITY: f32 = 0.25;
/// How many moments of a life are looked at.
const MOMENTS: u16 = 20;

impl Particles {
    /// One line for each warning that another effect takes the place of and that warns less.
    #[must_use]
    pub fn notes(&self) -> Vec<String> {
        let warnings = (self.replaced.iter()).filter(|(old, _)| old.matters == Matters::Warning);
        let notes = warnings.filter_map(|(old, new)| {
            let less = warns_less(old, new);
            (!less.is_empty()).then(|| {
                format!(
                    "effect `{}` takes the place of the warning `{}`, and {}",
                    new.name,
                    old.name,
                    less.join(", ")
                )
            })
        });
        notes.collect()
    }
}

fn warns_less(old: &Effect, new: &Effect) -> Vec<String> {
    let mut less = Vec::new();
    if new.matters != Matters::Warning {
        less.push("is no `warning`: it gives way when there are too many particles".to_owned());
    }
    match (first_seen(old), first_seen(new)) {
        (Some(before), Some(now)) if now > before + LATER_S => {
            less.push(format!("is seen after {now:.2} s, not {before:.2}"));
        }
        (Some(_), None) => less.push("is never seen".to_owned()),
        _ => {}
    }
    let (before, now) = (lasts(old), lasts(new));
    if now < before * LEAST_LENGTH {
        less.push(format!("lasts {now:.2} s, not {before:.2}"));
    }
    if new.seen_from < old.seen_from * LEAST_FAR {
        less.push(format!(
            "is seen from {} blocks, not {}",
            new.seen_from, old.seen_from
        ));
    }
    less
}

/// When something of it is seen at the latest, in seconds from its start; `None` when nothing surely is.
fn first_seen(effect: &Effect) -> Option<f32> {
    let each = effect.emitters.iter().filter_map(|emitter| {
        let comes = if emitter.count.least >= 1.0 {
            0.0
        } else if emitter.per_s > 0.0 {
            1.0 / emitter.per_s
        } else {
            return None;
        };
        Some(emitter.delay_s.most + comes + fades_in(emitter)?)
    });
    each.reduce(f32::min)
}

/// How long a particle of `emitter` is there before it shows; `None` when it never does.
fn fades_in(emitter: &Emitter) -> Option<f32> {
    let shows = |life: f32| {
        let opacity = emitter.opacity_over_life.as_ref();
        let size = emitter.size_over_life.as_ref();
        opacity.map_or(1.0, |over| over.at(life)) >= SEEN_OPACITY
            && size.is_none_or(|over| over.at(life) > 0.0)
    };
    let mut moments = (0..=MOMENTS).map(|moment| f32::from(moment) / f32::from(MOMENTS));
    let life = moments.find(|&life| shows(life))?;
    Some(life * emitter.life_s.most)
}

/// How long something of it is there at the least, in seconds.
fn lasts(effect: &Effect) -> f32 {
    let each = effect
        .emitters
        .iter()
        .map(|emitter| emitter.delay_s.least + emitter.lasts_s.least + emitter.life_s.least);
    each.fold(0.0, f32::max)
}
