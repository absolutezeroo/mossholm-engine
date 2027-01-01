use super::*;
use crate::content::default_content_dir;

/// What the player was told.
#[derive(Resource, Default)]
struct Heard(Vec<PlayerMessage>);

fn world() -> World {
    let mut world = World::new();
    world.init_resource::<Menus>();
    world.init_resource::<Huds>();
    world.init_resource::<UiTheme>();
    world.init_resource::<Heard>();
    world.add_observer(|tell: On<'_, '_, Tell>, mut heard: ResMut<'_, Heard>| {
        heard.0.push(tell.event().0.clone());
    });
    world
}

/// The title's look is of the engine until the packs are read.
fn pack_of_the_title(world: &World) -> &str {
    &world.resource::<Menus>().0["title"].pack
}

fn shipped() -> Read {
    let read = Read::of(&default_content_dir());
    assert_eq!(read.errors, Vec::<String>::new());
    read
}

#[test]
fn what_holds_takes_the_place_of_what_was() {
    let mut world = world();
    let read = shipped();
    let expected = read.menus.0["title"].pack.clone();
    let displays = read.huds.0.len();
    keep(&mut world, read);
    assert_eq!(pack_of_the_title(&world), expected);
    assert_eq!(world.resource::<Huds>().0.len(), displays);
    assert_eq!(world.resource::<Heard>().0, [PlayerMessage::MenusRead]);
}

/// While one writes, a file is broken now and then: nothing changes, not even what the other files say.
#[test]
fn a_file_that_does_not_hold_changes_nothing() {
    let mut world = world();
    let before = pack_of_the_title(&world).to_owned();
    let mut read = shipped();
    read.errors = vec!["title.ron:3: expected `)`".to_owned(), "another".to_owned()];
    read.huds.0.clear();
    keep(&mut world, read);
    assert_eq!(pack_of_the_title(&world), before);
    let told = [PlayerMessage::MenusNotRead { problems: 2 }];
    assert_eq!(world.resource::<Heard>().0, told);
}

/// The setting is followed at once, and by the files read again; it can be taken back.
#[test]
fn the_theme_is_the_one_of_a_player_who_asks_for_contrast() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<UiTheme>()
        .init_resource::<Menus>()
        .init_resource::<InterfaceSettings>();
    plugin(&mut app);
    app.update();
    assert!(!app.world().resource::<UiTheme>().has_contrast());
    let ask = |app: &mut App, contrast| {
        app.world_mut().resource_mut::<InterfaceSettings>().contrast = contrast;
        app.update();
    };
    ask(&mut app, true);
    assert!(app.world().resource::<UiTheme>().has_contrast());
    let read = shipped();
    let expected = read.theme.clone();
    keep(app.world_mut(), read);
    assert_eq!(
        *app.world().resource::<UiTheme>(),
        expected.for_player(true)
    );
    ask(&mut app, false);
    assert_eq!(*app.world().resource::<UiTheme>(), expected);
}

/// F3+R reads on a task, once however often it is pressed in a frame.
#[test]
fn the_key_reads_the_files_of_the_content_folder() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(ContentDir(default_content_dir()))
        .init_resource::<Menus>();
    plugin(&mut app);
    app.world_mut().write_message(DebugAction::Help);
    app.update();
    assert!(app.world().resource::<Reading>().0.is_none(), "another key");
    app.world_mut().write_message(DebugAction::ReadAgain);
    app.world_mut().write_message(DebugAction::ReadAgain);
    app.update();
    wait(&mut app);
    assert!(app.world().contains_resource::<UiTheme>());
}

/// The one asked last is the one kept: a read that goes on may have missed the last change of a file.
#[test]
fn a_read_asked_again_takes_the_place_of_the_one_that_goes_on() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(ContentDir(default_content_dir()))
        .init_resource::<Menus>();
    plugin(&mut app);
    // One that never ends.
    let endless = IoTaskPool::get().spawn(std::future::pending::<Read>());
    app.world_mut().resource_mut::<Reading>().0 = Some(endless);
    app.world_mut().write_message(DebugAction::ReadAgain);
    app.update();
    wait(&mut app);
    assert!(app.world().contains_resource::<UiTheme>());
}

fn wait(app: &mut App) {
    let start = std::time::Instant::now();
    while app.world().resource::<Reading>().0.is_some() {
        assert!(start.elapsed().as_secs() < 60, "never read");
        std::thread::sleep(std::time::Duration::from_millis(5));
        app.update();
    }
}
