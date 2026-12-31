//! Who gets the room over the game (`docs/specs/displays.md`): [`arrange`], a function of the window, of what is shown
//! and of what the player chose, and of nothing else. The order in which it is given the displays changes nothing.

use std::cmp::Reverse;

use bevy::math::{Rect, Vec2};
use game_content::screens::{DisplayPlace, Region};

use super::own::OwnPlace;

/// The regions in the order they are filled: the middle of an edge is short of room before a corner is.
const FILLED: [Region; 8] = [
    Region::Bottom,
    Region::Top,
    Region::BottomLeft,
    Region::BottomRight,
    Region::TopLeft,
    Region::TopRight,
    Region::Left,
    Region::Right,
];

/// The window and what is kept free of it, in the interface's pixels.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Room {
    pub window: Vec2,
    /// From the edges.
    pub margin: f32,
    /// Between two displays.
    pub gap: f32,
    /// The side of the square in the middle where the player aims.
    pub clear: f32,
}

impl Room {
    /// What the displays may take.
    fn inside(self) -> Rect {
        let margin = Vec2::splat(self.margin).min(self.window / 2.0);
        Rect::from_corners(margin, self.window - margin)
    }

    fn middle(self) -> Rect {
        Rect::from_center_size(self.window / 2.0, Vec2::splat(self.clear))
    }
}

/// A display that has something to show.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Wants<'a> {
    pub id: &'a str,
    pub place: DisplayPlace,
    pub whole: Vec2,
    /// The size of its shorter form, if it has one.
    pub short: Option<Vec2>,
    /// It never gives way.
    pub stays: bool,
    pub own: OwnPlace,
}

/// What became of a display.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Given {
    Whole(Rect),
    Short(Rect),
    /// There is no room for it.
    NoRoom,
    /// The player hid it.
    Hidden,
}

/// How far a display gave way.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Way {
    Whole,
    Short,
    /// In the region it falls back to, in its shorter form if it has one.
    Moved,
    Out,
}

impl Wants<'_> {
    /// The next way there is for it.
    fn after(&self, way: Way) -> Way {
        let elsewhere = (self.place.or).is_some_and(|or| or != self.place.at);
        match way {
            Way::Whole if self.short.is_some() => Way::Short,
            Way::Whole | Way::Short if elsewhere => Way::Moved,
            _ => Way::Out,
        }
    }

    fn region(&self, way: Way) -> Region {
        match way {
            Way::Moved => self.place.or.unwrap_or(self.place.at),
            _ => self.place.at,
        }
    }

    /// Whether it is its shorter form that is shown.
    fn shortened(&self, way: Way) -> bool {
        way != Way::Whole && self.short.is_some()
    }

    fn size(&self, way: Way) -> Vec2 {
        match self.short {
            Some(short) if way != Way::Whole => short,
            _ => self.whole,
        }
    }
}

/// Displays side by side.
struct Line {
    of: Vec<usize>,
    size: Vec2,
}

