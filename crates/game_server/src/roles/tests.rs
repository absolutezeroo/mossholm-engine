//! Capabilities and roles: names, the built-in tables, inheritance and its errors, cheats
//! removed where the world forbids them, and each of the five rules (ADR 0031) in a table.

use game_protocol::PlayerId;

use super::rules::{Actor, RuleRefusal, Target, may_act_on, may_assign_role, may_grant_capability};
use super::*;

fn built() -> (Capabilities, Roles) {
    let capabilities = Capabilities::builtin();
    let (roles, unknown) = Roles::build(&capabilities, &builtin_roles()).unwrap();
    assert!(unknown.is_empty());
    (capabilities, roles)
}

fn id(capabilities: &Capabilities, name: &str) -> CapabilityId {
    capabilities.id(name).unwrap()
}

fn player(n: u32) -> PlayerId {
    PlayerId::new(n).unwrap()
}

#[test]
fn the_builtin_tables_are_valid() {
    let capabilities = Capabilities::builtin();
    assert_eq!(capabilities.len(), BUILTIN_CAPABILITIES.len());
    let roles: Vec<String> = builtin_roles().into_iter().map(|r| r.id).collect();
    for (name, _, role, _) in BUILTIN_CAPABILITIES {
        assert!(valid_capability_name(name), "{name}");
        assert!(roles.iter().any(|r| r == role), "{name}'s role {role}");
    }
}

#[test]
fn capability_names_are_namespaced() {
    for name in ["mossholm.build", "my_mod.warp.use", "a.b"] {
        assert!(valid_capability_name(name), "{name}");
    }
    let long = format!("a.{}", "b".repeat(MAX_CAPABILITY_NAME_LEN));
    for name in [
        "build",
        "Core.build",
        "mossholm..build",
        ".build",
        "core.",
        "mossholm.bu ild",
        &long,
    ] {
        assert!(!valid_capability_name(name), "{name}");
    }
    let mut capabilities = Capabilities::builtin();
    let def = |name: &str| CapabilityDef {
        name: name.to_owned(),
        description: String::new(),
        default_roles: Vec::new(),
        cheat: false,
    };
    assert_eq!(
        capabilities.register(def("mossholm.build")),
        Err(CapabilityError::Duplicate("mossholm.build".to_owned()))
    );
    assert_eq!(
        capabilities.register(def("Bad")),
        Err(CapabilityError::InvalidName("Bad".to_owned()))
    );
    assert!(capabilities.register(def("mymod.warp")).is_ok());
}

/// Each role holds its parents' capabilities and those registered with it; admin holds every
/// one, a mod's registered after the built-in ones included.
#[test]
fn roles_inherit_and_admin_holds_everything() {
    let mut capabilities = Capabilities::builtin();
    let warp = capabilities
        .register(CapabilityDef {
            name: "mymod.warp".to_owned(),
            description: String::new(),
            default_roles: Vec::new(),
            cheat: false,
        })
        .unwrap();
    let (roles, _) = Roles::build(&capabilities, &builtin_roles()).unwrap();
    let holds = |role: &str, name: &str| {
        roles
            .get(role)
            .unwrap()
            .capabilities
            .contains(id(&capabilities, name))
    };
    assert!(holds(VISITOR, "mossholm.chat") && !holds(VISITOR, "mossholm.build"));
    assert!(holds(PLAYER, "mossholm.chat") && holds(PLAYER, "mossholm.build"));
    assert!(holds(MODERATOR, "mossholm.kick") && !holds(MODERATOR, "mossholm.fly"));
    for (capability, _) in capabilities.iter() {
        assert!(roles.get(ADMIN).unwrap().capabilities.contains(capability));
    }
    assert!(roles.get(ADMIN).unwrap().capabilities.contains(warp));
}

