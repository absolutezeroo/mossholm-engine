//! How a menu opens (`appears` in its look): what is in it comes from a little aside, and a veil over it goes
//! away, each only if the look says so.
//!
//! The menu is whole and used from the first frame: the veil lets every click through, and the focus is
//! placed before anything moves. The menu before it is gone already. Its background does not move, or its
//! edge would show.

use bevy::prelude::*;
use bevy::ui::UiTransform;
use game_content::screens::{Appears, Curve};

use crate::texts::InterfaceSettings;
use crate::ui::look::text_colour;
use crate::ui::theme::UiTheme;

/// On the root of a menu that is opening.
#[derive(Component, Debug)]
pub(crate) struct Appearing {
    gone: f32,
    lasts: f32,
    curve: Curve,
    from: Vec2,
    /// What comes from there.
    inside: Vec<Entity>,
    veil: Option<(Entity, Color)>,
}

impl Appearing {
    /// Where what is inside is, and how much of the veil is left.
    fn now(&self) -> (UiTransform, f32) {
        let left = 1.0 - self.curve.at(self.gone / self.lasts);
        let at = self.from * left;
        let place = UiTransform::from_translation(Val2::px(at.x, at.y));
        (place, left)
    }
}

/// Opens the menu `root`, just built: `inside` is what is in it over its background, `veiled` whether what was
/// there before may be hidden.
pub(crate) fn start(
    world: &mut World,
    root: Entity,
    inside: Vec<Entity>,
    appears: &Appears,
    veiled: bool,
) {
    let settings = world.get_resource::<InterfaceSettings>();
    let veil = appears.veil.as_deref().filter(|_| veiled);
    if settings.is_some_and(|settings| settings.less_motion)
        || veil.is_none() && appears.from.is_none()
        || world.get_entity(root).is_err()
    {
        return;
    }
    let veil = veil.map(|colour| {
        let theme = world.resource::<UiTheme>();
        let colour = text_colour(Some(colour), theme, theme.backdrop);
        let node = Node {
            position_type: PositionType::Absolute,
            left: px(0),
            top: px(0),
            width: percent(100),
            height: percent(100),
            ..default()
        };
        let over = ZIndex(i32::MAX);
        let veil = (
            node,
            BackgroundColor(colour),
            over,
            Pickable::IGNORE,
            ChildOf(root),
        );
        (world.spawn(veil).id(), colour)
    });
    let appearing = Appearing {
        gone: 0.0,
        lasts: f32::from(appears.ms.max(1)) / 1000.0,
        curve: appears.curve,
        from: appears
            .from
            .map_or(Vec2::ZERO, |at| Vec2::new(f32::from(at.x), f32::from(at.y))),
        inside,
        veil,
    };
    // In its first place before it is first drawn.
    let (first, _) = appearing.now();
    for entity in &appearing.inside {
        if let Some(mut place) = world.get_mut::<UiTransform>(*entity) {
            *place = first;
        }
    }
    world.entity_mut(root).insert(appearing);
}

pub(super) fn follow(
    time: Res<'_, Time<Real>>,
    settings: Option<Res<'_, InterfaceSettings>>,
    mut menus: Query<'_, '_, (Entity, &mut Appearing)>,
    mut places: Query<'_, '_, &mut UiTransform>,
    mut veils: Query<'_, '_, &mut BackgroundColor>,
    mut commands: Commands<'_, '_>,
) {
    let less = settings.is_some_and(|settings| settings.less_motion);
    for (root, mut appearing) in &mut menus {
        appearing.gone += time.delta_secs();
        let ends = less || appearing.gone >= appearing.lasts;
        let (place, left) = if ends {
            (UiTransform::IDENTITY, 0.0)
        } else {
            appearing.now()
        };
        for entity in &appearing.inside {
            if let Ok(mut at) = places.get_mut(*entity) {
                at.set_if_neq(place);
            }
        }
        if let Some((veil, colour)) = appearing.veil
            && let Ok(mut shown) = veils.get_mut(veil)
        {
            shown.set_if_neq(BackgroundColor(colour.with_alpha(colour.alpha() * left)));
            if ends {
                commands.entity(veil).try_despawn();
            }
        }
        if ends {
            commands.entity(root).try_remove::<Appearing>();
        }
    }
}

pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        follow
            .after(super::button::ButtonsPainted)
            .in_set(crate::schedule::ClientSet::Motion),
    );
}
