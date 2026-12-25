//! The in-game command console, client side (step D5-7a, ADR 0031): a one-line field to type
//! a command, sent as `ClientIntent::Command` for the server to parse and check, and a log of
//! the server's replies. The client checks nothing but the wire's bound: it sends an intent,
//! the server decides (INV-01).
//!
//! - Opening: T (physical, like the client's other keys) or `/` (the **logical** key, so it
//!   works where the layout puts it: Shift+`:` on AZERTY) opens [`Console::Open`], a sub-state
//!   of `ClientPhase::InGame`, so it exists only in game and closes with it. Not while paused,
//!   with the F4 free camera on, or with the F3 modifier held (every key is then a chord's). The field is
//!   spawned in the frame's `StateTransition`, after Bevy's focus dispatch already sent the
//!   opening press elsewhere: the key is never typed into it, and its OS repeats are dropped
//!   until it is released ([`ConsoleInput::opening_key`]). The line starts empty either way; a
//!   typed leading `/` is accepted and removed.
//! - While open: the player's controls are off (`player::input_gate`), the cursor is free, and
//!   every key pressed is hidden from `ButtonInput<KeyCode>` until released ([`swallow_keys`],
//!   the F3 chord reader's pattern), so no gameplay key reader acts on typed text, even after
//!   the console closes on a key still held. F3 chords still fire while it is open (their
//!   reader reads the keyboard's messages); their key is also typed in the field. The field keeps the focus (a click on
//!   the world takes it away; it comes back).
//! - Escape closes the console and nothing else: [`swallow_keys`] reads it before
//!   `menu::pause::toggle_pause`, which also ignores Escape while the console is open (defence
//!   in depth: Bevy's text field blurs on Escape during its dispatch, so "a field has focus" is
//!   no longer true when the pause reads the key).
//! - Enter sends the line once (a flag written at once, read in `PostUpdate` after Bevy applied
//!   this frame's typing), clears the field and keeps the console open. A line over
//!   `MAX_COMMAND_LINE_BYTES` once its `/` is removed is refused here with a log line. Up and
//!   Down recall the lines sent ([`history`]). Tab completes the command's name (step D5-10,
//!   [`complete`]) against the names the server says the player may run
//!   (`WorldToClient::CommandNames`, forwarded as [`CommandNamesArrived`] into
//!   [`KnownCommands`]): one match is written whole with a space, several are completed to
//!   their common prefix and listed in the log; Tab always keeps the focus in the field.
//! - Replies (`WorldToClient::CommandReply`, forwarded by `net::world_sync` as
//!   [`CommandReplied`]) are matched to their request by id and worded in the player's language
//!   ([`text`]); a failure shows the line sent with its failing part marked. The log keeps the
//!   last [`LOG_LINES`] lines, as worded when they came, and is shown while the console is open.
//!
//! The key handlers of the field are an **entity** observer on it: Bevy runs global observers
//! (the text widget's) before entity ones at each hop of a `FocusedInput`, so this one sees
//! every key after the widget queued its edit and can replace it (history recall drops the
//! widget's `TextEdit::Up`), whatever the order among global observers (unspecified).

mod complete;
mod history;
mod text;

use std::collections::VecDeque;

use bevy::input::keyboard::{Key, KeyCode, KeyboardFocusLost, KeyboardInput};
use bevy::input::{ButtonState, InputSystems};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{AutoFocus, FocusCause, FocusedInput, InputFocus, InputFocusSystems};
use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextSystems, TextCursorStyle, TextEdit};
use bevy::ui::UiSystems;
use bevy::ui_widgets::TextInput;
use game_net::IntentChannel;
use game_protocol::{ClientIntent, CommandLine, CommandOutcome, MAX_COMMAND_LINE_BYTES};
use lightyear::prelude::client::Client;
use lightyear::prelude::{Connected, MessageSender, MessageSystems};

use history::CommandHistory;
use text::{LogLine, Prepared, Tone};

