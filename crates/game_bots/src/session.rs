//! What a bot asks for because it joins, as the real client does and whatever its behaviour:
//! its view distance and its far view once connected, its look once its player exists
//! (`session` in `bots.ron`). By default nothing: the server's own view distance, no far view,
//! no declared look, which costs less than a player.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_content::config::Template;
use game_content::skins::Look;
use game_net::{IntentChannel, LocalInputMarker};
use game_protocol::{Appearance, ClientIntent, FAR_VIEW_MAX, VIEW_DISTANCE_MAX, VIEW_DISTANCE_MIN};
use lightyear::prelude::{Connected, MessageSender};
use serde::{Deserialize, Serialize};

use crate::behaviour::{Check, Params};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SessionParams {
    /// Chunks; 0: not asked.
    pub view_distance: u8,
    /// Chunks; 0: not asked.
    pub far_view: u8,
    /// Bot `i` declares the look `i % looks.len()`.
    pub looks: Vec<LookParams>,
}

/// A look by the names of the server's content, which the server resolves.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LookParams {
    pub shape: String,
    #[serde(default)]
    pub layers: BTreeMap<String, String>,
    #[serde(default)]
    pub colors: BTreeMap<String, u8>,
    /// Not written when there are none: a scenario without any keeps its key.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub parts: BTreeSet<String>,
}

impl LookParams {
    /// `None` when it does not fit the protocol.
    fn appearance(&self) -> Option<Appearance> {
        game_sim::appearance_of(&Look {
            shape: self.shape.clone(),
            layers: self.layers.clone(),
            colors: self.colors.clone(),
            parts: self.parts.clone(),
        })
    }
}

impl Params for SessionParams {
    fn check(&self, check: &mut Check<'_>) {
        if self.view_distance != 0 {
            check.range(
                "view_distance",
                self.view_distance,
                VIEW_DISTANCE_MIN..=VIEW_DISTANCE_MAX,
            );
        }
        check.range("far_view", self.far_view, 0..=FAR_VIEW_MAX);
        if self.looks.iter().any(|look| look.appearance().is_none()) {
            check.refuse(
                "looks",
                "names of 1 to 32 bytes of [a-z0-9_/:], within the protocol's number of \
                 layers, colors and parts",
            );
        }
    }

    fn describe(&self, template: Template) -> Template {
        template
            .field(
                "view_distance",
                &format!(
                    "Chunks each bot asks for around it. Range: {VIEW_DISTANCE_MIN} to \
                     {VIEW_DISTANCE_MAX}, or 0: it does\nnot ask, and gets the server's default."
                ),
                &self.view_distance,
            )
            .field(
                "far_view",
                &format!(
                    "Chunks of far view each bot asks for. Range: 0 (none) to {FAR_VIEW_MAX}."
                ),
                &self.far_view,
            )
            .field(
                "looks",
                "The looks the bots declare, one each, in turn. Empty: they keep the default. Ex.\n\
                 [(shape: \"slim\", layers: {\"hair\": \"hair/long\"}, colors: {\"hair\": 2})].",
                &self.looks,
            )
    }
}

/// What one bot asks for, made ready before the run.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    /// Once connected, even before its player exists.
    pub on_connection: Vec<ClientIntent>,
    /// Once its player exists: the server keeps the look with the player.
    pub in_game: Option<ClientIntent>,
}

impl Session {
    /// Bot `index`'s.
    pub fn new(params: &SessionParams, index: u32) -> Self {
        let mut on_connection = Vec::new();
        if params.view_distance > 0 {
            let chunks = params.view_distance;
            on_connection.push(ClientIntent::SetViewDistance { chunks });
        }
        if params.far_view > 0 {
            let chunks = params.far_view;
            on_connection.push(ClientIntent::SetFarView { chunks });
        }
        let turn = (index as usize).checked_rem(params.looks.len());
        Self {
            on_connection,
            in_game: turn
                .and_then(|turn| params.looks.get(turn)?.appearance())
                .map(ClientIntent::SetAppearance),
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<Session>()
        .add_systems(Update, (ask_once_connected, declare_once_in_game));
}

fn ask_once_connected(
    session: Res<'_, Session>,
    mut clients: Query<'_, '_, &mut MessageSender<ClientIntent>, Added<Connected>>,
) {
    for mut sender in &mut clients {
        for intent in &session.on_connection {
            sender.send::<IntentChannel>(intent.clone());
        }
    }
}

fn declare_once_in_game(
    session: Res<'_, Session>,
    appeared: Query<'_, '_, (), Added<LocalInputMarker>>,
    mut clients: Query<'_, '_, &mut MessageSender<ClientIntent>, With<Connected>>,
) {
    if appeared.is_empty() {
        return;
    }
    for mut sender in &mut clients {
        if let Some(look) = &session.in_game {
            sender.send::<IntentChannel>(look.clone());
        }
    }
}
