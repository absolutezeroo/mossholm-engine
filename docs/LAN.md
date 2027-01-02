# Playing on the local network (LAN)

How "Open to LAN" works for players, what to check when a guest cannot join, its known limits, and the manual checklist that proves it on real Windows machines (step LAN-4). Design: ADR 0018 (amendment of 2026-12-12), `reports/First game menu M0.md`; code: `game_server::lan` (open, guards, token service, announcer), `crates/game/src/lan.rs` (wiring), `game_client::net::{invitation, discovery}` and the Multiplayer screen.

## For players

- **Host**: in a world (Solo), open the pause menu (Escape), press "Open to LAN". The pause menu then shows the address (`192.168.x.y:port`) and a six-digit access code. Give both, by voice or message, to people **on your own network** only. The world stays open until it is saved and closed. The world's name is announced on the local network.
- **Guest**: on the title screen, Multiplayer. Worlds announced on the network are listed (address first, then the name): pick one, or type the address the host shows. Type the access code, then Join. Check that the address is the one the host shows: a name proves nothing.
- The same device always gets the same character in a host's world (its id is in the player's data folder, file `device-id`; deleting it loses those characters).

### Putting the game on another machine

Every machine that plays needs the executable and the content folder, from the same sources (a build of another protocol version is refused at Join):

1. On a machine that has the sources, on the same system as the other one: `cargo xtask dist`. It makes `target/releases/mossholm-<version>-<commit>-<system>.zip` (`.tar.gz` on Linux). If the licence of a file is not settled (none today) it says which, and only makes an archive to keep to yourself, with `--private`.
2. Extract it on the other machine:

   ```text
   mossholm-...\
     game.exe
     game_server.exe
     content\
       mossholm\
       mossholm_survival\
     README.txt, LICENSE and the third-party notices
   ```

3. Start `game.exe` there. Nothing else is needed but Microsoft's Visual C++ runtime, which most machines already have: when Windows says that `VCRUNTIME140.dll` was not found, install the "Visual C++ Redistributable" for x64 from Microsoft's site.

The game looks for `content` beside its executable first, then in the folder it is started from (a development build: in the repository it was built from); `VOXEL_CONTENT_DIR` names another folder. The title screen and the first line of the log say which version and which commit it is: give them with any defect. When it finds none it stops, and says which folders it looked at in its console and in `logs\game.log` (in the player's data folder, `%APPDATA%\mossholm`). The worlds, the settings and the log are in that data folder, never beside the executable. The dedicated server is in the same archive, but keeps its `server.ron` and its worlds in the folder it is started from.

## When a guest cannot join

| What the guest sees | Likely cause | What to do |
|---|---|---|
| The world is not listed | The guest's firewall blocks the game's discovery port (UDP 45860), the two machines are on different networks, or a VPN or virtual network adapter is in the way | Type the address the host shows; allow the game in the guest's firewall for private networks |
| "the host does not answer at ..." | The host's firewall blocks the game, or the network profile is Public, or the address is wrong | On the host: allow the game for private networks, set the network's profile to Private (below) |
| "wrong access code" | A typo, or the host's world was reopened (a new code each opening) | Type the code the host's pause menu shows now |
| "too many attempts" | Several wrong codes in a minute (from anyone on the network) | Wait a minute |
| "Could not join the host..." after the code was accepted | The host's firewall lets TCP through but not UDP, the world is full (`max_lan_guests`, default 4), or the invitation expired (30 s) | Check the firewall for both, then Join again (a new invitation) |
| "You are already in this world..." | The guest's last connection was lost and the host has not noticed yet, or the same device already plays there (two games on one computer share the device id) | Wait a few seconds and Join again, or leave with the other game first |

### Windows firewall and network profile (host and guest)

- The first time the game opens a port (the host opening to LAN, a guest's Multiplayer screen), Windows Defender Firewall asks whether to allow it, with two choices: private networks and public networks. Allow **private networks**.
- Pressing Cancel there can leave a **block rule** for the game, which wins over any later "allow" (Windows applies block rules first). To undo it: "Windows Defender Firewall with Advanced Security", Inbound Rules, delete the rules blocking `game.exe`, then allow it (needs an administrator account).
- Windows 11 sets a new Wi-Fi network to **Public** by default, where the game is not allowed in. At home: Settings, Network & internet, Wi-Fi (or Ethernet), the network's properties, Network profile type: **Private**. Never on a public network (café, hotel, school): everyone there could join with the code.

## Known limits (trusted network only, until the X1 security gate)

- Plain TCP and UDP: anyone on the network can read the access code, the guests' device ids and their invitations (INV-28, ADR 0018).
- A device id is a bearer secret: whoever learns it (on the network, from the guest's files, or as a host the guest joined) and has a host's code can take that guest's character in that host's world.
- A peer on the network can announce fake worlds (up to 32 listed) and keep guests out by sending wrong codes (counted on the host). The address can always be typed.
- lightyear 0.31.0 does not refuse a connect token used twice: an invitation can be replayed for its 30 s.

## Manual checklist (two Windows machines on one home network)

Run with a release build of `game` on both (the same one: "Putting the game on another machine" above). Write the date, the Windows versions and each result in the step's report when it is done.

1. Host: create a world, play, open the pause menu, "Open to LAN". Expected: the firewall prompt (allow private networks), then the address and a six-digit code. The address is the host's LAN address (not `127.0.0.1`).
2. Guest: Multiplayer. Expected: the firewall prompt (allow private networks), then the host's world listed within 2 s, address first.
3. Guest: pick it, type a wrong code. Expected: "wrong access code"; nothing starts.
4. Guest: type the right code, Join. Expected: the guest appears next to the host, both see each other move and each other's block edits.
5. Guest: pause menu, Disconnect, then Join again with the same code. Expected: the same character, where it left.
6. Host: set the network's profile to Public, close and reopen the world, open to LAN again (a new code). Guest: join. Expected: "the host does not answer" (the firewall blocks Public); set it back to Private: the guest joins.
7. Host: Save and quit to title while the guest plays. Expected: the guest returns to its title with a notice; the world is no longer listed on the guest's screen after about 6 s.
8. Host with a VPN or Hyper-V adapter enabled, if available: repeat step 2. Expected: the world is still listed (the guest joins the group on its default route's interface too).