use crate::ClientPhase;
use crate::debug::chord::ChordState;
use crate::input::trigger::Trigger;
use crate::input::{Keymap, action};
use crate::player::input_gate::PlayerControls;
use crate::session::reset_on_leave;
use crate::texts::Texts;
use crate::ui::theme::UiTheme;

/// Opens the console too, matched on the logical key (its place depends on the layout).
const OPEN_CHARACTER: &str = "/";
/// The field's bound in characters: a leading `/` plus the wire's bound. The bound that
/// matters is in bytes, checked when sending ([`text::prepare_line`]).
const FIELD_MAX_CHARACTERS: usize = MAX_COMMAND_LINE_BYTES + 1;
/// Log lines kept: a safety bound on memory, not a tunable (the oldest goes first).
const LOG_LINES: usize = 50;
/// Requests waiting for their reply, remembered to mark a failure in the line sent: a
/// safety bound (the server answers each in order; past it, the oldest reply shows no mark).
const PENDING_REQUESTS: usize = 32;

/// Colours of the log, code values until the art pass, like `UiTheme`'s.
const ECHO_COLOR: Color = Color::srgb(0.72, 0.74, 0.78);
const ERROR_COLOR: Color = Color::srgb(1.0, 0.62, 0.55);
const MARK_COLOR: Color = Color::srgb(1.0, 0.36, 0.3);
const LOG_BACKGROUND: Color = Color::srgba(0.05, 0.08, 0.14, 0.6);

/// Whether the console is open: a sub-state of [`ClientPhase::InGame`], so it exists only in
/// game, starts `Closed` in each game, and closes (with its screen) when the game ends.
#[derive(SubStates, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[source(ClientPhase = ClientPhase::InGame)]
pub enum Console {
    #[default]
    Closed,
    /// The field has the keyboard: the player's controls are off.
    Open,
}

/// A server's answer to a command, forwarded by `net::world_sync` (which reads the server's
/// messages) to the console.
#[derive(Message, Clone, PartialEq, Eq, Debug)]
pub struct CommandReplied {
    pub request_id: u32,
    pub outcome: CommandOutcome,
}

/// A part of the server's list of the commands the player may run (step D5-10), forwarded
/// by `net::world_sync`: `first` starts a new list.
#[derive(Message, Clone, PartialEq, Eq, Debug)]
pub struct CommandNamesArrived {
    pub first: bool,
    pub names: Vec<String>,
}

/// The most command names kept for completion: a server sending more is cut there (the list
/// only helps typing; the server checks every command).
const MAX_KNOWN_COMMANDS: usize = 1_024;

/// The commands the server says the player may run, for completion (step D5-10). Reset with
/// the session.
#[derive(Resource, Default, Debug)]
pub(crate) struct KnownCommands {
    names: Vec<String>,
}

impl KnownCommands {
    fn learn(&mut self, part: &CommandNamesArrived) {
        if part.first {
            self.names.clear();
        }
        let room = MAX_KNOWN_COMMANDS.saturating_sub(self.names.len());
        self.names.extend(part.names.iter().take(room).cloned());
    }
}

/// A line to send, written by the console and sent on the connection by
/// [`send_command_requests`] (tests read it there).
#[derive(Message, Clone, PartialEq, Eq, Debug)]
struct CommandRequest {
    request_id: u32,
    line: CommandLine,
}

/// The log, the requests waiting for their reply, and the next request id. Reset with the
/// session.
#[derive(Resource, Default, Debug)]
struct ConsoleLog {
    lines: VecDeque<LogLine>,
    /// `(request id, line sent)`, oldest first.
    pending: VecDeque<(u32, String)>,
    next_request_id: u32,
}

impl ConsoleLog {
    fn lines(&self) -> impl Iterator<Item = &LogLine> {
        self.lines.iter()
    }

