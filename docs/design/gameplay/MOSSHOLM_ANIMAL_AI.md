# MOSSHOLM — ANIMAL AI

[All guides](README.md) · [51aab77](https://github.com/absolutezeroo/mossholm-engine/commit/51aab777c2d411a5105f54270188c05af10234bc) · Static review, pending in-game validation

## Current behavior

The shared decision system selects by rank and then by weight. V1 and V2 cover movement and decisions. V3 includes A* and detour tests. V4 includes spawning and persistence. V5 includes groups, calls and variants. Run the existing tests before extending these systems.

## Existing work and plans

Keep V6 combat and loot with C6, V7 husbandry, V8 server Luau, V9 swimming and flight in three dimensions, and V10 regional populations. V8 events remain planned. API 0.13.0 has no creature module. Use the flat lab to tune needs. It resolves paths immediately and cannot reproduce server queue delays.

## Design proposals

### A1 · Measure who receives alerts in dense groups

Calls cap recipients at 64. Track eligible and served listeners separately. Compare the current order with bounded selection by distance and time since last alert. Preserve hearing rules and pack-defined groups.

**Acceptance test.** Send 20 calls to 96 eligible active listeners at similar distances. Reverse creation IDs. Record unserved animals, delays and cost. Change selection only if the bias repeats.

### A2 · Keep a prey target throughout a sequence

The wolf’s stalking steps resolve a prey category. Try an optional binding to the individual selected at the start. Release it on interruption, forgetting or disappearance. Preserve higher-priority flight.

**Acceptance test.** Cross two deer between approach and sprint. Keep the original target while known. Unload the target and check that the wolf neither follows a stale ID nor learns a hidden position.

## Validate before combat

Test open grassland and a U-shaped pen. Close the exit during flight and open another. Unload a group across two chunks, restart and remove the leader. Compare identities, succession and path recovery. Measure compute and queue time separately.

| Field | Role | Tuning check |
|---|---|---|
| `body`, `tags` | Body and groups | Check physical dimensions before speed |
| `gauges` | Bounded needs and feelings | Lower hunger values strengthen wolf stalking |
| `senses` | Sight, hearing and smell | Isolate each channel behind a wall |
| `feels` | Perception response | Separate `at_once` from `each_s` |
| `does`, `when`, `while` | Start and continuation | Separate start and stop thresholds |
| `rank`, `weight`, `by` | Priority and weighted selection | Reserve high ranks for interruptions |
| `do`, `then`, `again_s` | Steps and cooldown | Remove the target between steps |

### In-game trial

Use survival mode with commands enabled in a test world. Prepare open grass, an opaque wall and a distance marker.

```text
/creature cow 4
/creature doe 3
/creature hen 4
```

1. At rest, aim at a doe and run `/why`. Record activity, fear, hunger, known individuals and rejected alternatives.
2. Approach normally and while sneaking from the same marker. Isolate visual range from smell and noise.
3. Break a block outside the field of view. Compare head orientation with a silent interval.
4. Leave sensory range for at least ten seconds. Check memory expiry separately from fear decay.
5. At dusk, use `/creature wolf 1` and withdraw. Check recognition and whether returning interrupts stalking.
6. Repeat at a chunk boundary with two clients. Compare server decisions with displayed motion and animation.

### Headless trials

```bash
cargo xtask creature-lab cow
cargo xtask creature-lab doe=6 wolf=1 --days 3
cargo xtask creature-lab cow=10 hen=10 --days 7
```

| Scene | Load | Measure |
|---|---|---|
| Meadows | Same population scattered and concentrated | p99 tick time, candidates, decision age |
| Panic | 20 groups of 50 and one central alert | Reach, duplicate relays and recovery |
| Maze | 1,000 simultaneous goals, half shared | p99 wait, reuse and failures |
| Boundary | Two players and 200 crossings | Duplicates, losses, corrections and traffic |
| Farm | Feed 500 resting animals at once when available | Wake-ups, peak duration and total consumed |
| Distant world | 100,000 statistical individuals after V10 | Cost per active region, counts and reactivation |

Fix the revision, packs, seed, radii and duration. Warm up and retain all three runs. Compare medians and return to idle. Flag indefinite waiting even when tick time drops.

## Sources

- [docs/pack-reference/creatures.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/creatures.md)
- [docs/specs/creatures.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/specs/creatures.md)
- [crates/game_server/src/creatures/mind/steps.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/creatures/mind/steps.rs)
- [crates/game_server/src/creatures/calls.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/creatures/calls.rs)
- [crates/game_server/src/creatures/lab.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/creatures/lab.rs)
- [content/mossholm_survival/creatures/wolf.ron](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/content/mossholm_survival/creatures/wolf.ron)
- [crates/game_server/src/creatures/paths/tests.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/creatures/paths/tests.rs)
- [crates/game_server/src/creatures/kept/tests.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/creatures/kept/tests.rs)
- [crates/game_server/src/creatures/herd/tests.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/creatures/herd/tests.rs)
- [crates/game_server/src/creatures/spawns/tests.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/creatures/spawns/tests.rs)
- [crates/game_server/src/creatures/calls/tests.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/creatures/calls/tests.rs)
- [crates/game_server/src/creatures/way.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_server/src/creatures/way.rs)
- [docs/ROADMAP.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/ROADMAP.md)
- [docs/OWNER_CHECKS.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/OWNER_CHECKS.md)