#[test]
fn bad_role_definitions_are_refused_and_unknown_capabilities_inert() {
    let capabilities = Capabilities::builtin();
    let role = |id: &str, parent: Option<&str>, capabilities: &[&str]| RoleDef {
        id: id.to_owned(),
        rank: 1,
        parent: parent.map(str::to_owned),
        capabilities: capabilities.iter().map(|c| (*c).to_owned()).collect(),
        all: false,
        max_fly_speed: None,
    };
    assert_eq!(
        Roles::build(&capabilities, &[role("a", None, &[]), role("a", None, &[])]).unwrap_err(),
        RoleError::Duplicate("a".to_owned())
    );
    // Step D5-5b: an id the database could not store (it would halt the saves at the first
    // assignment) is refused at start-up.
    let too_long = "a".repeat(game_persistence::MAX_ROLE_LEN + 1);
    for id in ["Vip", "vip-gold", "", too_long.as_str()] {
        assert_eq!(
            Roles::build(&capabilities, &[role(id, None, &[])]).unwrap_err(),
            RoleError::InvalidId(id.to_owned())
        );
    }
    assert_eq!(
        Roles::build(&capabilities, &[role("a", Some("ghost"), &[])]).unwrap_err(),
        RoleError::UnknownParent("a".to_owned(), "ghost".to_owned())
    );
    // A cycle cannot pass the rank order (a parent ranks strictly below its child): it is
    // refused there, before the walk's own cycle guard.
    assert!(matches!(
        Roles::build(
            &capabilities,
            &[role("a", Some("b"), &[]), role("b", Some("a"), &[])]
        ),
        Err(RoleError::ParentNotBelow(..))
    ));
    let owner = RoleDef {
        rank: OWNER_RANK,
        ..role("god", None, &[])
    };
    assert_eq!(
        Roles::build(&capabilities, &[owner]).unwrap_err(),
        RoleError::OwnerRank("god".to_owned())
    );
    let (roles, unknown) = Roles::build(
        &capabilities,
        &[role("a", None, &["mossholm.fly", "gone.mod"])],
    )
    .unwrap();
    assert_eq!(unknown, ["gone.mod"]);
    assert!(
        roles
            .get("a")
            .unwrap()
            .capabilities
            .contains(id(&capabilities, "mossholm.fly"))
    );
}

/// A world that forbids cheats removes them from everyone's effective rights, grants
/// included; one that allows them keeps them.
#[test]
fn cheats_count_only_where_the_world_allows_them() {
    let (capabilities, roles) = built();
    let admin = roles.get(ADMIN).unwrap();
    let fly = id(&capabilities, "mossholm.fly");
    let kick = id(&capabilities, "mossholm.kick");
    let strict = Roles::effective(admin, &[], &capabilities, false);
    assert!(!strict.contains(fly) && strict.contains(kick));
    assert!(Roles::effective(admin, &[], &capabilities, true).contains(fly));
    let player_role = roles.get(PLAYER).unwrap();
    assert!(!Roles::effective(player_role, &[fly], &capabilities, false).contains(fly));
    assert!(Roles::effective(player_role, &[fly], &capabilities, true).contains(fly));
}

/// Rules 3 to 5: one acts only on players strictly below one's rank, never on oneself nor
/// the owner; the console acts on anyone.
#[test]
fn one_acts_only_on_lower_ranks_never_on_oneself_nor_the_owner() {
    let set = CapabilitySet::default();
    let moderator = Actor::Player {
        player: player(1),
        rank: 200,
        capabilities: &set,
    };
    let target = |n, rank| Target {
        player: player(n),
        rank,
    };
    let cases = [
        (target(2, 0), Ok(())),
        (target(2, 199), Ok(())),
        (target(2, 200), Err(RuleRefusal::TargetNotBelow)),
        (target(2, 900), Err(RuleRefusal::TargetNotBelow)),
        (target(1, 0), Err(RuleRefusal::SelfChange)),
        (target(2, OWNER_RANK), Err(RuleRefusal::Owner)),
    ];
    for (target, expected) in cases {
        assert_eq!(may_act_on(&moderator, target), expected, "{target:?}");
    }
    assert_eq!(may_act_on(&Actor::Console, target(2, OWNER_RANK)), Ok(()));
}