    fn push(&mut self, line: LogLine) {
        while self.lines.len() >= LOG_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    /// `line` is sent: echoed, remembered for its reply. Returns its request id (increasing,
    /// wrapping: the server only echoes it).
    fn send(&mut self, line: &str) -> u32 {
        let request_id = self.next_request_id;
        self.next_request_id = request_id.wrapping_add(1);
        while self.pending.len() >= PENDING_REQUESTS {
            self.pending.pop_front();
        }
        self.pending.push_back((request_id, line.to_owned()));
        self.push(text::echo_line(line));
        request_id
    }

    /// The server answered `request_id`. A reply to no pending request (sent before the
    /// bound dropped it, or a confused server) is still shown, without a mark.
    fn reply(&mut self, request_id: u32, outcome: &CommandOutcome, texts: &Texts) {
        let sent = self
            .pending
            .iter()
            .position(|(id, _)| *id == request_id)
            .and_then(|index| self.pending.remove(index))
            .map(|(_, line)| line);
        if sent.is_none() {
            debug!(request_id, "a command reply to no pending request");
        }
        for line in text::outcome_lines(sent.as_deref(), outcome, texts) {
            self.push(line);
        }
    }
}

/// What the field's key handler tells the rest of the console within a frame.
#[derive(Resource, Default, Debug)]
struct ConsoleInput {
    /// Enter was pressed: the line is sent in `PostUpdate` ([`submit_line`]). Written at
    /// once by the observer, so two Enters in one frame send one line.
    submit: bool,
    /// Tab was pressed: the line is completed in `PostUpdate` ([`complete_line`]), once this
    /// frame's typing is applied (review of D5-10: completing the text applied so far lost
    /// the keys typed in the same frame).
    complete: bool,
    /// The key that opened the console, until it is released: its OS repeats are not typed.
    opening_key: Option<KeyCode>,
}

/// Keys pressed while the console was open and not released yet: hidden from
/// `ButtonInput<KeyCode>` until released, even once the console is closed.
#[derive(Resource, Default, Debug)]
pub(crate) struct ConsoleKeys {
    swallowed: Vec<KeyCode>,
}

/// The console's screen.
#[derive(Component)]
struct ConsoleRoot;

/// The console's text field.
#[derive(Component)]
pub(crate) struct ConsoleField;

/// The panel the log lines are shown in.
#[derive(Component)]
struct ConsoleLogPanel;

/// One shown log line.
#[derive(Component)]
struct ConsoleLogLine;

pub fn plugin(app: &mut App) {
    crate::input::ensure_keymap(app);
    // The source state (`ClientPhase`) is the net plugin's; a state's systems only need it to
    // exist once the app runs.
    app.add_sub_state::<Console>()
        // Also registered by `net::world_sync` (a headless client has no console).
        .add_message::<CommandReplied>()
        .add_message::<CommandNamesArrived>()
        .add_message::<CommandRequest>()
        .init_resource::<ConsoleLog>()
        .init_resource::<KnownCommands>()
        .init_resource::<CommandHistory>()
        .init_resource::<ConsoleInput>()
        .init_resource::<ConsoleKeys>()
        .init_resource::<Texts>()
        .add_systems(
            PreUpdate,
            (open_console, swallow_keys)
                .chain()
                .after(InputSystems)
                // F3+key is a chord: its key is swallowed first.
                .after(crate::debug::chord::read_chords)
                // The focus as it was when the key went down.
                .before(InputFocusSystems::Dispatch),
        )
        .add_systems(
            OnEnter(Console::Open),
            (open_screen, crate::player::camera::release_cursor),
        )
        .add_systems(OnExit(Console::Open), close_screen)
        .add_systems(
            Update,
            (
                read_replies,
                // In a session only: a part read after it ended (messages live two frames)
                // must not refill the list `SessionReset` emptied.
                learn_command_names.run_if(in_state(crate::AppState::Session)),
                keep_field_focused.run_if(in_state(Console::Open)),
                show_log
                    .run_if(in_state(Console::Open))
                    .run_if(log_stale),
            )
                .chain()
                .in_set(crate::schedule::ClientSet::Ui),
        )
        .add_systems(
            PostUpdate,
            (
                complete_line.run_if(in_state(Console::Open)),
                submit_line.run_if(in_state(Console::Open)),
                send_command_requests,
            )
                .chain()
                // The field's text includes this frame's typing.
                .after(EditableTextSystems)
                // The field is laid out as completed or cleared, and a command leaves with
                // this frame's messages.
                .before(UiSystems::PostLayout)
                .before(MessageSystems::Send),
        );
    // A session's log, requests and lines stay with it.
    reset_on_leave::<ConsoleLog>(app);
    reset_on_leave::<CommandHistory>(app);
    reset_on_leave::<ConsoleInput>(app);
    reset_on_leave::<KnownCommands>(app);
}

/// The server's list of the commands the player may run, kept for completion.
fn learn_command_names(
    mut parts: MessageReader<'_, '_, CommandNamesArrived>,
    mut known: ResMut<'_, KnownCommands>,
) {
    for part in parts.read() {
        known.learn(part);
    }
}

/// The console action's key or `/` opens the console in game, when the player's controls are on (not paused, no
/// free camera, no text field focused) and the F3 modifier is not held. The key presses are
/// read every frame, so a press from a frame where the console could not open never opens it
/// later.
fn open_console(
    mut presses: MessageReader<'_, '_, KeyboardInput>,
    console: Option<Res<'_, State<Console>>>,
    next: Option<ResMut<'_, NextState<Console>>>,
    controls: PlayerControls<'_, '_>,
    keys: Res<'_, ButtonInput<KeyCode>>,
    chord: Option<Res<'_, ChordState>>,
    keymap: Res<'_, Keymap>,
    mouse: Option<Res<'_, ButtonInput<MouseButton>>>,
    mut input: ResMut<'_, ConsoleInput>,
) {
    let mut opening_key = None;
    for press in presses.read() {
        if opens_console(press, &keymap) {
            opening_key = Some(press.key_code);
        }
    }
    // A mouse button types nothing to hide.
    let by_mouse = mouse.is_some_and(|mouse| {
        keymap
            .triggers(action::CONSOLE)
            .iter()
            .any(|trigger| matches!(trigger, Trigger::Mouse(button) if mouse.just_pressed(*button)))
    });
    if opening_key.is_none() && !by_mouse {
        return;
    }
    let closed = console.is_some_and(|console| *console.get() == Console::Closed);
    let modifier_held = chord.is_some_and(|chord| chord.held());
    // Escape (the pause) or F4 (the free camera) in the same frame wins: their states are
    // read before this frame's transitions, so both would open (review of D5-7a).
    let other_mode =
        keys.just_pressed(KeyCode::Escape) || keys.just_pressed(crate::debug::free_camera::TOGGLE);
    if !closed || modifier_held || other_mode || !controls.active() {
        return;
    }
    if let Some(mut next) = next {
        next.set(Console::Open);
        input.opening_key = opening_key;
    }
}

/// A first press of the console's key, or of whatever key gives `/`. Read from the press
/// itself, not the action: the console hides the key that opened it until its release.
fn opens_console(press: &KeyboardInput, keymap: &Keymap) -> bool {
    press.state == ButtonState::Pressed
        && !press.repeat
        && (keymap
            .triggers(action::CONSOLE)
            .contains(&Trigger::Key(press.key_code))
            || matches!(&press.logical_key, Key::Character(c) if c.as_str() == OPEN_CHARACTER))
}

/// While the console is open, Escape closes it, and every key pressed is hidden from
/// `ButtonInput<KeyCode>` until released (OS repeats of a reset key would press it again).
/// Runs before the pause's Escape (`menu::pause::toggle_pause`) and every gameplay reader.
pub(crate) fn swallow_keys(
    mut events: MessageReader<'_, '_, KeyboardInput>,
    mut focus_lost: MessageReader<'_, '_, KeyboardFocusLost>,
    console: Option<Res<'_, State<Console>>>,
    next: Option<ResMut<'_, NextState<Console>>>,
    mut keys: ResMut<'_, ButtonInput<KeyCode>>,
    mut state: ResMut<'_, ConsoleKeys>,
) {
    let open = console.is_some_and(|console| *console.get() == Console::Open);
    if open
        && keys.just_pressed(KeyCode::Escape)
        && let Some(mut next) = next
    {
        next.set(Console::Closed);
    }
    for event in events.read() {
        match event.state {
            ButtonState::Pressed => {
                if open && !state.swallowed.contains(&event.key_code) {
                    state.swallowed.push(event.key_code);
                }
            }
            ButtonState::Released => state.swallowed.retain(|&key| key != event.key_code),
        }
    }
    // Bevy releases every key on focus loss without sending the releases.
    if !focus_lost.is_empty() {
        focus_lost.clear();
        state.swallowed.clear();
    }
    if open {
        // Keys held since before the console opened too: the field has the keyboard.
        keys.reset_all();
    }
    for &key in &state.swallowed {
        keys.reset(key);
    }
}

/// The console's screen, bottom left: the log over the field, which takes the focus.
fn open_screen(
    mut commands: Commands<'_, '_>,
    theme: Res<'_, UiTheme>,
    mut history: ResMut<'_, CommandHistory>,
) {
    history.stop_recalling();
    let font = TextFont {
        font_size: FontSize::Px(theme.notice_font_size),
        ..default()
    };
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(theme.gap),
                bottom: px(theme.gap),
                width: percent(60),
                flex_direction: FlexDirection::Column,
                row_gap: px(theme.gap * 0.4),
                ..default()
            },
            ConsoleRoot,
            DespawnOnExit(Console::Open),
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    // The newest lines at the bottom; the oldest are clipped at the top.
                    justify_content: JustifyContent::FlexEnd,
                    max_height: Val::Vh(45.0),
                    overflow: Overflow::clip_y(),
                    padding: UiRect::all(px(theme.gap * 0.5)),
                    ..default()
                },
                BackgroundColor(LOG_BACKGROUND),
                ConsoleLogPanel,
            ));
            root.spawn((
                Node {
                    width: percent(100),
                    border: UiRect::all(px(theme.button_border)),
                    padding: UiRect::all(px(theme.gap * 0.5)),
                    border_radius: BorderRadius::all(px(theme.button_radius * 0.5)),
                    ..default()
                },
                ConsoleField,
                TextInput,
                // Clickable into: `PointerFocusPlugin` gives a click's focus only to a
                // `TabIndex` entity, else the click clears the focus (Bevy 0.20.1).
                TabIndex(0),
                AutoFocus,
                EditableText {
                    max_characters: Some(FIELD_MAX_CHARACTERS),
                    ..EditableText::new("")
                },
                TextCursorStyle::default(),
                font.clone(),
                TextColor(theme.text),
                BackgroundColor(theme.field),
                BorderColor::all(theme.button_border_color),
            ))
            .observe(on_field_key);
        });
}

