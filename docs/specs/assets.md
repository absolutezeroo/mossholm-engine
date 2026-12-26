# Step C5: a server sends its packs' files

Status: **A1 written (2026-12-26, not compiled), A2 to A5 planned.** Follows ADR 0012 ("Binary
assets, later"): a manifest of paths, hashes and sizes, only the missing files asked for,
allowlisted formats, caps declared first, each file verified before it is kept. ADR 0071 needs
it before a modded server is opened to others.

## What travels

Measured on the shipped packs: 382 files, 0.56 MB under `assets/`, the biggest 55 KB.

- The `assets/` files of the packs the world is played with, the game pack and the add-ons.
  The engine pack `mossholm` comes with the program and is not sent.
- Folders: `animations`, `blocks`, `items`, `lang`, `screens`, `ui` (`ron`) and `textures`
  (`png`, `mossmeta`). Never a shader, a program nor a font. Character models (`glb`) wait
  for their own decoder bounds.
- Caps (`game_content::assets`): 4096 files, 1 MiB a file, 64 MiB in all, 160 bytes a path.

## Steps

| Step | What it delivers |
|---|---|
| A1 | `game_content::assets`: the allowed paths, the manifest, its caps and hash. |
| A2 | Protocol, on `PreGameChannel`, appended variants: the manifest (compressed, bounded, announced by its hash beside the content hash), a request for the hashes a client lacks, the files in bounded parts. One version bump, goldens, fuzzed decoder. ADR 0012 amendment with the message layout. |
| A3 | Server: the files read and hashed once at start-up, never in the tick; parts sent within a per-link byte budget; one request a session. |
| A4 | Client: each file checked against the manifest before it is written, kept by hash in the cache folder under a size budget; `Ready` only once all are there; `pre_game_timeout_ms` counts from the last part received. |
| A5 | Client: the loaders read the session's files first, then the program's own content; all dropped on leaving. |

## Choices to confirm

- **A server may not restyle the program's own screens before a session**: its `ui/` files
  apply in its session only (pause, loading, saving), never to the title.
- **No download prompt** in a first version: the caps are the protection. A prompt with the
  size can come with the server list.
- **Single player and LAN host** read their own folder: the same handshake, nothing to send.

## Failure modes, tested first at each step

A path that leaves its folder; a length or count past a cap, declared or received; a file that
does not match its hash; a part out of order, twice or unasked; a link cut half way; a cache
folder that is full, read-only or damaged; two clients sharing a cache; a server that goes
silent.
