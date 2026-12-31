# game_script: local rules

The runtime of mods' scripts (ADR 0050): the Luau VM in Wasm (`guest/`) run by wasmtime. Server
side only, no Bevy, no I/O: it takes sources and events and gives back commands.

- **A script is hostile.** Nothing it can do may panic, hang or fill the server: every new way in
  (an event, a read, a command, a setting of the engine) comes with its hostile test in
  `src/tests.rs`. The host holds every bound itself, whatever the guest already checks.
- **What a pack keeps is a persisted format** (`guest/mossholm.cpp`): what a byte means never
  changes; a new way of writing is a new format number, the old ones still read.
- **It judges nothing and touches no world.** A command is a wish: the server judges it as it
  judges a client's intent (INV-02, INV-17).
- **Nothing of it runs on the client**, nor in `game_sim` (`cargo xtask deps-check`).
- **The contract is not written here.** `game_content::script_api` describes it, `cargo xtask
  script-api` writes `wit/mossholm.wit`, which `src/bindings.rs` reads. A new module, event, read
  or command is described there first, then given to the guest (`guest/mossholm.cpp`).
- **`guest/mossholm.wasm` is built, committed and never edited.** After a change of `guest/`, of
  `wit/mossholm.wit` or of the Luau release: `cargo xtask script-guest` (needs wasi-sdk, see its
  doc), and commit the two files it writes. A test fails on a stale one. A new Luau release also
  updates `guest/LICENSES`.
- **Only the tests read a compiled guest from disk** (`Guest::compile_cached`, in
  `target/script-guest/`): it is machine code, run as it is. A server compiles its own. A test
  here takes `GUEST`, never `Guest::compile`, which costs it 4 s.
- **The guest asks its host for nothing but the contract**: no WASI. A new system call of the C
  library is answered in `guest/no_wasi.c`; the build fails on any other import.
- **Wasm proposals stay off**, exceptions apart (`host::engine`): turning one on needs the ADR.
