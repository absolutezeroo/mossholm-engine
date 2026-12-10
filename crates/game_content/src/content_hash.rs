//! The content hash of a block registry (ADR 0012): BLAKE3 of one [`CONTENT_HASH_VERSION`]
//! byte followed by the postcard encoding of the list of definitions in id order (name, flags,
//! map colour). Built from the registry's lists, never from a `HashMap`: the same registry
//! always gives the same hash, on every machine.
//!
//! The server stores the hash of a world's registry in the world database and logs when it
//! changes; the pre-game handshake (step N7) will compare it with the client's. Block
//! appearances (client-side files) never enter it. The tint fields of ADR 0019 join it with the
//! registry snapshot (step N8), as a new [`CONTENT_HASH_VERSION`].

use std::fmt;

use game_voxel::{BlockId, BlockRegistry};

/// Version of the hashed encoding: the first byte hashed, so a change of encoding never
/// collides with an old hash.
pub const CONTENT_HASH_VERSION: u8 = 1;

/// A content hash. `Display` is 64 lowercase hex digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ContentHash(pub [u8; 32]);

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

/// The hash of `registry`'s definitions, in id order.
///
/// The bytes hashed after the version are exactly postcard's encoding of a
/// `Vec<(String, u8, [u8; 3])>` (a varint length, then per block a varint length and the
/// name's bytes, the flags byte and the three colour bytes; arrays have no length), written
/// here directly so hashing cannot fail; a test checks them against postcard.
pub fn content_hash(registry: &BlockRegistry) -> ContentHash {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&[CONTENT_HASH_VERSION]);
    let mut buffer = Vec::new();
    encode(registry, &mut buffer);
    hasher.update(&buffer);
    ContentHash(*hasher.finalize().as_bytes())
}

/// The postcard bytes of the definitions (see [`content_hash`]).
fn encode(registry: &BlockRegistry, out: &mut Vec<u8>) {
    varint(registry.len(), out);
    for index in 0..registry.len() {
        let Ok(id) = u16::try_from(index).map(BlockId) else {
            break;
        };
        let name = registry.name(id).unwrap_or_default();
        varint(name.len(), out);
        out.extend_from_slice(name.as_bytes());
        out.push(registry.flags(id).0);
        out.extend_from_slice(&registry.color(id).unwrap_or_default());
    }
}

/// Unsigned LEB128, postcard's varint for lengths.
fn varint(mut value: usize, out: &mut Vec<u8>) {
    loop {
        let low = (value & 0x7F) as u8;
        value >>= 7;
        if value == 0 {
            out.push(low);
            return;
        }
        out.push(low | 0x80);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST};
    use game_voxel::{AIR_NAME, BlockDef, BlockFlags};

    fn core() -> BlockRegistry {
        crate::load_core_pack(CORE_DIR, CORE_MANIFEST, CORE_BLOCK_FILES).unwrap()
    }

    #[test]
    fn the_encoding_is_postcards() {
        let registry = core();
        let list: Vec<(String, u8, [u8; 3])> = (0..registry.len())
            .map(|i| {
                let id = BlockId(u16::try_from(i).unwrap());
                (
                    registry.name(id).unwrap().to_owned(),
                    registry.flags(id).0,
                    registry.color(id).unwrap(),
                )
            })
            .collect();
        let mut ours = Vec::new();
        encode(&registry, &mut ours);
        assert_eq!(ours, postcard::to_stdvec(&list).unwrap());
    }

    #[test]
    fn varints_match_postcard() {
        for value in [0_usize, 1, 127, 128, 300, 16_383, 16_384, 65_536, 2_097_152] {
            let mut ours = Vec::new();
            varint(value, &mut ours);
            // A sequence of `value` units (zero bytes each) encodes as its length alone.
            assert_eq!(
                ours,
                postcard::to_stdvec(&vec![(); value]).unwrap(),
                "{value}"
            );
        }
    }

    #[test]
    fn same_registry_same_hash_and_any_change_shows() {
        let registry = core();
        let hash = content_hash(&registry);
        assert_eq!(content_hash(&core()), hash);
        assert_eq!(hash.to_string().len(), 64);
        let defs = |registry: &BlockRegistry| -> Vec<BlockDef> {
            (0..registry.len())
                .map(|i| {
                    let id = BlockId(u16::try_from(i).unwrap());
                    BlockDef {
                        name: registry.name(id).unwrap().to_owned(),
                        flags: registry.flags(id),
                        color: registry.color(id).unwrap(),
                    }
                })
                .collect()
        };
        let changed = |change: &dyn Fn(&mut Vec<BlockDef>)| {
            let mut list = defs(&registry);
            change(&mut list);
            content_hash(&BlockRegistry::new(list).unwrap())
        };
        assert_ne!(changed(&|list| list[1].color[0] ^= 1), hash);
        assert_ne!(
            changed(&|list| list[1].flags = BlockFlags::UNKNOWN_BLOCK),
            hash
        );
        assert_ne!(changed(&|list| list.swap(1, 2)), hash);
        assert_ne!(
            changed(&|list| list.push(BlockDef {
                name: "core:zzz".to_owned(),
                flags: BlockFlags::default(),
                color: [0; 3],
            })),
            hash
        );
        assert_eq!(changed(&|_| {}), hash);
        assert_eq!(registry.name(BlockId::AIR), Some(AIR_NAME));
    }
}
