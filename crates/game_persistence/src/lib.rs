//! Persistence: accounts, characters, items (transactional, anti-duplication operations),
//! storage of modified chunks. SQL migrations live in `migrations/` and are never edited
//! once committed (see ADR 0006).

// Placeholders: remove once the crate actually uses these dependencies.
use game_protocol as _;
use game_voxel as _;
