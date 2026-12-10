//! Client settings (ADR 0020, step C5 of `docs/specs/0020-configuration.md`): the player's
//! preferences, loaded from `client.ron` by the C5 configuration layer. Each setting is a
//! resource with a documented `Default` and range; a system that reads one uses it as is,
//! clamping where the range matters.

pub mod view;
