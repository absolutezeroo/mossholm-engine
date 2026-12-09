//! Local debug channel for AI coding agents and scripts (feature `debug_remote`, ADR 0027):
//! the Bevy Remote Protocol (JSON-RPC 2.0 over HTTP POST) on `127.0.0.1` only, with the
//! method table pruned to read-only built-ins plus our `game/*` methods. Never shipped.
//!
//! - `game/status` ([`status`]): what the F3 overlay shows, as JSON.
//! - `game/screenshot` ([`screenshot`]): a PNG of the window, written off the main thread.
//! - `game/camera` ([`camera`]): places the free camera.
//! - `game/key` ([`key`]): presses physical keys for some frames or milliseconds (chords,
//!   movement).
//! - `game/look` ([`look`]): turns the player's orbit camera (the movement heading).
//! - `game/telemetry` ([`telemetry`]): JSONL samples written by a background thread.
//! - `game/toon` ([`toon`]): picks the toon preset and turns the outlines on or off.
//!
//! Handlers run once per frame, after `Last` (bevy_remote's `RemoteLast` schedule), with
//! normal system parameters. The HTTP transport ([`http`]) is ours, on its own thread: nothing
//! blocks the frame. How to use it: skill `debug-running-game`.
//!
//! **Adding a method** (step D4 adds the integrated server's): [`add_method`] after
//! [`plugin`]. A method is reachable only once added this way; the built-ins are filtered
//! by [`READ_ONLY_BUILTINS`] when the plugin is built.
//!
//! Security (INV-20, ADR 0027): loopback only, and since a web page open in the developer's
//! browser can send requests to loopback (blind POSTs, DNS rebinding), the transport refuses
//! any request with an `Origin` header, a `Host` other than `127.0.0.1:<port>` or
//! `localhost:<port>`, no per-session bearer token, or a `Content-Type` other than
//! `application/json`, and bounds the body. Plus a dev-only feature, a non-default port and
//! no mutating built-in.

pub mod camera;
pub mod http;
pub mod key;
pub mod look;
pub mod screenshot;
pub mod status;
pub mod telemetry;
pub mod toon;

use std::path::PathBuf;

use bevy::prelude::*;
use bevy_remote::builtin_methods::{
    BRP_GET_COMPONENTS_METHOD, BRP_GET_RESOURCE_METHOD, BRP_LIST_COMPONENTS_METHOD,
    BRP_LIST_RESOURCES_METHOD, BRP_QUERY_METHOD, BRP_REGISTRY_SCHEMA_METHOD, BRP_SCHEDULE_GRAPH,
    BRP_SCHEDULE_LIST, RPC_DISCOVER_METHOD,
};
use bevy_remote::{
    BrpError, BrpResult, RemoteMethodSystemId, RemoteMethods, RemotePlugin, error_codes,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// The built-in methods kept: they only read. Everything else bevy_remote registers
/// (`world.spawn_entity`, `world.insert_*`, `world.remove_*`, `world.mutate_*`,
/// `world.despawn_entity`, `world.reparent_entities`, `world.trigger_event`,
/// `world.write_message`, the `+watch` streams) is removed. Not a tunable: the security
/// boundary (ADR 0027).
pub const READ_ONLY_BUILTINS: &[&str] = &[
    BRP_GET_COMPONENTS_METHOD,
    BRP_QUERY_METHOD,
    BRP_LIST_COMPONENTS_METHOD,
    BRP_GET_RESOURCE_METHOD,
    BRP_LIST_RESOURCES_METHOD,
    BRP_REGISTRY_SCHEMA_METHOD,
    BRP_SCHEDULE_LIST,
    BRP_SCHEDULE_GRAPH,
    RPC_DISCOVER_METHOD,
];

/// Debug channel tunables (INV-22). Like `DebugSettings`, not loaded from a file yet: the
/// client settings layer (`settings.ron`, step C5 of `docs/specs/0020-configuration.md`) will
/// load it. Insert it before [`plugin`] runs to override it (the transport reads it at
/// `Startup`). The address is not here on purpose: always `127.0.0.1` ([`http::ADDRESS`]).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct RemoteSettings {
    /// HTTP port. Not Bevy's default 15702, so that another Bevy app with BRP on the same
    /// machine (or a tool expecting the default) does not collide with the game.
    pub port: u16,
    /// Where screenshots and telemetry files go; relative paths are against the working
    /// directory (the workspace root with `cargo run`).
    pub capture_dir: PathBuf,
    /// Telemetry sample interval when `game/telemetry` does not give one.
    pub telemetry_interval_ms: u32,
    /// Telemetry lines waiting for the writer thread; beyond, lines are dropped and counted.
    pub telemetry_queue: usize,
    /// Individual frame times kept per telemetry line (`frame_times_ms`); the interval's
    /// mean/min/max still cover every frame. Bounds a line at a long interval.
    pub telemetry_max_frame_times: usize,
    /// Longest `game/key` hold, in frames.
    pub max_key_frames: u32,
    /// Longest `game/key` hold given as `duration_ms`.
    pub max_key_duration_ms: u32,
    /// Keys in one `game/key` request (a chord such as F3+G is two).
    pub max_keys_per_request: usize,
    /// `game/key` requests being played at once.
    pub max_key_batches: usize,
    /// The per-session bearer token is written here at startup (owner-only on Unix). Clients
    /// read it: `-H "Authorization: Bearer $(cat target/debug-remote/token)"`.
    pub token_file: PathBuf,
    /// Largest request body accepted, in bytes.
    pub max_body_bytes: usize,
    /// How long a request waits for the game to answer (normally one frame).
    pub request_timeout_ms: u64,
    /// Socket read/write timeout, so a stalled client cannot hold the listener.
    pub socket_timeout_ms: u64,
}

