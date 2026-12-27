# MOSSHOLM — SURVIVAL

[All guides](README.md) · [51aab77](https://github.com/absolutezeroo/mossholm-engine/commit/51aab777c2d411a5105f54270188c05af10234bc) · Static review, pending in-game validation

## Current behavior

A status can change a gauge maximum. `when_max_moves` controls the current value. With `stay`, 10 out of 20 becomes 10 out of 40. With `share`, it becomes 20 out of 40. `again` controls repeated applications. Check private gauge visibility and keep calculations on the server.

## Existing work and plans

Maximum changes and `/vitals` have dedicated checks. Worn effects overlap C4. Retain the potion and boots test from the first guide. The two examples below are separate definitions and require valid pack references.

## Design proposals

### V1 · Detect oscillation between gauges and statuses

Build a graph of thresholds that grant a status affecting their own condition. Replay a few ticks with constant inputs in a test world. Report observed alternation and suggest distinct entry and exit thresholds.

**Acceptance test.** A bonus starts below a threshold and causes its own removal. Show the sequence of values, source and switch count. Monotonic regeneration should produce no warning.

### V2 · Explain a death from recent effective changes

On demand, retain a short bounded history of causes, before and after values, resistance and expiry. Filter the player summary. Restrict private diagnostic data to authorized readers.

**Acceptance test.** Expire protection while drowning and poisoned. Identify the final hit and earlier contributions. Reconcile the net change including caps. A private gauge must stay hidden.

## Check maximum changes across a save

Apply a maximum bonus, take damage, save and remove the bonus. Compare fixed and proportional behavior including rounding over ten cycles. Expire two effects on the same tick. Record value discrepancies and alert counts.

### Breath

```ron
(
    max: 15,
    changes: [
        (each_s: -1, when: breathless),
        (each_s: 4, when: not(breathless)),
    ],
)
```

A full gauge empties in 15 seconds at −1 per second. At +4, recovery takes 3.75 seconds before simulation rounding. Define consequences at zero separately.

### Poison

```ron
(
    lasts_s: 10,
    gauges: [(gauge: "mymod:life", each_s: -0.5, harm: "mymod:poison")],
    body: (walk: -20),
)
```

Declare the gauge and harm type in the pack. Nominal damage is five units over ten seconds before resistances and limits. Walking also slows.

| `again` | Second application | Example |
|---|---|---|
| `replace` | Reset duration | Sustained burn |
| `extend` | Add duration | Longer potion |
| `ignore` | Keep current status | Repetition protection |
| `stack(n)` | Restart and add a charge up to the cap | Stacking poison |

- Repeat a dive with interrupted recovery. Check bounds, timing and the minimum transition.
- Apply poison near death with and without resistance. A death should emit a single event.
- Verify respawn and reconnect persistence. Remove boots while a potion remains active.
- Compare server and client under simultaneous gauge conditions.
- Hold the gauge at a threshold and check for repeated UI and audio alerts.

## Sources

- [docs/pack-reference/statuses.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/statuses.md)
- [docs/pack-reference/gauges.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/gauges.md)
- [docs/pack-reference/creatures.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/creatures.md)
- [docs/pack-reference/items.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/items.md)
- [docs/script-api/README.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/script-api/README.md)
- [docs/ROADMAP.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/ROADMAP.md)
- [docs/OWNER_CHECKS.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/OWNER_CHECKS.md)
