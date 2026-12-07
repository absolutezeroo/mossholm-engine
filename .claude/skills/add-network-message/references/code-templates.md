# Gabarits de code : messages réseau

Ce sont des esquisses à adapter. Les noms des types du projet sont ceux prévus dans `docs/ARCHITECTURE.md`. Les API de lightyear et de proptest/insta doivent être vérifiées dans la doc locale (`cargo doc --open`) aux versions du `Cargo.toml`.

## Sommaire

1. Variante de message et type borné
2. Décodage sans panique
3. Tests : aller-retour, golden, taille, rejet
4. Cible de fuzz
5. Squelette de handler serveur

## 1. Variante de message et type borné

```rust
/// Messages client -> serveur. AJOUTER LES VARIANTES À LA FIN UNIQUEMENT (postcard encode l'index).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ClientMessage {
    Hello { protocol_version: u32 },          // index 0 : ne jamais déplacer
    Chat(ChatLine),                           // index 1
    /// Intention : casser un bloc. Channel fiable ordonné. Le serveur vérifie la portée,
    /// la ligne de vue, l'outil, le cooldown et le débit.
    BreakBlock { pos: BlockPos, tool_slot: u8 }, // index 2 (nouveau : bump PROTOCOL_VERSION)
}

/// Chaîne UTF-8 bornée : la désérialisation rejette > N octets.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct BoundedString<const N: usize>(String);

impl<'de, const N: usize> serde::Deserialize<'de> for BoundedString<N> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        if s.len() > N {
            return Err(serde::de::Error::custom("chaîne trop longue"));
        }
        Ok(Self(s))
    }
}
```

Note : la désérialisation d'un `String` alloue avant de vérifier. Pour les gros champs, préférer un type qui lit d'abord la longueur (varint) et la compare à la borne. Il faut aussi plafonner la taille du paquet en amont (la bibliothèque réseau ou le décodeur).

## 2. Décodage sans panique

```rust
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("paquet trop gros: {got} octets (max {max})")]
    TooLarge { max: usize, got: usize },
    #[error("format invalide: {0}")]
    Format(#[from] postcard::Error),
}

pub const MAX_CLIENT_PACKET: usize = 1200;

pub fn decode_client(bytes: &[u8]) -> Result<ClientMessage, DecodeError> {
    if bytes.len() > MAX_CLIENT_PACKET {
        return Err(DecodeError::TooLarge { max: MAX_CLIENT_PACKET, got: bytes.len() });
    }
    Ok(postcard::from_bytes(bytes)?)
}
```

## 3. Tests

```rust
// crates/game_protocol/tests/client_message.rs
use proptest::prelude::*;

proptest! {
    #[test]
    fn break_block_roundtrip(x in any::<i32>(), y in any::<i32>(), z in any::<i32>(), slot in any::<u8>()) {
        let msg = ClientMessage::BreakBlock { pos: BlockPos::new(x, y, z), tool_slot: slot };
        let bytes = postcard::to_stdvec(&msg).unwrap();
        prop_assert_eq!(decode_client(&bytes).unwrap(), msg);
    }
}

/// Golden : si ce snapshot change, le format sur le fil a changé -> bump PROTOCOL_VERSION.
#[test]
fn break_block_wire_format() {
    let msg = ClientMessage::BreakBlock { pos: BlockPos::new(-1, 64, 1000), tool_slot: 3 };
    insta::assert_snapshot!(hex(&postcard::to_stdvec(&msg).unwrap()));
}

#[test]
fn largest_chat_fits_in_one_datagram() {
    let msg = ClientMessage::Chat(ChatLine::max_size_for_tests());
    assert!(postcard::to_stdvec(&msg).unwrap().len() <= MAX_CLIENT_PACKET);
}

#[test]
fn truncated_input_is_an_error_not_a_panic() {
    let bytes = postcard::to_stdvec(&ClientMessage::Hello { protocol_version: 1 }).unwrap();
    for cut in 0..bytes.len() {
        let _ = decode_client(&bytes[..cut]); // ne doit jamais paniquer
    }
}

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ") }
```

## 4. Cible de fuzz

Le dossier `fuzz/` est créé une fois avec `cargo +nightly fuzz init` à la racine. Il est déjà exclu du workspace dans `Cargo.toml`.

```rust
// fuzz/fuzz_targets/decode_client_message.rs
#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let _ = game_protocol::decode_client(data);
});
```

## 5. Squelette de handler serveur

```rust
fn handle_break_block(
    mut inbox: /* messages reçus du tick : API de game_net */,
    sessions: Res<Sessions>,
    mut limiter: ResMut<RateLimiter>,
    world: Res<VoxelWorld>,
    players: Query<(&SimPosition, &Inventory)>,
    mut rejects: ResMut<RejectCounters>,
) -> Result {
    for (conn, msg) in inbox.drain() {
        let ClientMessage::BreakBlock { pos, tool_slot } = msg else { continue };
        let Some(player) = sessions.player_for(conn) else { continue };      // jamais l'id fourni par le client
        if !limiter.allow(conn, MessageKind::BreakBlock) { rejects.inc(Reject::RateLimited); continue; }
        let Ok((p, inv)) = players.get(player.entity) else { continue };
        if p.eye().distance_squared(pos.center()) > MAX_REACH_SQ { rejects.inc(Reject::OutOfReach); continue; }
        // … ligne de vue, outil dans le slot, cooldown en ticks, permission de zone …
        // effet via le chemin normal de game_sim / file d'éditions de blocs
    }
    Ok(())
}
```