impl Default for RemoteSettings {
    fn default() -> Self {
        Self {
            port: 15742,
            capture_dir: PathBuf::from("target/debug-captures"),
            telemetry_interval_ms: 250,
            telemetry_queue: 64,
            // Every frame of the default 250 ms interval up to 4000 FPS (or of a 4 s interval
            // at 250 FPS); at most about 8 KiB a line.
            telemetry_max_frame_times: 1_000,
            // 10 s at 60 FPS.
            max_key_frames: 600,
            // One minute: the default `cargo xtask fly-bench` flight.
            max_key_duration_ms: 60_000,
            max_keys_per_request: 4,
            max_key_batches: 8,
            token_file: PathBuf::from("target/debug-remote/token"),
            // Requests are small JSON objects; the largest today is a few hundred bytes.
            max_body_bytes: 64 * 1024,
            request_timeout_ms: 5_000,
            socket_timeout_ms: 2_000,
        }
    }
}

/// The methods and the HTTP transport.
pub fn plugin(app: &mut App) {
    app.add_plugins((methods_plugin, http::plugin));
}

/// The method table without a transport (tests use it alone): bevy_remote's plugin, pruned
/// to [`READ_ONLY_BUILTINS`], then our methods.
pub fn methods_plugin(app: &mut App) {
    app.init_resource::<RemoteSettings>()
        .add_plugins(RemotePlugin::default());
    let pruned = prune(app.world().resource::<RemoteMethods>(), READ_ONLY_BUILTINS);
    app.insert_resource(pruned).add_plugins((
        status::plugin,
        screenshot::plugin,
        camera::plugin,
        key::plugin,
        look::plugin,
        telemetry::plugin,
        toon::plugin,
    ));
}

/// Makes `handler` reachable as `name`. Call it after [`plugin`] (it needs bevy_remote's
/// method table). The handler is a system: its input is the request's `params`, its output
/// the result or a JSON-RPC error. It runs on the main thread once per frame, so it must not
/// block (step D4: a server method forwards to the integrated server through a channel).
pub fn add_method<M>(
    app: &mut App,
    name: &str,
    handler: impl IntoSystem<In<Option<Value>>, BrpResult, M> + 'static,
) {
    let id = app.world_mut().register_system(handler);
    app.world_mut()
        .resource_mut::<RemoteMethods>()
        .insert(name, RemoteMethodSystemId::Instant(id));
}