/// The screen goes with the state (`DespawnOnExit`); the keyboard is nobody's, and the next
/// opening starts afresh.
fn close_screen(
    mut input: ResMut<'_, ConsoleInput>,
    focus: Option<ResMut<'_, InputFocus>>,
    fields: Query<'_, '_, (), With<ConsoleField>>,
) {
    *input = ConsoleInput::default();
    if let Some(mut focus) = focus
        && focus.get().is_some_and(|focused| fields.contains(focused))
    {
        focus.clear();
    }
}

/// The field's keys, after the text widget's own handler (an entity observer runs after the
/// global ones at the same hop, Bevy 0.20.1 `event/trigger.rs`): Enter sends, Up and Down
/// recall, Tab completes and stays in the field, the opening key's repeats are dropped.
fn on_field_key(
    mut input: On<'_, '_, FocusedInput<KeyboardInput>>,
    mut fields: Query<'_, '_, &mut EditableText, With<ConsoleField>>,
    mut history: ResMut<'_, CommandHistory>,
    mut state: ResMut<'_, ConsoleInput>,
) {
    let Ok(mut field) = fields.get_mut(input.event_target()) else {
        return;
    };
    let key = input.input.clone();
    if state.opening_key == Some(key.key_code) {
        if key.state == ButtonState::Pressed && key.repeat {
            // The widget typed the repeat of the key that opened the console: undone, only if
            // the last edit is exactly that key's text.
            let typed_repeat = matches!(
                (field.pending_edits.last(), key.text.as_ref()),
                (Some(TextEdit::Insert(inserted)), Some(text)) if inserted == text
            );
            if typed_repeat {
                field.pending_edits.pop();
            }
            return;
        }
        // Released, or pressed again: typed normally from now on.
        state.opening_key = None;
    }
    if key.state != ButtonState::Pressed {
        return;
    }
    if is_tab(&key) {
        // Otherwise Tab navigation, at the window, moves the focus out of the field.
        input.propagate(false);
        if !field.is_composing() {
            state.complete = true;
        }
        return;
    }
    // While an input method composes, Enter and the arrows are its own (the widget stops
    // propagating them, but this observer runs at the same hop).
    if field.is_composing() {
        return;
    }
    if is_enter(&key) {
        if !key.repeat {
            state.submit = true;
        }
        return;
    }
    let recalled = if is_up(&key) {
        let current = field.value().to_string();
        history.older(&current).map(str::to_owned)
    } else if is_down(&key) {
        history.newer()
    } else {
        return;
    };
    // The widget queued a caret move up or down: meaningless in one line, and it would land
    // after the recalled text.
    field
        .pending_edits
        .retain(|edit| !matches!(edit, TextEdit::Up(_) | TextEdit::Down(_)));
    if let Some(line) = recalled {
        // As `EditableText::clear` does: the text replaced, the edits queued before it
        // dropped, the caret at the end. `set_text` ignores `max_characters`: history lines
        // were sent, so they are within it.
        field.editor.set_text(&line);
        field.pending_edits.clear();
        field.queue_edit(TextEdit::TextEnd(false));
    }
}

