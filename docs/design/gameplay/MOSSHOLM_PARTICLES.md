# MOSSHOLM — PARTICLES

[All guides](README.md) · [51aab77](https://github.com/absolutezeroo/mossholm-engine/commit/51aab777c2d411a5105f54270188c05af10234bc) · Static review, pending in-game validation

## Current behavior

Classify effects with `matters` as `decor`, `event` or `warning`. `apart` limits nearby repetitions over time. A dependent pack can substitute an effect through `replaces`. Check the panel "Particles" of F3 (F3+F6) for emissions, refusals and saturation. Damage decisions belong to the server.

## Existing work and plans

The specification describes a 4,096-particle ceiling and reserved shares by category. `apart` covers part of the earlier grouping proposal. Drawing particles in front of some fluids remains a known limitation. Keep the original comfort setting proposal separate from the experiments below.

## Design proposals

### P1 · Compare replacement effects automatically

At a fixed camera and trigger, capture visible duration, peak screen coverage and time to the first legible cue. Check these values when a pack replaces a warning. Allow artistic variation.

**Acceptance test.** Replace an immediate pulse with delayed smoke. Flag a warning that becomes visible after impact even if particle count falls. Repeat on bright and dark backgrounds.

### P2 · Share capacity among sources in the same class

After applying class reserves, compare arrival order with allocation per visible source. Give distinct hazards an initial cue when capacity allows. Bound source tracking and release records when sources disappear.

**Acceptance test.** Activate 20 traps together, then reverse creation order. Compare hazards missing an initial cue, CPU time and GPU time. Check whether distant sources crowd out nearby ones.

## Stress the lamp scene

Use a copy of the lamp scene. Compare 1,000 then 10,000 switches with effects disabled, simple effects and `apart`. Record accepted emissions, refusals by class, p95 frame time and invisible warnings. Place a fixed reference warning in the center.

| Scene | Trigger | Intended result |
|---|---|---|
| Temple door | Start and stop | Ground dust and a few latch sparks |
| Gravity crystal | Activation and nearby sustained use | Brief pulse and low steady emission. Check support for curved inward motion |
| Workshop | Work actually begins | Impact sparks and heat-driven smoke |
| Water | First body contact | Proportional splash without constant per-cell emission |
| Status | Start, sustain and end | Distinct shape and icon that work without color |

## Sources

- [docs/pack-reference/particles.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/particles.md)
- [docs/specs/particles.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/specs/particles.md)
- [crates/game_client/src/particles.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_client/src/particles.rs)
- [docs/ROADMAP.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/ROADMAP.md)
- [docs/OWNER_CHECKS.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/OWNER_CHECKS.md)