/// A table with only the `allowed` methods of `methods` (those it has).
pub fn prune(methods: &RemoteMethods, allowed: &[&str]) -> RemoteMethods {
    let mut kept = RemoteMethods::new();
    for &name in allowed {
        if let Some(&id) = methods.get(name) {
            kept.insert(name, id);
        }
    }
    kept
}

/// Reads a method's `params` (absent or `null` = `{}`). Unknown fields are rejected by the
/// parameter types (`deny_unknown_fields`), so a typo is an error, not a silent default.
pub fn parse_params<T: DeserializeOwned>(params: Option<Value>) -> BrpResult<T> {
    let params = match params {
        None | Some(Value::Null) => Value::Object(serde_json::Map::new()),
        Some(value) => value,
    };
    serde_json::from_value(params).map_err(invalid_params)
}

/// JSON-RPC "invalid params" (-32602).
pub fn invalid_params(error: impl ToString) -> BrpError {
    BrpError {
        code: error_codes::INVALID_PARAMS,
        message: error.to_string(),
        data: None,
    }
}

/// A method's result as JSON.
pub fn to_result(value: &impl Serialize) -> BrpResult {
    serde_json::to_value(value).map_err(BrpError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_read_only_builtins_and_game_methods_are_reachable() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, methods_plugin));
        let mut methods = app.world().resource::<RemoteMethods>().methods();
        methods.sort();
        let mut expected: Vec<String> = READ_ONLY_BUILTINS
            .iter()
            .copied()
            .chain([
                status::METHOD,
                screenshot::METHOD,
                camera::METHOD,
                key::METHOD,
                look::METHOD,
                telemetry::METHOD,
                toon::METHOD,
            ])
            .map(str::to_owned)
            .collect();
        expected.sort();
        assert_eq!(methods, expected);
        for mutating in [
            "world.spawn_entity",
            "world.despawn_entity",
            "world.insert_components",
            "world.mutate_resources",
            "world.write_message",
            "world.trigger_event",
            "world.get_components+watch",
        ] {
            assert!(
                app.world()
                    .resource::<RemoteMethods>()
                    .get(mutating)
                    .is_none(),
                "{mutating} must be pruned"
            );
        }
    }

    #[test]
    fn prune_keeps_only_allowed_names_that_exist() {
        let mut world = World::new();
        let id = world.register_system(|In(_): In<Option<Value>>| -> BrpResult { Ok(Value::Null) });
        let mut methods = RemoteMethods::new();
        methods.insert("a", RemoteMethodSystemId::Instant(id));
        methods.insert("b", RemoteMethodSystemId::Instant(id));
        let pruned = prune(&methods, &["b", "missing"]);
        assert_eq!(pruned.methods(), vec!["b".to_owned()]);
    }

    #[test]
    fn added_methods_are_reachable_after_pruning() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, methods_plugin));
        add_method(
            &mut app,
            "server/ping",
            |In(_): In<Option<Value>>| -> BrpResult { Ok(Value::Bool(true)) },
        );
        assert!(
            app.world()
                .resource::<RemoteMethods>()
                .get("server/ping")
                .is_some()
        );
    }

    #[derive(serde::Deserialize, Debug, PartialEq, Default)]
    #[serde(deny_unknown_fields)]
    struct Params {
        #[serde(default)]
        n: u32,
    }

    #[test]
    fn params_absent_or_null_are_empty_and_unknown_fields_are_rejected() {
        assert_eq!(parse_params::<Params>(None).unwrap(), Params { n: 0 });
        assert_eq!(
            parse_params::<Params>(Some(Value::Null)).unwrap(),
            Params { n: 0 }
        );
        assert_eq!(
            parse_params::<Params>(Some(serde_json::json!({"n": 3}))).unwrap(),
            Params { n: 3 }
        );
        let error = parse_params::<Params>(Some(serde_json::json!({"m": 3}))).unwrap_err();
        assert_eq!(error.code, error_codes::INVALID_PARAMS);
        let error = parse_params::<Params>(Some(serde_json::json!({"n": -1}))).unwrap_err();
        assert_eq!(error.code, error_codes::INVALID_PARAMS);
    }
}
