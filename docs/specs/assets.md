# Step C5: a server sends its packs' files

Status: **written 2026-12-26**, A1 to A5, as ADR 0012's amendment of 2026-12-26 describes it;
compiled and tested the same day; the owner ran the in-game check (`docs/OWNER_CHECKS.md`) and
reported no error.
Not covered yet: menus and theme of a server, models, player characters, emotes.

## What travels

Measured on the shipped packs: 382 files, 0.56 MB under `assets/`, the biggest 55 KB.

- The data files of every pack the world is played with, `mossholm` included: a client only
  asks for what differs from its own.
- `pack.ron`, `tags/blocks/`, `screens/` (`ron`), each `blocks/` file as its tags alone, and
  under `assets/`: `animations`, `blocks`, `items`, `lang`, `particles`, `screens`, `skies`, `ui`
  (`ron`) and `textures` (`png`, `mossmeta`). Never a shader, a program nor a font. Models (`glb`) wait for
  their own decoder bounds.
- What a definition says beyond that (mining, loot, components; `items/`, `bodies/`, `world/skies/`)
  stays on the server: the client has what it needs of it from the registry snapshot.
- Caps (`game_content::assets`): 4096 files, 1 MiB a file, 64 MiB in all, 160 bytes a path.

## Steps

| Step | What it delivers |
|---|---|
| A1 | `game_content::assets`: the allowed paths, the manifest, its caps and hash. |
| A2 | Protocol, on `PreGameChannel`, appended variants: the manifest (compressed, bounded, announced by its hash beside the content hash), a request for the hashes a client lacks, the files in bounded parts. One version bump, goldens, fuzzed decoder. ADR 0012 amendment with the message layout. |
| A3 | Server: the files read and hashed once at start-up, never in the tick; parts sent within a per-link byte budget; one request a session. |
| A4 | Client: each file checked against the manifest before it is written, kept by hash in the cache folder under a size budget; `Ready` only once all are there; `pre_game_timeout_ms` counts from the last part received. |
| A5 | Client: the loaders read the session's files first, then the program's own content; all dropped on leaving. |

## Choices

- **Automatic download**, with a progress bar and Cancel on the loading screen (the owner,
  2026-12-26). The caps are the protection; a prompt with the size can come with a server list.
- **A server does not restyle the menus**: its `ui/` files are not read for now.
- **Single player and LAN host** read their own folder: the same handshake, nothing to send.

## Failure modes, tested first at each step

A path that leaves its folder; a length or count past a cap, declared or received; a file that
does not match its hash; a part out of order, twice or unasked; a link cut half way; a cache
folder that is full, read-only or damaged; two clients sharing a cache; a server that goes
silent.
