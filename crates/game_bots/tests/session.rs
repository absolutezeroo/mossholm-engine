//! What bots ask for because they join (`session`, step B9), against the real server: each gets
//! the view distance and the far view it asked for, takes every tile of it, and wears the look
//! it declared.

#![expect(
    clippy::unwrap_used,
    reason = "test harness outside #[test] functions: a failure must abort the test"
)]

#[path = "support/server.rs"]
mod support;

use std::time::Duration;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_bots::session::{LookParams, Session, SessionParams};
use game_bots::{BotStats, bot_app, connect, dev_authentication, udp_transport};
use game_net::PlayerAppearance;
use game_server::JoinLimits;
use game_server::appearance::PlayerLooks;
use game_server::far::{FarLimits, TileGenerator, TileStream};
use game_server::streaming::{ChunkStream, Interest, StreamingLimits};
use game_sim::TICK_DURATION;
use game_voxel::{BlockId, SurfaceTile, Top};

const DEADLINE: Duration = Duration::from_secs(60);
/// Fewer than the tiles of the far view asked for: without acknowledgements it would stop here.
const WINDOW: usize = 4;

fn look(hair: &str, color: u8) -> LookParams {
    LookParams {
        shape: "slim".to_owned(),
        layers: [("hair".to_owned(), hair.to_owned())].into(),
        colors: [("hair".to_owned(), color)].into(),
    }
}

/// The hair, and its color, of every player on the server.
fn hairs(server: &mut App) -> Vec<(String, u8)> {
    let world = server.world_mut();
    let mut hairs: Vec<_> = world
        .query::<&PlayerAppearance>()
        .iter(world)
        .map(|PlayerAppearance(look)| {
            let layers = look.layers.as_slice().iter();
            let colors = look.colors.as_slice().iter();
            let layer = layers.clone().find(|l| l.category.as_str() == "hair");
            let color = colors.clone().find(|c| c.channel.as_str() == "hair");
            (
                layer.unwrap().layer.as_str().to_owned(),
                color.unwrap().entry,
            )
        })
        .collect();
    hairs.sort();
    hairs
}

#[test]
fn bots_get_the_views_they_ask_for_and_wear_their_looks() {
    let mut now = Instant::now();
    let (mut server, address) = support::server(now, JoinLimits::default());
    let content = include_str!("../../../content/mossholm_survival/characters/player.ron");
    let ground = Top {
        height: 0,
        block: BlockId(1),
    };
    server
        .insert_resource(StreamingLimits {
            interest: Interest::new(3, 1).unwrap(),
            ..StreamingLimits::default()
        })
        .insert_resource(FarLimits {
            window: WINDOW,
            ..FarLimits::default()
        })
        .insert_resource(TileGenerator::from_fn(move |_| {
            SurfaceTile::from_fn(|_, _| ground)
        }))
        .insert_resource(PlayerLooks(
            game_content::load_skins("player.ron", content).unwrap(),
        ));
    let params = SessionParams {
        view_distance: 2,
        far_view: 16,
        looks: vec![look("hair/long", 2), look("hair/short", 5)],
    };
    let mut bots = [0, 1].map(|index| {
        let mut bot = bot_app();
        bot.world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        bot.insert_resource(Session::new(&params, index));
        connect(
            bot.world_mut(),
            dev_authentication(address, u64::from(index) + 1),
            udp_transport(address),
        )
        .unwrap();
        bot
    });
    let deadline = std::time::Instant::now() + DEADLINE;
    let wanted = [("hair/long".to_owned(), 2), ("hair/short".to_owned(), 5)];
    loop {
        let stats = bots
            .each_ref()
            .map(|bot| bot.world().resource::<BotStats>());
        let far: Vec<u32> = {
            let world = server.world_mut();
            let mut streams = world.query::<&TileStream>();
            streams.iter(world).map(|stream| stream.acked).collect()
        };
        if hairs(&mut server) == wanted
            && far.len() == 2
            && far.iter().all(|&acked| acked as usize > 3 * WINDOW)
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "tiles {far:?}, {stats:?}"
        );
        now += TICK_DURATION;
        for app in bots.iter_mut().chain([&mut server]) {
            app.insert_resource(TimeUpdateStrategy::ManualInstant(now));
            app.update();
        }
    }
    for bot in &bots {
        let stats = bot.world().resource::<BotStats>();
        assert_eq!(stats.tiles_acked, stats.tiles_received, "{stats:?}");
    }
    let world = server.world_mut();
    for (tiles, chunks) in world.query::<(&TileStream, &ChunkStream)>().iter(world) {
        assert_eq!((tiles.radius(), chunks.view_radius()), (16, 2));
        assert_eq!((tiles.excess_acks, tiles.dropped_acks), (0, 0));
    }
}