/// Rule 1: a role is assigned only below one's rank, with `mossholm.role.assign`.
#[test]
fn roles_are_assigned_only_below_ones_rank() {
    let (capabilities, roles) = built();
    let assign = id(&capabilities, "mossholm.role.assign");
    let admin_set = roles.get(ADMIN).unwrap().capabilities.clone();
    let admin = Actor::Player {
        player: player(1),
        rank: 900,
        capabilities: &admin_set,
    };
    let guest = Target {
        player: player(2),
        rank: 0,
    };
    let caps_of = |role: &str| roles.get(role).unwrap().capabilities.clone();
    assert_eq!(
        may_assign_role(&admin, guest, 200, &caps_of(MODERATOR), assign),
        Ok(())
    );
    assert_eq!(
        may_assign_role(&admin, guest, 900, &caps_of(ADMIN), assign),
        Err(RuleRefusal::RoleNotBelow)
    );
    let moderator_set = caps_of(MODERATOR);
    let moderator = Actor::Player {
        player: player(3),
        rank: 200,
        capabilities: &moderator_set,
    };
    assert_eq!(
        may_assign_role(&moderator, guest, -100, &caps_of(VISITOR), assign),
        Err(RuleRefusal::MayNotAssign)
    );
    assert_eq!(
        may_assign_role(&Actor::Console, guest, 900, &caps_of(ADMIN), assign),
        Ok(())
    );
    // Rules 3 to 5 hold for assignments too: never oneself, an equal rank nor the owner.
    let target = |n, rank| Target {
        player: player(n),
        rank,
    };
    for (target, expected) in [
        (target(1, 0), RuleRefusal::SelfChange),
        (target(2, 900), RuleRefusal::TargetNotBelow),
        (target(2, OWNER_RANK), RuleRefusal::Owner),
    ] {
        assert_eq!(
            may_assign_role(&admin, target, 0, &caps_of(PLAYER), assign),
            Err(expected),
            "{target:?}"
        );
    }
}

/// Review of D5-2: a low role configured with high rights cannot be handed out by an actor
/// who lacks them (a moderator given `mossholm.role.assign` assigning a "helper" role that holds
/// everything): the role's capabilities must be the actor's too.
#[test]
fn a_role_is_assigned_only_if_the_actor_holds_all_it_gives() {
    let (capabilities, roles) = built();
    let assign = id(&capabilities, "mossholm.role.assign");
    let mut moderator_set = roles.get(MODERATOR).unwrap().capabilities.clone();
    moderator_set.insert(assign);
    let moderator = Actor::Player {
        player: player(3),
        rank: 200,
        capabilities: &moderator_set,
    };
    let guest = Target {
        player: player(2),
        rank: 0,
    };
    let helper = capabilities.all();
    assert_eq!(
        may_assign_role(&moderator, guest, 100, &helper, assign),
        Err(RuleRefusal::RoleExceedsActor)
    );
    let player_set = roles.get(PLAYER).unwrap().capabilities.clone();
    assert_eq!(
        may_assign_role(&moderator, guest, 100, &player_set, assign),
        Ok(())
    );
}

/// Grants follow rules 3 to 5 too, and the console grants anything to anyone.
#[test]
fn grants_follow_the_target_rules_and_the_console_grants_anything() {
    let (capabilities, roles) = built();
    let grant = id(&capabilities, "mossholm.capability.grant");
    let fly = id(&capabilities, "mossholm.fly");
    let admin_set = roles.get(ADMIN).unwrap().capabilities.clone();
    let admin = Actor::Player {
        player: player(1),
        rank: 900,
        capabilities: &admin_set,
    };
    let target = |n, rank| Target {
        player: player(n),
        rank,
    };
    for (target, expected) in [
        (target(1, 0), RuleRefusal::SelfChange),
        (target(2, 900), RuleRefusal::TargetNotBelow),
        (target(2, OWNER_RANK), RuleRefusal::Owner),
    ] {
        assert_eq!(
            may_grant_capability(&admin, target, fly, grant),
            Err(expected),
            "{target:?}"
        );
    }
    assert_eq!(
        may_grant_capability(&Actor::Console, target(2, OWNER_RANK), fly, grant),
        Ok(())
    );
}

