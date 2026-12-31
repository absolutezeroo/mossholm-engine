//! `cargo xtask menu-check`: the menu loop on the real game, not a test harness (M0-6 and M0-8 of
//! `reports/First game menu M0.md`): the given executable (built with
//! `--features debug_remote`) is started on a throwaway worlds folder and driven through its
//! debug channel (ADR 0027) as a player would through the menus: Solo (an empty list), New
//! world (a name and a seed typed), Create, Play, Escape and the pause menu's "Save and quit to
//! title", Solo and Play again on the same world (it was saved, closed and unlocked), leave
//! (`game/menu {"leave": true}`), Delete with its confirmation, Quit; before that, the options:
//! a setting and a key changed, found again in `client.ron` (a throwaway one, never the player's), then the largest
//! words with contrast, there and on the title; and in the world, the screen of the inventory opened and a button of it
//! pressed. Each step waits on what the game reports (`game/menu`, `game/status`), screenshots
//! are kept in `target/debug-captures/menu-*.png`, and the run fails on an `ERROR` log line,
//! a game that does not exit cleanly, a world left on the disk, or a button out of the window, cut or under another
//! at one of these steps.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::fly_bench::rpc::Client;
use crate::fly_bench::{DEFAULT_PORT, Game, TOKEN_FILE};
use crate::json::Json;
use crate::{Result, workspace_root};

pub const USAGE: &str = "cargo xtask menu-check <game executable> [options]
  Drives the real game through its title screen: Solo, play, pause and quit to the title, Solo
  again on the same world, leave, Quit; screenshots in target/debug-captures/menu-*.png. The executable must be
  built with `--features debug_remote`. It opens the game window for about a minute, unless:
  --offscreen       no window: the game draws into an image (ADR 0054), the computer stays free
  --port N          the game's debug channel port (default 15742)
  --timeout-s N     longest wait for each step, 10 to 600 (default 180)";

/// The world the run creates in `target/menu-check/worlds` (cleared first): its name, and
/// the folder id the game derives from it.
const WORLD_NAME: &str = "Menu Check";
const WORLD: &str = "menu-check";

/// How long a menu may take to come to rest (it opens with a motion) before its misplaced buttons are told.
const SETTLES: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq)]
struct Options {
    exe: PathBuf,
    port: u16,
    timeout: Duration,
    offscreen: bool,
}

/// The throwaway `client.ron` of a run without a window; the options part of the run then adds
/// what it changes.
const OFFSCREEN_CONFIG: &str = "(version: 1, remote: (offscreen: true))\n";

fn parse_args(args: &[String]) -> Result<Options> {
    let mut exe = None;
    let mut port = DEFAULT_PORT;
    let mut timeout_s: u64 = 180;
    let mut offscreen = false;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let mut value = |flag: &str| {
            rest.next()
                .ok_or_else(|| format!("{flag} needs a value\n\n{USAGE}"))
        };
        match arg.as_str() {
            "--port" => {
                port = value("--port")?
                    .parse()
                    .map_err(|_| "--port: not a port number".to_owned())?;
            }
            "--timeout-s" => {
                timeout_s = value("--timeout-s")?
                    .parse()
                    .map_err(|_| "--timeout-s: not a number".to_owned())?;
                if !(10..=600).contains(&timeout_s) {
                    return Err("--timeout-s: 10 to 600".to_owned());
                }
            }
            "--offscreen" => offscreen = true,
            flag if flag.starts_with("--") => {
                return Err(format!("unknown option {flag}\n\n{USAGE}"));
            }
            path if exe.is_none() => exe = Some(PathBuf::from(path)),
            extra => return Err(format!("unexpected argument {extra}\n\n{USAGE}")),
        }
    }
    Ok(Options {
        exe: exe.ok_or_else(|| format!("missing the game executable\n\n{USAGE}"))?,
        port,
        timeout: Duration::from_secs(timeout_s),
        offscreen,
    })
}