/// Gives each of `wants` its place in `room`, in their order.
pub(crate) fn arrange(room: Room, wants: &[Wants<'_>]) -> Vec<Given> {
    let mut given = vec![Given::NoRoom; wants.len()];
    // The middle first: see [`fill`].
    let mut taken = vec![room.middle()];
    let mut ways = Vec::with_capacity(wants.len());
    for (want, given) in wants.iter().zip(&mut given) {
        let own = if want.own.hidden {
            *given = Given::Hidden;
            true
        } else if let Some(place) = want.own.rect(room.window, want.whole) {
            *given = Given::Whole(place);
            taken.push(place);
            true
        } else {
            false
        };
        // Those are out of what follows.
        ways.push((!own).then_some(Way::Whole));
    }
    // Each round, one gives way: it ends.
    loop {
        let mut taken = taken.clone();
        let mut short_of_room = None;
        for region in FILLED {
            short_of_room = fill(room, region, wants, &ways, &mut taken, &mut given);
            if short_of_room.is_some() {
                break;
            }
        }
        let Some(gives_way) = short_of_room else {
            return given;
        };
        if let Some(way) = ways.get_mut(gives_way)
            && let (Some(now), Some(want)) = (*way, wants.get(gives_way))
        {
            let next = want.after(now);
            *way = (next != Way::Out).then_some(next);
            if next == Way::Out
                && let Some(given) = given.get_mut(gives_way)
            {
                *given = Given::NoRoom;
            }
        }
    }
}

/// The place of one that is shown only where the others, as they were `given` theirs, leave room for it.
pub(crate) fn beside(room: Room, want: &Wants<'_>, given: &[Given]) -> Given {
    if let Some(place) = want.own.rect(room.window, want.whole) {
        return Given::Whole(place);
    }
    let mut taken = vec![room.middle()];
    taken.extend(given.iter().filter_map(|given| match given {
        Given::Whole(place) | Given::Short(place) => Some(*place),
        Given::NoRoom | Given::Hidden => None,
    }));
    let region = want.place.at;
    let from = first(room, region, want.whole.y);
    match stand(room, region, want.whole, from, &taken) {
        (place, true) => Given::Whole(place),
        (_, false) => Given::NoRoom,
    }
}

/// Places those of `region` from its edge. The one that has to give way when they do not all fit.
fn fill(
    room: Room,
    region: Region,
    wants: &[Wants<'_>],
    ways: &[Option<Way>],
    taken: &mut Vec<Rect>,
    given: &mut [Given],
) -> Option<usize> {
    let here: Vec<(usize, &Wants<'_>, Way)> = (wants.iter().zip(ways).enumerate())
        .filter_map(|(index, (want, way))| Some((index, want, (*way)?)))
        .filter(|(_, want, way)| want.region(*way) == region)
        .collect();
    let lines = lines(room, region, &here);
    let all = lines.iter().map(|line| line.size.y).sum::<f32>()
        + room.gap * lines.len().saturating_sub(1) as f32;
    let mut from = first(room, region, all);
    for line in &lines {
        let (place, fits) = stand(room, region, line.size, from, taken);
        // The first to give way: the least of them, those from elsewhere before the others.
        let gives_way = (!fits)
            .then(|| {
                (here.iter())
                    .filter(|(_, want, _)| !want.stays)
                    .min_by_key(|(_, want, way)| {
                        let line = want.place.line.map_or(u16::MAX, u16::from);
                        (
                            want.place.priority,
                            *way != Way::Moved,
                            Reverse((line, want.place.order, want.id)),
                        )
                    })
                    .map(|(index, ..)| *index)
            })
            .flatten();
        if gives_way.is_some() {
            return gives_way;
        }
        // One that stays does: over the middle rather than over another, and whatever it covers at the worst.
        let place = if fits {
            place
        } else {
            let but_the_middle = taken.get(1..).unwrap_or_default();
            match stand(room, region, line.size, from, but_the_middle) {
                (over_the_middle, true) => over_the_middle,
                _ => place,
            }
        };
        let mut left = place.min.x;
        for &index in &line.of {
            let (Some(want), Some(Some(way))) = (wants.get(index), ways.get(index)) else {
                continue;
            };
            let size = want.size(*way);
            // The low edge of the line in the lower half, its high one above.
            let top = if from_below(region) {
                place.max.y - size.y
            } else {
                place.min.y
            };
            let at = Rect::from_corners(Vec2::new(left, top), Vec2::new(left, top) + size);
            left += size.x + room.gap;
            if let Some(given) = given.get_mut(index) {
                *given = if want.shortened(*way) {
                    Given::Short(at)
                } else {
                    Given::Whole(at)
                };
            }
        }
        taken.push(place);
        from = if from_below(region) {
            place.min.y - room.gap
        } else {
            place.max.y + room.gap
        };
    }
    None
}

/// Those of a region as lines, from the nearest to the edge. Side by side are those that ask for the same line of
/// `Top` or `Bottom`, as many as the window is wide.
fn lines(room: Room, region: Region, here: &[(usize, &Wants<'_>, Way)]) -> Vec<Line> {
    let mut here = here.to_vec();
    here.sort_by_key(|(_, want, _)| {
        (
            want.place.line.map_or(u16::MAX, u16::from),
            want.place.order,
            want.id,
        )
    });
    let beside = matches!(region, Region::Top | Region::Bottom);
    let mut lines: Vec<(Option<u8>, Line)> = Vec::new();
    for (index, want, way) in here {
        let size = want.size(way);
        if beside
            && want.place.line.is_some()
            && let Some((of, line)) = lines.last_mut()
            && *of == want.place.line
        {
            let width = line.size.x + room.gap + size.x;
            if width <= room.inside().width() {
                line.of.push(index);
                line.size = Vec2::new(width, line.size.y.max(size.y));
                continue;
            }
        }
        let line = Line {
            of: vec![index],
            size,
        };
        lines.push((want.place.line, line));
    }
    lines.into_iter().map(|(_, line)| line).collect()
}

fn from_below(region: Region) -> bool {
    matches!(
        region,
        Region::Bottom | Region::BottomLeft | Region::BottomRight
    )
}

/// Where the first line of `region` begins: its low edge from below, its high one from above.
fn first(room: Room, region: Region, all: f32) -> f32 {
    let inside = room.inside();
    match region {
        Region::TopLeft | Region::Top | Region::TopRight => inside.min.y,
        Region::BottomLeft | Region::Bottom | Region::BottomRight => inside.max.y,
        Region::Left | Region::Right => (room.window.y - all) / 2.0,
    }
}

/// The place of a line of `size` in `region`, `from` there on, clear of what is `taken`; whether it fits.
fn stand(room: Room, region: Region, size: Vec2, from: f32, taken: &[Rect]) -> (Rect, bool) {
    let inside = room.inside();
    let left = match region {
        Region::TopLeft | Region::Left | Region::BottomLeft => inside.min.x,
        Region::Top | Region::Bottom => (room.window.x - size.x) / 2.0,
        Region::TopRight | Region::Right | Region::BottomRight => inside.max.x - size.x,
    }
    .round();
    let from_below = from_below(region);
    let at = |from: f32| {
        let top = if from_below { from - size.y } else { from }.round();
        Rect::from_corners(Vec2::new(left, top), Vec2::new(left, top) + size)
    };
    let mut place = at(from);
    // Past what is in its way, one after the other: each step leaves one behind.
    for _ in 0..=taken.len() {
        let in_the_way = (taken.iter()).find(|other| covers(**other, place, room.gap));
        let Some(other) = in_the_way else {
            break;
        };
        place = at(if from_below {
            other.min.y - room.gap
        } else {
            other.max.y + room.gap
        });
    }
    let half = room.window.y / 2.0;
    let within = match region {
        Region::Top => place.max.y <= half,
        Region::Bottom => place.min.y >= half,
        _ => true,
    };
    // Whole pixels: half of one is no lack of room.
    let bounds = inside.inflate(1.0);
    let fits = within && bounds.contains(place.min) && bounds.contains(place.max);
    if fits {
        return (place, true);
    }
    // At the edge, for one that stays all the same.
    let edge = at(from.clamp(inside.min.y, inside.max.y));
    (edge, false)
}

/// Whether two are nearer than `gap` to each other.
fn covers(a: Rect, b: Rect, gap: f32) -> bool {
    // Rounding takes half a pixel of a gap.
    let near = (gap - 1.0).max(0.0);
    a.min.x < b.max.x + near
        && b.min.x < a.max.x + near
        && a.min.y < b.max.y + near
        && b.min.y < a.max.y + near
        // A middle kept clear that has no size takes no room.
        && a.width() > 0.0
        && a.height() > 0.0
}

#[cfg(test)]
mod tests;