#[test]
fn a_parent_ranks_strictly_below_its_child_and_sets_compare_by_bits() {
    let capabilities = Capabilities::builtin();
    let role = |id: &str, rank, parent: Option<&str>| RoleDef {
        id: id.to_owned(),
        rank,
        parent: parent.map(str::to_owned),
        capabilities: Vec::new(),
        all: false,
        max_fly_speed: None,
    };
    assert_eq!(
        Roles::build(
            &capabilities,
            &[role("low", 0, Some("high")), role("high", 500, None)]
        )
        .unwrap_err(),
        RoleError::ParentNotBelow("low".to_owned(), "high".to_owned())
    );
    assert!(matches!(
        Roles::build(
            &capabilities,
            &[role("a", 5, Some("b")), role("b", 5, None)]
        ),
        Err(RoleError::ParentNotBelow(..))
    ));
    let mut wide = CapabilitySet::default();
    wide.insert(CapabilityId(200));
    let mut only = CapabilitySet::default();
    only.insert(CapabilityId(200));
    wide.insert(CapabilityId(3));
    let mut three = CapabilitySet::default();
    three.insert(CapabilityId(3));
    wide.remove_all(&only);
    assert_eq!(wide, three, "trailing zero words do not count");
    assert!(three.is_subset(&wide) && !only.is_subset(&three));
}

/// Rule 2: a single capability is granted only if held, with `mossholm.capability.grant`.
#[test]
fn capabilities_are_granted_only_if_held() {
    let (capabilities, _) = built();
    let grant = id(&capabilities, "mossholm.capability.grant");
    let fly = id(&capabilities, "mossholm.fly");
    let kick = id(&capabilities, "mossholm.kick");
    let mut set = CapabilitySet::default();
    set.insert(grant);
    set.insert(kick);
    let actor = Actor::Player {
        player: player(1),
        rank: 500,
        capabilities: &set,
    };
    let target = Target {
        player: player(2),
        rank: 0,
    };
    assert_eq!(may_grant_capability(&actor, target, kick, grant), Ok(()));
    assert_eq!(
        may_grant_capability(&actor, target, fly, grant),
        Err(RuleRefusal::NotHeld)
    );
    let mut without = CapabilitySet::default();
    without.insert(kick);
    let actor = Actor::Player {
        player: player(1),
        rank: 500,
        capabilities: &without,
    };
    assert_eq!(
        may_grant_capability(&actor, target, kick, grant),
        Err(RuleRefusal::MayNotGrant)
    );
}

#[test]
fn a_capability_set_holds_ids_past_one_word() {
    let mut set = CapabilitySet::default();
    for id in [0, 63, 64, 200] {
        set.insert(CapabilityId(id));
    }
    for id in [0, 63, 64, 200] {
        assert!(set.contains(CapabilityId(id)));
    }
    for id in [1, 65, 199, 1_000] {
        assert!(!set.contains(CapabilityId(id)));
    }
    let mut other = CapabilitySet::default();
    other.insert(CapabilityId(64));
    set.remove_all(&other);
    assert!(!set.contains(CapabilityId(64)) && set.contains(CapabilityId(200)));
}