pub fn run(args: &[String]) -> Result<()> {
    let options = parse_args(args)?;
    let root = workspace_root();
    let out = root.join("target/menu-check");
    let worlds = out.join("worlds");
    if worlds.exists() {
        fs::remove_dir_all(&worlds).map_err(|e| format!("clearing {}: {e}", worlds.display()))?;
    }
    fs::create_dir_all(&worlds).map_err(|e| format!("creating {}: {e}", worlds.display()))?;
    let config = out.join("client.ron");
    if config.exists() {
        fs::remove_file(&config).map_err(|e| format!("clearing {}: {e}", config.display()))?;
    }
    if options.offscreen {
        fs::write(&config, OFFSCREEN_CONFIG)
            .map_err(|e| format!("writing {}: {e}", config.display()))?;
    }
    let env = [
        ("VOXEL_WORLDS_DIR", worlds.display().to_string()),
        ("VOXEL_CLIENT_CONFIG", config.display().to_string()),
    ];
    let mut game = Game::spawn(
        &options.exe,
        &[],
        &root,
        out.join("game.log"),
        &env,
        Stdio::null(),
    )?;
    game.wait_listening(options.timeout)?;
    let token = fs::read_to_string(root.join(TOKEN_FILE))
        .map_err(|e| format!("reading the token file {TOKEN_FILE}: {e}"))?
        .trim()
        .to_owned();
    let mut client = Client::new(options.port, token, Duration::from_secs(10));
    let mut run = Run {
        client: &mut client,
        game: &mut game,
        timeout: options.timeout,
        shots: Vec::new(),
    };

    let on = |screen: &'static str| {
        move |view: &MenuView| view.state == "title" && view.screen.as_deref() == Some(screen)
    };
    run.step("the title offers Solo and Quit", |view| {
        on("main")(view) && view.has_button("solo") && view.has_button("quit")
    })?;
    run.screenshot("menu-1-title")?;
    run.press("options")?;
    run.step("the options", on("options"))?;
    run.options(&config)?;
    run.easier_to_read(true)?;
    run.screenshot("menu-options-largest-words")?;
    run.press("done")?;
    run.step("the title with the largest words", on("main"))?;
    run.screenshot("menu-1-title-largest-words")?;
    run.press("options")?;
    run.step("the options again", on("options"))?;
    run.easier_to_read(false)?;
    run.press("done")?;
    run.step("back on the title from the options", on("main"))?;
    run.press("solo")?;
    run.step("an empty world list", |view| {
        on("solo")(view) && view.has_button("new-world")
    })?;
    run.press("new-world")?;
    run.step("the new world form", on("create_world"))?;
    run.call(
        "game/menu",
        &format!(r#"{{"fill":{{"field":"world-name","text":"{WORLD_NAME}"}}}}"#),
    )?;
    run.call("game/menu", r#"{"fill":{"field":"seed","text":"12345"}}"#)?;
    run.screenshot("menu-2-new-world")?;
    run.press("create")?;
    let play = format!("play:{WORLD}");
    run.step("the created world in the list", |view| {
        on("solo")(view) && view.has_button(&play)
    })?;
    run.screenshot("menu-3-world-list")?;
    for round in 1..=2 {
        run.press(&play)?;
        run.step(&format!("round {round}: in game"), |view| {
            // Not behind the loading screen, whose Cancel takes Escape.
            view.state == "session"
                && view.phase.as_deref() == Some("in_game")
                && !view.has_button("cancel-loading")
        })?;
        run.wait_terrain()?;
        run.screenshot(&format!("menu-{}-in-game", 3 + round))?;
        if round == 1 {
            run.inventory()?;
            // The player's path: Escape opens the pause menu, its quit button leaves.
            run.call("game/key", r#"{"key":"Escape"}"#)?;
            run.step("round 1: the pause menu", |view| {
                view.state == "session"
                    && view.screen.as_deref() == Some("pause")
                    && view.has_button("resume")
                    && view.has_button("quit-to-title")
            })?;
            run.screenshot("menu-4-paused")?;
            run.press("quit-to-title")?;
        } else {
            run.call("game/menu", r#"{"leave":true}"#)?;
        }
        run.step(&format!("round {round}: back on the title"), |view| {
            on("main")(view) && view.has_button("solo")
        })?;
        if let Some(notice) = run.view()?.notice {
            return Err(format!("round {round}: the title shows a notice: {notice}"));
        }
        run.press("solo")?;
        run.step(&format!("round {round}: the world listed again"), |view| {
            on("solo")(view) && view.has_button(&play)
        })?;
        if round == 1 {
            // Taken as the pause opened, kept as the world closed: a copy to look at (no menu in it).
            let kept = worlds.join(WORLD).join("preview.png");
            let copy = out.join("menu-5-world-picture.png");
            fs::copy(&kept, &copy)
                .map_err(|e| format!("the world has no picture, {}: {e}", kept.display()))?;
            run.shots.push(copy);
            run.screenshot("menu-5-world-list-played")?;
        }
    }
    run.press(&format!("open:{WORLD}"))?;
    let delete = format!("delete:{WORLD}");
    run.step("what may be done with the world", |view| {
        view.has_button(&delete)
    })?;
    run.screenshot("menu-6-world-actions")?;
    run.press(&delete)?;
    run.step("the deletion asks for a confirmation", |view| {
        view.has_button("confirm-delete")
    })?;
    run.press("confirm-delete")?;
    run.step("the list without the world", |view| {
        on("solo")(view)
            && view.has_button("new-world")
            && !view.buttons.iter().any(|(name, _)| *name == play)
    })?;
    if worlds.join(WORLD).exists() {
        return Err(format!(
            "{} is still on the disk",
            worlds.join(WORLD).display()
        ));
    }
    run.screenshot("menu-6-deleted")?;
    run.press("back")?;
    run.step("back on the main screen", on("main"))?;
    run.press("quit")?;
    let shots = run.shots.clone();
    wait_exit(&mut game, options.timeout)?;

    let log = game.log_text();
    let (errors, machine) = error_lines(&log);
    if !errors.is_empty() {
        return Err(format!("the game logged errors:\n{}", errors.join("\n")));
    }
    if !machine.is_empty() {
        println!(
            "  ignored {} error line(s) from this machine's Vulkan layers (not the game)",
            machine.len()
        );
    }
    println!(
        "menu-check: OK (title, options saved, the largest words, Solo, New world, Create, Play, the inventory, pause, quit to title, Play again, \
         leave, Delete, Quit; the world made, played twice and gone from the disk)"
    );
    for shot in shots {
        println!("  {}", shot.display());
    }
    Ok(())
}

/// What `game/menu` reports.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct MenuView {
    pub(crate) state: String,
    pub(crate) screen: Option<String>,
    pub(crate) phase: Option<String>,
    pub(crate) notice: Option<String>,
    pub(crate) buttons: Vec<(String, bool)>,
    /// Those out of the window, cut or under another: `name: why`.
    pub(crate) misplaced: Vec<String>,
    /// The options' rows: setting and value.
    pub(crate) settings: Vec<(String, String)>,
}

impl MenuView {
    pub(crate) fn of(json: &Json) -> Self {
        let text = |key: &str| json.get(key).and_then(Json::as_str).map(str::to_owned);
        let buttons = json
            .get("buttons")
            .and_then(Json::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(|button| {
                Some((
                    button.get("name")?.as_str()?.to_owned(),
                    button.get("disabled")?.as_bool()?,
                ))
            })
            .collect();
        let misplaced = json
            .get("misplaced")
            .and_then(Json::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(|button| {
                let (name, why) = (button.get("name")?.as_str()?, button.get("why")?.as_str()?);
                Some(format!("{name}: {why}"))
            })
            .collect();
        let settings = json
            .get("settings")
            .and_then(Json::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(|row| {
                Some((
                    row.get("name")?.as_str()?.to_owned(),
                    row.get("value")?.as_str()?.to_owned(),
                ))
            })
            .collect();
        Self {
            state: text("state").unwrap_or_default(),
            screen: text("screen"),
            phase: text("phase"),
            notice: text("notice"),
            buttons,
            misplaced,
            settings,
        }
    }

    /// The options show `setting` at `value`.
    fn shows(&self, setting: &str, value: &str) -> bool {
        self.settings
            .iter()
            .any(|(name, shown)| name == setting && shown == value)
    }

    /// The button is on screen and enabled.
    pub(crate) fn has_button(&self, name: &str) -> bool {
        self.buttons
            .iter()
            .any(|(button, disabled)| button == name && !disabled)
    }
}

/// Errors the machine reports, not the game: the Vulkan loader's messages about the graphics
/// layers other software installs (an overlay's missing manifest, a DLL that does not load),
/// logged by `wgpu_hal` when the instance is created, before the game runs any code.
const MACHINE_ERROR_TARGETS: &[&str] = &["wgpu_hal::vulkan::instance"];

/// The `ERROR` lines of a log (tracing's level field, ANSI colours or not), split into the
/// game's and the machine's ([`MACHINE_ERROR_TARGETS`]).
fn error_lines(log: &str) -> (Vec<&str>, Vec<&str>) {
    log.lines()
        .filter(|line| line.contains("ERROR"))
        .partition(|line| {
            !MACHINE_ERROR_TARGETS
                .iter()
                .any(|target| line.contains(target))
        })
}

struct Run<'a> {
    client: &'a mut Client,
    game: &'a mut Game,
    timeout: Duration,
    shots: Vec<PathBuf>,
}

impl Run<'_> {
    fn call(&mut self, method: &str, params: &str) -> Result<Json> {
        self.game.check_alive()?;
        self.client.call(method, params)
    }

    fn view(&mut self) -> Result<MenuView> {
        Ok(MenuView::of(&self.call("game/menu", "null")?))
    }

    fn press(&mut self, button: &str) -> Result<()> {
        println!("  press {button}");
        self.call("game/menu", &format!(r#"{{"activate":"{button}"}}"#))
            .map(drop)
    }

    /// Changes a setting and a key in the open options, and waits for both in `config`.
    fn options(&mut self, config: &Path) -> Result<()> {
        const FIELD_OF_VIEW: &str = "video.fov_degrees";
        self.press("tab:video")?;
        self.step("the Video page", |view| view.shows(FIELD_OF_VIEW, "70"))?;
        self.call(
            "game/menu",
            &format!(r#"{{"set":{{"setting":"{FIELD_OF_VIEW}","value":"90"}}}}"#),
        )?;
        self.step("the field of view changed", |view| {
            view.shows(FIELD_OF_VIEW, "90")
        })?;
        self.screenshot("menu-options-video")?;
        self.press("tab:keys")?;
        self.step("the Keys page", |view| {
            view.has_button("key:mossholm.jump:1")
        })?;
        self.press("key:mossholm.jump:1")?;
        self.call("game/key", r#"{"key":"KeyJ"}"#)?;
        self.step("the new key taken", |view| {
            view.has_button("reset-key:mossholm.jump")
        })?;
        self.screenshot("menu-options-keys")?;
        let deadline = Instant::now() + self.timeout;
        while Instant::now() < deadline {
            let saved = fs::read_to_string(config).unwrap_or_default();
            if saved.contains("fov_degrees: 90") && saved.contains("KeyJ") {
                println!("  ok: both saved in {}", config.display());
                return Ok(());
            }
            sleep(Duration::from_millis(250));
        }
        Err(format!(
            "the changes are not in {} after {:?}",
            config.display(),
            self.timeout
        ))
    }

    /// Asks for the largest words and for contrast in the open options, or for neither.
    fn easier_to_read(&mut self, asked: bool) -> Result<()> {
        const WORDS: &str = "interface.text_scale";
        const CONTRAST: &str = "interface.contrast";
        self.press("tab:video")?;
        let (words, contrast) = if asked {
            ("1.5", "true")
        } else {
            ("1", "false")
        };
        for (setting, value) in [(WORDS, words), (CONTRAST, contrast)] {
            // The page is made again when the one before changed it.
            self.step(&format!("the setting {setting}"), |view| {
                view.settings.iter().any(|(name, _)| name == setting)
            })?;
            self.call(
                "game/menu",
                &format!(r#"{{"set":{{"setting":"{setting}","value":"{value}"}}}}"#),
            )?;
            self.step(&format!("{setting} is {value}"), |view| {
                view.shows(setting, value)
            })?;
        }
        Ok(())
    }

    /// Opens the screen of the inventory with its key, presses its first button, and closes it.
    fn inventory(&mut self) -> Result<()> {
        let of_screen = |view: &MenuView| {
            let mut names = view.buttons.iter().filter(|(_, disabled)| !disabled);
            let found = names.find(|(name, _)| name.starts_with("screen:"));
            found.map(|(name, _)| name.clone())
        };
        self.call("game/key", r#"{"key":"KeyI"}"#)?;
        self.step("the screen of the inventory", |view| {
            of_screen(view).is_some()
        })?;
        self.screenshot("menu-4-inventory")?;
        if let Some(button) = of_screen(&self.view()?) {
            self.press(&button)?;
            self.step("the same screen, its button pressed", |view| {
                view.has_button(&button)
            })?;
            self.screenshot("menu-4-inventory-pressed")?;
        }
        self.call("game/key", r#"{"key":"Escape"}"#)?;
        self.step("the screen closed", |view| of_screen(view).is_none())
    }

    /// Polls `game/menu` until `done` and every button is in its place, or fails: after the step timeout with the last
    /// view, or when a button is still misplaced once the menu had the time to settle.
    fn step(&mut self, what: &str, done: impl Fn(&MenuView) -> bool) -> Result<()> {
        let deadline = Instant::now() + self.timeout;
        let mut last = MenuView::default();
        let mut reached = None;
        while Instant::now() < deadline {
            // The channel may refuse while the game is busy (a full mailbox): retry.
            if let Ok(view) = self.view() {
                if done(&view) {
                    if view.misplaced.is_empty() {
                        println!("  ok: {what}");
                        return Ok(());
                    }
                    if reached.get_or_insert_with(Instant::now).elapsed() > SETTLES {
                        // Kept to look at; the buttons are the error, not a screenshot that fails.
                        let _ = self.screenshot("menu-misplaced");
                        return Err(format!(
                            "{what}: buttons are not in their place (target/debug-captures/menu-misplaced.png):\n  {}",
                            view.misplaced.join("\n  ")
                        ));
                    }
                }
                if view.screen.as_deref() == Some("solo") {
                    // Among many worlds, its row is built once it is in sight. Refused where it is not listed.
                    let _ = self.call("game/menu", &format!(r#"{{"reach":"{WORLD}"}}"#));
                }
                last = view;
            }
            self.game.check_alive()?;
            sleep(Duration::from_millis(250));
        }
        Err(format!(
            "{what}: not reached after {:?}; last view {last:?}",
            self.timeout
        ))
    }

    /// The player in the world and the terrain around it meshed, nothing left to mesh, for a
    /// screenshot that shows the world (the terrain may finish meshing before the player
    /// spawns: the camera then has nothing to follow).
    fn wait_terrain(&mut self) -> Result<()> {
        let deadline = Instant::now() + self.timeout;
        while Instant::now() < deadline {
            if let Ok(status) = self.call("game/status", "null") {
                let number = |keys: &[&str]| status.path(keys).and_then(Json::as_f64);
                let meshed = number(&["chunks", "meshed"]).unwrap_or(0.0);
                let queued: f64 = ["pending", "in_flight", "finished"]
                    .into_iter()
                    .map(|field| number(&["mesh_queue", field]).unwrap_or(0.0))
                    .sum();
                let position = status
                    .path(&["player", "position"])
                    .and_then(Json::as_array)
                    .map(|p| {
                        p.iter()
                            .filter_map(Json::as_f64)
                            .map(|v| format!("{v:.1}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    });
                if let Some(position) = position
                    && meshed > 0.0
                    && queued == 0.0
                {
                    println!("  player at ({position}), {meshed} chunks meshed");
                    return Ok(());
                }
            }
            sleep(Duration::from_millis(250));
        }
        Err(format!(
            "no player in a meshed world after {:?}",
            self.timeout
        ))
    }

    /// Takes a screenshot and waits for its file.
    fn screenshot(&mut self, name: &str) -> Result<()> {
        let answer = self.call("game/screenshot", &format!(r#"{{"name":"{name}"}}"#))?;
        let path = answer
            .get("path")
            .and_then(Json::as_str)
            .map(PathBuf::from)
            .ok_or_else(|| format!("game/screenshot: no path in {answer:?}"))?;
        wait_file(&path, Duration::from_secs(30))?;
        self.shots.push(path);
        Ok(())
    }
}

fn wait_file(path: &Path, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    while !path.exists() {
        if Instant::now() > deadline {
            return Err(format!(
                "{} was not written after {timeout:?}",
                path.display()
            ));
        }
        sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Waits for the game to exit by itself, with success.
fn wait_exit(game: &mut Game, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        match game.child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                return Err(format!(
                    "the game exited with {status}:\n{}",
                    game.log_tail()
                ));
            }
            Ok(None) if Instant::now() > deadline => {
                return Err(format!(
                    "the game did not exit after Quit within {timeout:?}"
                ));
            }
            Ok(None) => sleep(Duration::from_millis(200)),
            Err(e) => return Err(format!("cannot watch the game process: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_need_the_executable_and_bound_the_timeout() {
        let args = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let options = parse_args(&args(&["game.exe"])).unwrap();
        assert_eq!(options.port, DEFAULT_PORT);
        assert_eq!(options.timeout, Duration::from_secs(180));
        assert!(!options.offscreen, "a window unless asked");
        assert!(
            parse_args(&args(&["game.exe", "--offscreen"]))
                .unwrap()
                .offscreen
        );
        assert!(parse_args(&args(&[])).is_err());
        assert!(parse_args(&args(&["game.exe", "--timeout-s", "5"])).is_err());
        assert!(parse_args(&args(&["game.exe", "--bogus"])).is_err());
    }

    #[test]
    fn the_menu_view_reads_game_menu() {
        let json = Json::parse(
            r#"{"state":"title","screen":"solo","phase":null,"notice":"gone","buttons":[{"name":"quit","disabled":false},{"name":"solo","disabled":true}],"misplaced":[{"name":"quit","why":"out of the window"}],"settings":[{"name":"video.fov_degrees","value":"70","error":null}]}"#,
        )
        .unwrap();
        let view = MenuView::of(&json);
        assert_eq!(view.state, "title");
        assert_eq!(view.screen.as_deref(), Some("solo"));
        assert_eq!(view.phase, None);
        assert_eq!(view.notice.as_deref(), Some("gone"));
        assert!(view.has_button("quit"));
        assert!(!view.has_button("solo"), "disabled");
        assert_eq!(view.misplaced, ["quit: out of the window"]);
        assert!(view.shows("video.fov_degrees", "70"));
        assert!(!view.shows("video.fov_degrees", "90"));
        assert!(!view.has_button("multiplayer"));
        let paused = Json::parse(
            r#"{"state":"session","screen":"pause","phase":"in_game","notice":null,"buttons":[{"name":"quit-to-title","disabled":false},{"name":"resume","disabled":false}]}"#,
        )
        .unwrap();
        let view = MenuView::of(&paused);
        assert_eq!(view.screen.as_deref(), Some("pause"));
        assert!(
            view.misplaced.is_empty(),
            "an older game says nothing of it"
        );
        assert_eq!(view.phase.as_deref(), Some("in_game"));
        assert!(view.has_button("quit-to-title"));
    }

    #[test]
    fn error_lines_are_found_and_the_machines_set_apart() {
        let log = "2026 INFO ok\n2026 \u{1b}[31mERROR\u{1b}[0m game_client: bad\n2026 WARN meh\n\
                   2026 ERROR wgpu_hal::vulkan::instance: GENERAL [Loader Message (0x0)]";
        let (game, machine) = error_lines(log);
        assert_eq!(game.len(), 1);
        assert_eq!(machine.len(), 1);
    }
}