fn is_enter(key: &KeyboardInput) -> bool {
    matches!(key.key_code, KeyCode::Enter | KeyCode::NumpadEnter) || key.logical_key == Key::Enter
}

fn is_tab(key: &KeyboardInput) -> bool {
    key.key_code == KeyCode::Tab || key.logical_key == Key::Tab
}

fn is_up(key: &KeyboardInput) -> bool {
    key.key_code == KeyCode::ArrowUp || key.logical_key == Key::ArrowUp
}

fn is_down(key: &KeyboardInput) -> bool {
    key.key_code == KeyCode::ArrowDown || key.logical_key == Key::ArrowDown
}

/// The most names a completion lists in the log; the rest are counted.
const MAX_LISTED_CHOICES: usize = 32;

/// Tab was pressed this frame: the line (this frame's typing applied) has its command's name
/// completed ([`complete`]): one match written whole with a space, several completed to their
/// common prefix and listed in the log (at most [`MAX_LISTED_CHOICES`]).
fn complete_line(
    mut state: ResMut<'_, ConsoleInput>,
    mut fields: Query<'_, '_, &mut EditableText, With<ConsoleField>>,
    known: Res<'_, KnownCommands>,
    texts: Res<'_, Texts>,
    mut log: ResMut<'_, ConsoleLog>,
) {
    if !std::mem::take(&mut state.complete) {
        return;
    }
    let Ok(mut field) = fields.single_mut() else {
        return;
    };
    let current = field.value().to_string();
    let completed = match complete::complete(&current, &known.names) {
        complete::Completion::None => None,
        complete::Completion::Line(line) => Some(line),
        complete::Completion::Choices { line, names } => {
            let mut shown = names
                .iter()
                .take(MAX_LISTED_CHOICES)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join("  ");
            if names.len() > MAX_LISTED_CHOICES {
                let more = names.len() - MAX_LISTED_CHOICES;
                shown = texts.say("mossholm.console.more_names", &[&shown, &more]);
            }
            log.push(LogLine::one(Tone::Reply, &shown));
            Some(line)
        }
    };
    if let Some(line) = completed.filter(|line| *line != current) {
        // As a history recall does: within `max_characters`, since a name is at most
        // `MAX_COMMAND_NAME_BYTES`.
        field.editor.set_text(&line);
        field.pending_edits.clear();
        field.queue_edit(TextEdit::TextEnd(false));
    }
}