/// Step D5-5d: a role's fly speed quota is its own, else its nearest parent's, else
/// `DEFAULT_MAX_FLY_SPEED`, clamped to the level table; built in, `admin` flies at every level
/// and the others at the default.
#[test]
fn fly_speed_quotas_are_inherited_clamped_and_built_in() {
    use game_sim::{FLY_SPEED_MAX, FLY_SPEED_MIN};

    let (_, roles) = built();
    let quota = |roles: &Roles, id: &str| roles.get(id).unwrap().max_fly_speed;
    for id in [VISITOR, PLAYER, MODERATOR] {
        assert_eq!(quota(&roles, id), DEFAULT_MAX_FLY_SPEED, "{id}");
    }
    assert_eq!(quota(&roles, ADMIN), FLY_SPEED_MAX);

    let capabilities = Capabilities::builtin();
    let role = |id: &str, rank, parent: Option<&str>, max_fly_speed| RoleDef {
        id: id.to_owned(),
        rank,
        parent: parent.map(str::to_owned),
        capabilities: Vec::new(),
        all: false,
        max_fly_speed,
    };
    let (roles, _) = Roles::build(
        &capabilities,
        &[
            role("base", 0, None, Some(4)),
            role("heir", 10, Some("base"), None),
            role("grandheir", 20, Some("heir"), None),
            role("own", 30, Some("base"), Some(-2)),
            role("lone", 1, None, None),
            role("wild", 2, None, Some(100)),
            role("wild_heir", 3, Some("wild"), None),
            role("crawl", 4, None, Some(i8::MIN)),
        ],
    )
    .unwrap();
    assert_eq!(quota(&roles, "heir"), 4, "the parent's");
    assert_eq!(
        quota(&roles, "grandheir"),
        4,
        "the nearest one set, up the chain"
    );
    assert_eq!(quota(&roles, "own"), -2, "its own wins over its parent's");
    assert_eq!(quota(&roles, "lone"), DEFAULT_MAX_FLY_SPEED, "none set");
    assert_eq!(quota(&roles, "wild"), FLY_SPEED_MAX, "clamped");
    assert_eq!(
        quota(&roles, "wild_heir"),
        FLY_SPEED_MAX,
        "inherited, clamped"
    );
    assert_eq!(quota(&roles, "crawl"), FLY_SPEED_MIN, "clamped");
}

/// Step D5-5d: `server.ron`'s `allow_flight` and `max_fly_speed` are the default role's, so
/// the roles above it inherit them unless they set their own; the roles below keep theirs.
#[test]
fn the_default_role_flight_settings_are_the_default_roles() {
    let capabilities = Capabilities::builtin();
    let fly = id(&capabilities, FLY);
    let resolve = |flight: DefaultRoleFlight, role: &str| {
        let mut defs = builtin_roles();
        flight.apply(&mut defs, role);
        // Applied twice: the capability is listed once.
        flight.apply(&mut defs, role);
        let listed = defs
            .iter()
            .flat_map(|def| def.capabilities.iter())
            .filter(|name| name.as_str() == FLY)
            .count();
        assert!(listed <= 1, "{defs:?}");
        Roles::build(&capabilities, &defs).unwrap().0
    };
    let open = DefaultRoleFlight {
        fly: true,
        max_fly_speed: 5,
    };
    let roles = resolve(open, PLAYER);
    let holds = |roles: &Roles, role: &str| roles.get(role).unwrap().capabilities.contains(fly);
    let quota = |roles: &Roles, role: &str| roles.get(role).unwrap().max_fly_speed;
    assert!(holds(&roles, PLAYER) && holds(&roles, MODERATOR));
    assert!(!holds(&roles, VISITOR), "below the default role");
    assert_eq!((quota(&roles, PLAYER), quota(&roles, MODERATOR)), (5, 5));
    assert_eq!(quota(&roles, VISITOR), DEFAULT_MAX_FLY_SPEED);
    assert_eq!(quota(&roles, ADMIN), game_sim::FLY_SPEED_MAX, "its own");

    let closed = DefaultRoleFlight {
        fly: false,
        max_fly_speed: 1,
    };
    let roles = resolve(closed, PLAYER);
    assert!(!holds(&roles, PLAYER) && !holds(&roles, MODERATOR));
    assert_eq!(quota(&roles, PLAYER), 1);
    assert_eq!(
        DefaultRoleFlight::default().max_fly_speed,
        DEFAULT_MAX_FLY_SPEED
    );
    assert!(!DefaultRoleFlight::default().fly);

    // A role nobody defines: nothing changes.
    let mut defs = builtin_roles();
    open.apply(&mut defs, "nobody");
    assert_eq!(defs, builtin_roles());
}
