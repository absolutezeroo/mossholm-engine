//! How a type's states move a body: surfaces, climbs and motions, one per state and in range.

use super::*;

/// ADR 0051: a type's surfaces are none or one per state, each in range; a type all of whose
/// states are ordinary ground keeps none (equal meanings are equal values); a state reads its
/// own, ordinary ground elsewhere.
#[test]
fn surfaces_are_one_per_state_and_in_range() {
    use crate::surface::{MAX_BOUNCE, MAX_SLIP, MAX_SURFACE_FACTOR, MIN_SLIP};
    let defs: Vec<BlockDef> = std::iter::once(air())
        .chain(keys(&furnace_type()).iter().map(|key| block(key)))
        .collect();
    let sliding = Surface {
        slip: 980,
        bounce: 40,
        ..Surface::DEFAULT
    };
    // States in index order: facing (4) then lit (2), lit fastest.
    let furnace = BlockTypeDef {
        surface: (0..8)
            .map(|index| {
                if index % 2 == 1 {
                    sliding
                } else {
                    Surface::DEFAULT
                }
            })
            .collect(),
        ..furnace_type()
    };
    let registry = BlockRegistry::with_types(defs.clone(), vec![air_type(), furnace]).unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    assert_eq!(
        registry.surface(id("mossholm:furnace[facing=east,lit=true]")),
        sliding
    );
    assert_eq!(
        registry.surface(id("mossholm:furnace[facing=east,lit=false]")),
        Surface::DEFAULT
    );
    assert_eq!(registry.surface(BlockId::AIR), Surface::DEFAULT);
    assert_eq!(registry.surface(BlockId(u16::MAX)), Surface::DEFAULT);

    // Every state ordinary ground: no list, the same registry as without one.
    let ordinary = BlockTypeDef {
        surface: vec![Surface::DEFAULT; 8],
        ..furnace_type()
    };
    let registry = BlockRegistry::with_types(defs.clone(), vec![air_type(), ordinary]).unwrap();
    let furnace = registry
        .block_type(id("mossholm:furnace[facing=east,lit=true]"))
        .unwrap();
    assert!(registry.type_surface(furnace).is_empty());
    assert_eq!(
        registry,
        BlockRegistry::with_types(defs.clone(), vec![air_type(), furnace_type()]).unwrap()
    );

    // Neither none nor one per state, or one value past its range: refused.
    let refused = |surface: Vec<Surface>| {
        let def = BlockTypeDef {
            surface,
            ..furnace_type()
        };
        matches!(
            BlockRegistry::with_types(defs.clone(), vec![air_type(), def]),
            Err(RegistryError::Type(TypeError::BadSurface(_)))
        )
    };
    assert!(refused(vec![sliding; 7]));
    assert!(refused(vec![sliding; 9]));
    for bad in [
        Surface {
            slip: MIN_SLIP - 1,
            ..Surface::DEFAULT
        },
        Surface {
            slip: MAX_SLIP + 1,
            ..Surface::DEFAULT
        },
        Surface {
            speed: MAX_SURFACE_FACTOR + 1,
            ..Surface::DEFAULT
        },
        Surface {
            jump: MAX_SURFACE_FACTOR + 1,
            ..Surface::DEFAULT
        },
        Surface {
            bounce: MAX_BOUNCE + 1,
            ..Surface::DEFAULT
        },
        Surface {
            sneak_bounce: MAX_BOUNCE + 1,
            ..Surface::DEFAULT
        },
        Surface {
            bounce_max: crate::surface::MAX_BOUNCE_HEIGHT + 1,
            ..Surface::DEFAULT
        },
    ] {
        let mut surfaces = vec![sliding; 8];
        surfaces[3] = bad;
        assert!(refused(surfaces), "{bad:?}");
    }
}

/// ADR 0051: a type's climbs are none or one entry per state, each speed in range; a state
/// reads its own; no state climbed is no list.
#[test]
fn climbs_are_one_per_state_and_in_range() {
    use crate::surface::MAX_CLIMB_SPEED;
    let defs: Vec<BlockDef> = std::iter::once(air())
        .chain(keys(&furnace_type()).iter().map(|key| block(key)))
        .collect();
    let with = |climb: Vec<Option<Climb>>| {
        let def = BlockTypeDef {
            climb,
            ..furnace_type()
        };
        BlockRegistry::with_types(defs.clone(), vec![air_type(), def])
    };
    let quick = Climb {
        up: MAX_CLIMB_SPEED,
        ..Climb::DEFAULT
    };
    // States in index order: facing (4) then lit (2), lit fastest: east lit is 3.
    let mut climbs = vec![None; 8];
    climbs[3] = Some(quick);
    let registry = with(climbs.clone()).unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    assert_eq!(
        registry.climb(id("mossholm:furnace[facing=east,lit=true]")),
        Some(quick)
    );
    assert_eq!(
        registry.climb(id("mossholm:furnace[facing=east,lit=false]")),
        None
    );
    assert_eq!(registry.climb(BlockId::AIR), None);
    assert_eq!(registry.climb(BlockId(u16::MAX)), None);
    assert_eq!(with(vec![None; 8]).unwrap(), with(Vec::new()).unwrap());

    let refused = |climb| {
        matches!(
            with(climb),
            Err(RegistryError::Type(TypeError::BadClimb(_)))
        )
    };
    assert!(refused(vec![Some(quick); 7]));
    let past = MAX_CLIMB_SPEED + 1;
    for bad in [
        Climb {
            up: past,
            ..Climb::DEFAULT
        },
        Climb {
            down: past,
            ..Climb::DEFAULT
        },
        Climb {
            sideways: past,
            ..Climb::DEFAULT
        },
        Climb {
            sneak_down: past,
            ..Climb::DEFAULT
        },
    ] {
        climbs[5] = Some(bad);
        assert!(refused(climbs.clone()), "{bad:?}");
    }
}