/// Enter was pressed this frame: the line (this frame's typing applied) is sent, or refused
/// when too long; the field is cleared once sent.
fn submit_line(
    mut state: ResMut<'_, ConsoleInput>,
    mut fields: Query<'_, '_, &mut EditableText, With<ConsoleField>>,
    mut history: ResMut<'_, CommandHistory>,
    mut log: ResMut<'_, ConsoleLog>,
    mut requests: MessageWriter<'_, CommandRequest>,
    texts: Res<'_, Texts>,
) {
    if !state.submit {
        return;
    }
    state.submit = false;
    let Ok(mut field) = fields.single_mut() else {
        return;
    };
    let typed = field.value().to_string();
    match text::prepare_line(&typed) {
        Prepared::Nothing => {}
        // Kept in the field, to be shortened.
        Prepared::TooLong { bytes } => log.push(text::too_long_line(bytes, &texts)),
        Prepared::Ready(line) => {
            let request_id = log.send(line.as_str());
            history.push(&typed);
            requests.write(CommandRequest { request_id, line });
            field.clear();
        }
    }
}

/// Sends each line on the connection's intent channel (reliable, ordered).
fn send_command_requests(
    mut requests: MessageReader<'_, '_, CommandRequest>,
    mut senders: Query<'_, '_, &mut MessageSender<ClientIntent>, (With<Client>, With<Connected>)>,
) {
    for request in requests.read() {
        let Ok(mut sender) = senders.single_mut() else {
            debug!(
                request_id = request.request_id,
                "no connection: command not sent"
            );
            continue;
        };
        sender.send::<IntentChannel>(ClientIntent::Command {
            request_id: request.request_id,
            line: request.line.clone(),
        });
    }
}

