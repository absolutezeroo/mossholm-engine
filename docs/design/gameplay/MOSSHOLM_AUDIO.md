# MOSSHOLM — AUDIO

[All guides](README.md) · [51aab77](https://github.com/absolutezeroo/mossholm-engine/commit/51aab777c2d411a5105f54270188c05af10234bc) · Static review, pending in-game validation

## Current behavior

`warns` reserves room for warnings, `says` supplies a subtitle key, `at_once` controls concurrency and `replaces` targets an existing sound. Inspect the mix with the panel "Sounds" of F3 (F3+F6). Give the temple door a single source for the latch and play it on the confirmed transition.

## Existing work and plans

OWNER_CHECKS covers subtitles, diagnostics and warning priority. Ambiences can use the `music` category. Player voice is deferred. Tune animal hearing separately from player audio volume.

## Design proposals

### S1 · Check subtitle coverage after pack resolution

Resolve sound replacements offline, then inspect every warning in every shipped language. Distinguish missing keys, fallback translations and replacements that drop a warning flag. Allow materials to share a phrase.

**Acceptance test.** Pack B replaces pack A’s siren with a version missing its text. Identify both files and the affected language. Restore the key and verify that shared labels cause no errors.

### S2 · Mix continuous machinery by local activity

For audible machines, try one loop per area with timbre driven by load. Preserve individual starts, stops and warnings. Crossfade between areas.

**Acceptance test.** Walk through two rooms of 100 motors and stop one room at once. Count voices and interruptions. Check whether listeners can locate the shutdown. Keep individual sounds if localization deteriorates.

## Run a listening session

Use fixed positions, camera angles and gain. Compare foreground audio alone with rain and machines. For ten alerts, count how many listeners notice, understand and locate. Repeat with subtitles alone. Keep spatial information within the recipient’s permitted range.

1. Reload a test pack with F3+R. Insert an invalid reference and check that the last valid set survives.
2. Listen to the same door in the open, behind a wall and through a side opening. Compare direction and level.
3. Walk from forest to cave in rain. Check fading, water and birds.
4. Trigger 100 mechanisms together. Count active voices and missed warnings. Repeat muted and without an audio device.
5. Operate the same door from two clients. Count one sound onset per transition per listener.

## Sources

- [docs/pack-reference/sounds.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/sounds.md)
- [docs/pack-reference/sound-sets.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/sound-sets.md)
- [docs/pack-reference/ambiences.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/pack-reference/ambiences.md)
- [docs/specs/sounds.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/specs/sounds.md)
- [crates/game_client/src/sounds.rs](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/crates/game_client/src/sounds.rs)
- [docs/ROADMAP.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/ROADMAP.md)
- [docs/OWNER_CHECKS.md](https://github.com/absolutezeroo/mossholm-engine/blob/51aab777c2d411a5105f54270188c05af10234bc/docs/OWNER_CHECKS.md)