/// ADR 0051: a type's motions are none or one entry per state, each value in range; the
/// registry knows the farthest reach, and that a content moves no body.
#[test]
fn motions_are_one_per_state_and_in_range() {
    use crate::Face;
    use crate::motion::{
        Carry, Drag, Field, Lift, MAX_DRAG_SPEED, MAX_FIELD_REACH, MAX_LIFT_REACH,
        MAX_LIFT_TIME_MS, MAX_MOTION_SPEED,
    };
    let defs: Vec<BlockDef> = std::iter::once(air())
        .chain(keys(&furnace_type()).iter().map(|key| block(key)))
        .collect();
    let with = |motion: Vec<Motion>| {
        let def = BlockTypeDef {
            motion,
            ..furnace_type()
        };
        BlockRegistry::with_types(defs.clone(), vec![air_type(), def])
    };
    let lift = Lift {
        toward: Face::PosY,
        speed: MAX_MOTION_SPEED,
        time_ms: MAX_LIFT_TIME_MS,
        reach: MAX_LIFT_REACH,
        fades: true,
        floats: false,
        sneaking: true,
    };
    let carry = Carry {
        toward: Face::NegX,
        speed: MAX_MOTION_SPEED,
        walking: true,
        sneaking: true,
    };
    let lifts = |lift: Lift| Motion {
        lift: Some(lift),
        ..Motion::NONE
    };
    let mut motions = vec![Motion::NONE; 8];
    motions[3] = lifts(lift);
    let registry = with(motions.clone()).unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    assert_eq!(
        registry.motion(id("mossholm:furnace[facing=east,lit=true]")),
        lifts(lift)
    );
    let unlit = registry.motion(id("mossholm:furnace[facing=east,lit=false]"));
    assert_eq!(unlit, Motion::NONE);
    assert_eq!(registry.motion(BlockId(u16::MAX)), Motion::NONE);
    // Upwards only: `Face::ALL`'s fourth.
    let up = [0, 0, 0, MAX_LIFT_REACH, 0, 0];
    assert_eq!(registry.motion_reach(), Some(up));
    let still = with(vec![Motion::NONE; 8]).unwrap();
    assert_eq!(still, with(Vec::new()).unwrap());
    assert_eq!(still.motion_reach(), None);
    // ADR 0093: a field is kept as the rest, and no reason to look for what moves a body.
    let field = Field {
        repels: false,
        reach: MAX_FIELD_REACH,
        strength: 60_000,
        fades: false,
        max_speed: MAX_MOTION_SPEED,
    };
    let fields = |field: Field| Motion {
        field: Some(field),
        ..Motion::NONE
    };
    let drawing = with(vec![fields(field); 8]).unwrap();
    assert_eq!(
        drawing.motion(id("mossholm:furnace[facing=east,lit=true]")),
        fields(field)
    );
    assert_eq!(drawing.motion_reach(), None);

    let refused = |motion| {
        matches!(
            with(motion),
            Err(RegistryError::Type(TypeError::BadMotion(_)))
        )
    };
    assert!(refused(vec![lifts(lift); 7]));
    let carries = |carry| Motion {
        carry: Some(carry),
        ..Motion::NONE
    };
    let drags = |drag| Motion {
        drag: Some(drag),
        ..Motion::NONE
    };
    for bad in [
        lifts(Lift {
            speed: MAX_MOTION_SPEED + 1,
            ..lift
        }),
        lifts(Lift {
            time_ms: MAX_LIFT_TIME_MS + 1,
            ..lift
        }),
        lifts(Lift {
            reach: MAX_LIFT_REACH + 1,
            ..lift
        }),
        carries(Carry {
            speed: MAX_MOTION_SPEED + 1,
            ..carry
        }),
        carries(Carry {
            toward: Face::PosY,
            ..carry
        }),
        fields(Field { reach: 0, ..field }),
        fields(Field {
            reach: MAX_FIELD_REACH + 1,
            ..field
        }),
        fields(Field {
            strength: 1999,
            ..field
        }),
        fields(Field {
            strength: 60_001,
            ..field
        }),
        fields(Field {
            max_speed: 99,
            ..field
        }),
        fields(Field {
            max_speed: MAX_MOTION_SPEED + 1,
            ..field
        }),
        fields(Field {
            repels: true,
            ..field
        }),
        drags(Drag {
            speed: 1001,
            ..Drag::NONE
        }),
        drags(Drag {
            jump: 1001,
            ..Drag::NONE
        }),
        drags(Drag {
            fall: MAX_DRAG_SPEED + 1,
            ..Drag::NONE
        }),
        drags(Drag {
            rise: MAX_DRAG_SPEED + 1,
            ..Drag::NONE
        }),
    ] {
        motions[5] = bad;
        assert!(refused(motions.clone()), "{bad:?}");
    }
}