/// Replies go to the log, open or closed.
fn read_replies(
    mut replies: MessageReader<'_, '_, CommandReplied>,
    texts: Res<'_, Texts>,
    mut log: ResMut<'_, ConsoleLog>,
) {
    for reply in replies.read() {
        log.reply(reply.request_id, &reply.outcome, &texts);
    }
}

/// A click on the world clears the focus (`PointerFocusPlugin`): the field takes it back
/// while the console is open, so typing never walks.
pub(crate) fn keep_field_focused(
    focus: Option<ResMut<'_, InputFocus>>,
    fields: Query<'_, '_, Entity, With<ConsoleField>>,
) {
    if let (Some(mut focus), Ok(field)) = (focus, fields.single())
        && focus.get() != Some(field)
    {
        focus.set(field, FocusCause::Navigated);
    }
}

/// The log changed, or its panel was just spawned.
fn log_stale(log: Res<'_, ConsoleLog>, new: Query<'_, '_, (), Added<ConsoleLogPanel>>) -> bool {
    log.is_changed() || !new.is_empty()
}

/// The log's lines, rebuilt only when it changed (at most [`LOG_LINES`] small texts).
fn show_log(
    log: Res<'_, ConsoleLog>,
    panels: Query<'_, '_, Entity, With<ConsoleLogPanel>>,
    shown: Query<'_, '_, Entity, With<ConsoleLogLine>>,
    theme: Res<'_, UiTheme>,
    mut commands: Commands<'_, '_>,
) {
    for line in &shown {
        commands.entity(line).despawn();
    }
    let font = TextFont {
        font_size: FontSize::Px(theme.notice_font_size),
        ..default()
    };
    for panel in &panels {
        commands.entity(panel).with_children(|panel| {
            for line in log.lines() {
                panel
                    .spawn((
                        Text::default(),
                        font.clone(),
                        TextColor(theme.text),
                        ConsoleLogLine,
                    ))
                    .with_children(|text| {
                        for segment in line.segments() {
                            text.spawn((
                                TextSpan::new(segment.text.clone()),
                                font.clone(),
                                TextColor(tone_color(segment.tone, &theme)),
                            ));
                        }
                    });
            }
        });
    }
}

fn tone_color(tone: Tone, theme: &UiTheme) -> Color {
    match tone {
        Tone::Echo => ECHO_COLOR,
        Tone::Reply => theme.text,
        Tone::Error => ERROR_COLOR,
        Tone::Mark => MARK_COLOR,
    }
}

#[cfg(test)]
mod tests;
