//! `assets/screens/<name>.ron`: how a screen looks: [`Element`]s nested in one another.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::component::Place;
use super::effects::{BoxGradient, Breathing, FrameShadow, WordShadow};
use super::motion::{ButtonMotion, ButtonStates, Opening};
use super::place::DisplayPlace;
use super::provenance::Provenance;
use super::responsive::{ResponsiveRule, RoomSize};
use super::style::Style;
use crate::named::unique_names;

/// Contents of a look file.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenLook {
    /// The outermost element of the screen, which holds all the others.
    pub root: Element,
    /// The colour over the world behind the screen, `RRGGBB` or `RRGGBBAA`.
    #[serde(default)]
    pub backdrop: Option<String>,
    /// How every slot of the screen looks, where its element says nothing.
    #[serde(default)]
    pub slot: SlotLook,
    /// A menu's only: the smallest room it stands in whole, in the interface's pixels
    /// ([`super::LEAST_ROOM`] to [`super::USUAL_ROOM`], which is that of a menu saying nothing). In a
    /// smaller window the whole interface is drawn smaller while the menu is there.
    #[serde(default)]
    pub least_room: Option<RoomSize>,
    /// A menu's only: how it opens; it is there at once without.
    #[serde(default)]
    pub appears: Option<Opening>,
    /// Of a menu drawn over the game only: where it would like to be. Without it, it is over the whole window
    /// and its elements say where they are.
    #[serde(default)]
    pub place: Option<DisplayPlace>,
    /// With a `place`: the same said in less, shown instead when there is no room for all.
    #[serde(default)]
    pub short: Option<Element>,
}

/// One element and those inside it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    /// Needed only by what refers to it.
    #[serde(default)]
    pub name: Option<String>,
    /// What it is, with what that kind needs.
    pub kind: ElementKind,
    /// A menu's Button or Text only, so far: the name of a style of `assets/ui/styles.ron` it is drawn
    /// with, `stem` of this pack or `pack:stem`. What the element says itself comes over it.
    #[serde(default)]
    pub style: Option<String>,
    /// What this element alone changes of its `style`, one property at a time, or turns off with `None`:
    /// `(textures: (hover: None), text: (size: 24))`. It has no `base`.
    #[serde(default)]
    pub set: Option<Style>,
    /// Its place, its size and how it lays out its children.
    #[serde(default)]
    pub layout: Layout,
    /// A texture behind the element: `stem` of this pack, or `pack:stem`.
    #[serde(default)]
    pub image: Option<String>,
    /// Nine-slices the element's textures: the border kept unstretched, in texture pixels.
    #[serde(default)]
    pub slice: Option<u16>,
    /// The box painted behind it. Not on a button nor a slot, which have their own.
    #[serde(default)]
    pub frame: Option<Frame>,
    /// Shown only while this flag is true. In a row of a mod's list, a column that is a flag too, and what holds of the row:
    /// `chosen` or `other`, `allowed` or `refused`. Anywhere in the screen, `offers.loading` while the rows of the list
    /// `offers` still come, `offers.empty` once it has none. Of one with a `search`, `offers.searching` while something is
    /// typed, `offers.no_match` once no row has it; of one with `orders`, `offers.reversed`.
    #[serde(default)]
    pub visible_if: Option<String>,
    /// Usable only while this flag is true.
    #[serde(default)]
    pub enabled_if: Option<String>,
    /// A menu's only: what is said of the element beside it, while the pointer rests on it or the keyboard is on it.
    /// Drawn as `menus/tips.ron` says. Nothing a player has to know is there alone.
    #[serde(default)]
    pub tip: Option<Tip>,
    /// A menu's Image or Panel only, that holds nothing, out of its lists and its `Scroll`, four in a menu: its picture and its box
    /// fade and come back, again and again.
    #[serde(default)]
    pub breathes: Option<Breathing>,
    /// Shown when the screen opens (a click may change it).
    #[serde(default = "shown")]
    pub visible: bool,
    /// The elements inside it, drawn over it in this order.
    #[serde(default)]
    pub children: Vec<Element>,
    /// Where it comes from: noted by the loader, never written.
    #[serde(skip)]
    pub from: Provenance,
}

const fn shown() -> bool {
    true
}

/// A box painted behind an element. A colour is `RRGGBB` or `RRGGBBAA`, or one of the theme's
/// by its name: `text`, `notice_text`, `faint_text`, `backdrop`, `button_hovered`, `focus`,
/// `button_border`, `console_background`.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Frame {
    /// What fills it; nothing without.
    pub background: Option<String>,
    /// The colour of its border; no border without.
    pub border: Option<String>,
    /// How wide the border is; the theme's buttons' without.
    pub border_width: Option<u16>,
    /// How round its corners are; the theme's buttons' without.
    pub radius: Option<u16>,
    /// Colours that pass one into the next, over `background`.
    pub gradient: Option<BoxGradient>,
    /// Its shadow, on what is behind it.
    pub shadow: Option<FrameShadow>,
}

/// What an element's `tip` says.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Tip {
    /// A key of the language files.
    Text(String),
    /// A value of the item of the `List`, the `Template` or the choice the element is in, as in a Text; no tip while
    /// it has nothing to say.
    Value(String),
}

/// The closed catalogue: a new element is added when a real screen needs it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ElementKind {
    /// Holds its children, nothing else.
    Panel,
    /// A column that scrolls when its children do not fit. One in a menu, which the game fills again as what it shows
    /// changes; its `width` is the least width of the column. In a mod's screen, as many as it likes, none in another, each
    /// with a `height` or `grow: true`.
    Scroll,
    /// A one-line text field the game reads, as the kit draws it. Its `width` is
    /// the field's, its `padding` the room inside (the theme's without). In a mod's screen, the search of a list; there a
    /// `frame` or an `image` takes the place of the box the kit draws.
    TextField {
        /// The name of the field, among those the menu has; in a mod's screen, `<list>.search`, of a list with a `search`.
        of: String,
        /// How high its letters are; the theme's buttons' without.
        #[serde(default)]
        size: Option<u16>,
        /// A key of the language files: what is shown there while the field is empty.
        #[serde(default)]
        hint: Option<String>,
    },
    /// An on or off switch of the kit. A menu's only.
    Switch {
        /// The name of what it switches, among those the menu or the item of its `List` has.
        of: String,
    },
    /// One choice among a few, with an arrow on each side, as the kit draws it. In a mod's screen, the order of a list.
    Cycler {
        /// The name of what it chooses, among those the menu has; in a mod's screen, `<list>.order`, of a list with `orders`.
        of: String,
    },
    /// The same choice as a `Cycler` of this name, in a list that opens; in a mod's screen, the input of this name. Its
    /// children say how it is drawn: a Button that does `open`, with the Text of the value `choice`, and a `Popup`.
    /// Without any, it is drawn as `menus/choices.ron` says.
    Dropdown {
        /// The name of what it chooses, among the cyclers of the menu or the inputs of the screen; `<list>.order` too, there.
        of: String,
    },
    /// What a `Dropdown` opens over the menu, or `Actions`. Of a `Dropdown`: its children, once for each choice, in a column that scrolls. A Button that does
    /// `choose`, the Text of the value `choice`, and the conditions `chosen` and `other` say what each is. In a mod's screen
    /// one may be refused: the conditions `allowed` and `refused`, and the Text of the value `why`. At least as
    /// wide as the Dropdown; its `height` is the most it takes.
    Popup,
    /// The same choice as a `Cycler` of this name, all in sight; in a mod's screen, the input of this name. Its children,
    /// once for each choice, as in a `Popup`; without any, it is drawn as `menus/choices.ron` says.
    Radio {
        /// The name of what it chooses, among the cyclers of the menu or the inputs of the screen; `<list>.order` too, there.
        of: String,
    },
    /// What may be done with the item it is in, in a list that opens: a world of `worlds`, so far. Its children: a Button that does
    /// `open`, and a `Popup` that holds, once, any element that the item may have, its actions first of all. A right click on
    /// the item and the Menu key open it too.
    Actions,
    /// Its children, once for each item the game lists under the name `of`. In a mod's screen, once for each row of one of its
    /// `lists`, in a `Scroll`, one under the other without a `direction`: only the rows near what is in sight are then built,
    /// however many there are. With `direction: Row` they are side by side, on as many lines as it takes, and all of them are
    /// built, as they are in a list with a `height` or `grow`: that is for some tens of them.
    List {
        /// The name of what is listed, among those the menu has, or of one of the `lists` of the screen.
        of: String,
    },
    /// Exactly one of a fixed text and a value (a text or a number).
    Text {
        /// A key of the language files (ADR 0073).
        #[serde(default)]
        text: Option<String>,
        /// The name of one of the screen's values, a number or a text, shown as it changes. In a
        /// menu, a text the game gives the menu, or the item of the `List` it is in. In a row of a mod's list, a column too,
        /// `ware.name` for the name of the item in the column `ware`, and `why`, the reason it is refused. In a display over
        /// the game, a gauge: `life` for what the player has of it, `life max` for the highest it may have now.
        #[serde(default)]
        value: Option<String>,
        /// With a `text`: what stands for its `{0}`, `{1}`..., 8 at most, by the names that `value` takes. In a mod's screen
        /// and in a display, a number or a text; in a row of a list, an item too, for `<item:{0}>` and `<name:{0}>`. So
        /// the sentence is one, counted and turned as each language wants.
        #[serde(default)]
        with: Vec<String>,
        /// Its height in look pixels.
        #[serde(default)]
        size: Option<u16>,
        /// `RRGGBB` or `RRGGBBAA`, or a colour of the player's theme by its name: `text`,
        /// `notice_text` or `faint_text`. The same in the elements below that show words. In a menu, a
        /// Text may name a colour of `assets/ui/styles.ron` too: `$name`, or `$pack:name`.
        #[serde(default)]
        color: Option<String>,
        /// The shadow under the words.
        #[serde(default)]
        shadow: Option<WordShadow>,
    },
    /// A texture, the whole of it or the part a number reveals.
    Image {
        /// `stem` of this pack, or `pack:stem`.
        texture: String,
        /// Shows only a part of it, as far as a number goes; the image then needs a width and a
        /// height in pixels.
        #[serde(default)]
        fill: Option<Fill>,
        /// How it takes the shape of its element. Not with a `fill` nor a `slice`.
        #[serde(default)]
        fit: ImageFit,
        /// With `fit: Cover`, the point kept in sight; its middle without.
        #[serde(default)]
        focus: Option<Focus>,
        /// Its colours are multiplied by this one, its opacity too: `RRGGBB`, `RRGGBBAA`, or one of the theme's by its name.
        #[serde(default)]
        tint: Option<String>,
    },
    /// The picture of the item of the `List` it is in, where the game gives its items one; in a row of a mod's list, that of
    /// the item in one of its columns. It needs a width and a height.
    Icon {
        /// In a row of a mod's list, and there only: the column whose item it shows, one of the kind `Item`.
        #[serde(default)]
        of: Option<String>,
        /// Over the last of its item's time, this many seconds, it comes and goes; steady without. Not in a mod's screen.
        #[serde(default)]
        blinks_s: Option<u16>,
    },
    /// The picture the game keeps of the item of the `List` it is in, such as what a world looked like
    /// when it was last left. In a menu only, where the game says its items have one; it needs a width and a
    /// height, and takes no `slice`.
    Preview {
        /// Textures of this pack (`stem`) or of one it depends on (`pack:stem`), 1 to 8: what is shown until the
        /// picture is there, and of an item without one. Each item always has the same of them.
        fallback: Vec<String>,
        /// How the picture, or what stands for it, takes the shape of its element: `Cover` without.
        #[serde(default = "covering")]
        fit: ImageFit,
        /// With `fit: Cover`, the point kept in sight; its middle without.
        #[serde(default)]
        focus: Option<Focus>,
    },
    /// What a player clicks; `on_click` says what it does.
    Button {
        on_click: Vec<Click>,
        #[serde(default)]
        textures: Option<ButtonTextures>,
        /// In a menu only: what its states change of what is inside it.
        #[serde(default)]
        states: Option<ButtonStates>,
        /// In a menu only: how long it takes to pass to each of its states.
        #[serde(default)]
        motion: Option<ButtonMotion>,
    },
    /// One slot of a group, placed alone.
    Slot {
        group: String,
        index: u16,
        #[serde(default)]
        slot: Option<SlotLook>,
    },
    /// The game's name (a menu's, as the three below).
    GameName {
        #[serde(default)]
        size: Option<u16>,
        #[serde(default)]
        color: Option<String>,
    },
    /// Why the last session ended, when there is something to say.
    Notice {
        #[serde(default)]
        size: Option<u16>,
        #[serde(default)]
        color: Option<String>,
    },
    /// The version of the program.
    Version {
        #[serde(default)]
        size: Option<u16>,
        #[serde(default)]
        color: Option<String>,
    },
    /// What the menu has to report as it goes: what a loading waits for, a countdown, where a
    /// world opened to the LAN is reached.
    Status {
        #[serde(default)]
        size: Option<u16>,
        #[serde(default)]
        color: Option<String>,
    },
    /// A bar filled as far as what the menu waits for has come, not drawn while there is
    /// nothing to measure; in a display over the game, as far as a gauge is. In those two only; its
    /// `layout` gives its width and its height.
    Progress {
        /// The gauge it shows. In a display over the game only, where it is needed.
        #[serde(default)]
        value: Option<String>,
        /// The filled part, written as a `color`; `text` without.
        #[serde(default)]
        color: Option<String>,
        /// The rest of it; `faint_text` without.
        #[serde(default)]
        back: Option<String>,
    },
    /// `count` slots of a group from `first` (all the rest without it), in `columns`.
    SlotGrid {
        group: String,
        columns: u16,
        #[serde(default)]
        first: u16,
        #[serde(default)]
        count: Option<u16>,
        #[serde(default)]
        slot: Option<SlotLook>,
    },
    /// What the screen's grid makes of what lies in it, drawn as a slot (ADR 0092), empty while it makes
    /// nothing. A click makes it once, dragging it to a slot puts it there, and a click with Shift held
    /// makes as many as can be. In a screen with a group `from: Grid` only.
    Made {
        #[serde(default)]
        slot: Option<SlotLook>,
    },
    /// The player's own character, as its look has it: its body, its colours and the parts it wears, standing. What
    /// it holds is not drawn. The player turns it by dragging it. In a mod's screen only; it needs a width and a
    /// height, and is drawn as large as they let it.
    Figure {
        /// The way it is turned when the screen opens, in degrees, -180 to 180: 0 faces the player, more turns it
        /// to the right.
        #[serde(default)]
        turn: i16,
    },
    /// The recipes that the screen's grid makes (ADR 0092), each shown as a slot holding what it gives, those
    /// the player has the ingredients of first. The wheel goes through them. A click lays one in the
    /// grid out of what the player holds, once more if it lies there already, and as many times as can be
    /// with Shift held; while the pointer is on one, the empty slots of the grid show how it is laid. One in a
    /// screen, with a group `from: Grid`.
    Recipes {
        /// How many there are in a row.
        columns: u16,
        /// How many rows show at a time.
        rows: u16,
        #[serde(default)]
        slot: Option<SlotLook>,
        /// The colour laid over what the player lacks something for, and over what is not laid yet in the
        /// grid, `RRGGBBAA`: see-through, or nothing shows under it.
        #[serde(default)]
        veil: Option<String>,
        /// The colour of the bar beside them, which says which rows show when not all of them do.
        #[serde(default)]
        bar: Option<String>,
    },
    /// Where the player types part of a name, for `Recipes` to show those alone. Its `layout` gives its width
    /// and its height. With a `Recipes` only, once.
    RecipeSearch {
        /// How high its letters are.
        #[serde(default)]
        size: Option<u16>,
        /// A key of the language files (ADR 0073), shown while nothing is typed.
        #[serde(default)]
        hint: Option<String>,
        /// Written as a `Text`'s `color`; `text` without.
        #[serde(default)]
        color: Option<String>,
        /// What fills it, written the same way; the theme's fields' without.
        #[serde(default)]
        background: Option<String>,
    },
    /// The groups of the recipes (`group` in their files), each as a slot holding the first thing it gives, after
    /// one for all of them; the one shown has the slot's `picked` border. Those that nothing is in are not drawn.
    /// The name of one is the text `pack.recipe_group.group` of the language files, of the pack of its first
    /// recipe. With a `Recipes` only, once.
    RecipeTabs {
        /// How many there are in a row.
        columns: u16,
        /// How many rows at most: the groups past the last place are among all the recipes alone.
        #[serde(default = "one_row")]
        rows: u16,
        #[serde(default)]
        slot: Option<SlotLook>,
    },
    /// The items a player may take as many of as they like (ADR 0099), of the tab shown or found by what is typed in
    /// a `CatalogueSearch`, each as a slot. The wheel goes through them. A click takes one, one with Shift held a full
    /// stack, dragging one to a slot puts a full stack there, and the keys of the hotbar put one in its slots; with a
    /// stack picked up, a click makes it go for good. For the players of a mode with `catalogue: true`: the server
    /// refuses the others. Once in a screen.
    Catalogue {
        /// How many there are in a row.
        columns: u16,
        /// How many rows show at a time.
        rows: u16,
        #[serde(default)]
        slot: Option<SlotLook>,
        /// The colour of the bar beside them, which says which rows show when not all of them do.
        #[serde(default)]
        bar: Option<String>,
    },
    /// Where the player types part of a name, for the `Catalogue` to show the items of every tab that have it. Its
    /// `layout` gives its width and its height. With a `Catalogue` only, once.
    CatalogueSearch {
        /// How high its letters are.
        #[serde(default)]
        size: Option<u16>,
        /// A key of the language files (ADR 0073), shown while nothing is typed.
        #[serde(default)]
        hint: Option<String>,
        /// Written as a `Text`'s `color`; `text` without.
        #[serde(default)]
        color: Option<String>,
        /// What fills it, written the same way; the theme's fields' without.
        #[serde(default)]
        background: Option<String>,
    },
    /// The tabs of the catalogue (`assets/catalogue/`), each as a slot holding its icon; the one shown has the slot's
    /// `picked` border. Where there are more than places, the wheel goes through them. With a `Catalogue` only, once.
    CatalogueTabs {
        /// How many there are in a row.
        columns: u16,
        /// How many rows show at a time.
        #[serde(default = "one_row")]
        rows: u16,
        #[serde(default)]
        slot: Option<SlotLook>,
    },
    /// A slot where the stack picked up goes for good; a click with Shift held makes all that the player holds go. As
    /// `Catalogue`, for the players of a mode that has it. Once in a screen.
    Discard {
        #[serde(default)]
        slot: Option<SlotLook>,
    },
    /// The strip of a menu's pages, `of` the name the menu gives it. In a menu only.
    Tabs { of: String },
    /// What edits a setting in a row of the options, `of` the name the menu gives it: a switch,
    /// a slider, a list to go through or a text field, as the setting is. In a menu only.
    Setting { of: String },
    /// How the engine shows each of its things of this kind: its one child is built for each,
    /// where the engine places them (in the `Scroll` it stands in, in a menu with one). In a
    /// menu only.
    Template { of: String },
    /// The elements of a file of `assets/ui/components/`, in the place of this one. In a menu, or in another
    /// component. The element says nothing else but its `visible_if`.
    Component {
        /// The name of the file: `stem` of this pack, or `pack:stem`.
        of: String,
        /// The key of the language files of each of its texts.
        #[serde(default, deserialize_with = "unique_names")]
        texts: BTreeMap<String, String>,
        /// What each of its actions is, as in a `Do`.
        #[serde(default, deserialize_with = "unique_names")]
        actions: BTreeMap<String, String>,
        /// Its textures. One left out is the component's own choice, `None` turns it off.
        #[serde(default, deserialize_with = "unique_names")]
        images: BTreeMap<String, Option<String>>,
        /// Its styles, left out or turned off in the same way.
        #[serde(default, deserialize_with = "unique_names")]
        styles: BTreeMap<String, Option<String>>,
        /// The elements that go in each of its parts, written as anywhere in this file.
        #[serde(default, deserialize_with = "unique_names")]
        parts: BTreeMap<String, Vec<Element>>,
        /// What it says of where it stands, over what the component says.
        #[serde(default)]
        place: Place,
    },
    /// Where a component puts the elements it is given under the name `of`. In a file of
    /// `assets/ui/components/` only. The element says nothing else.
    Part { of: String },
}

/// The most textures that stand for the picture of an item.
pub const MAX_PREVIEW_FALLBACKS: usize = 8;

fn covering() -> ImageFit {
    ImageFit::Cover
}

fn one_row() -> u16 {
    1
}

/// How a slot and what it holds look. Each field left out is the screen's (`ScreenLook::slot`),
/// then the client's own. Lengths are in the look's pixels, colours `RRGGBB` or `RRGGBBAA`.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SlotLook {
    /// The side of a slot that sets no size.
    pub side: Option<u16>,
    /// A texture behind the slot: `stem` of this pack, or `pack:stem`.
    pub image: Option<String>,
    /// The colour that fills the slot.
    pub background: Option<String>,
    /// The colour of the slot's border.
    pub border: Option<String>,
    /// How wide the border is.
    pub border_width: Option<u16>,
    /// The border of the slot whose stack is picked up.
    pub picked: Option<String>,
    /// The colour over the slot under the pointer, empty or not, in a screen: over the item's picture and under its count,
    /// inside the border. `RRGGBBAA` lets the item be seen; all transparent (`00000000`), or left out everywhere, there is
    /// none.
    pub hover: Option<String>,
    /// How far inside the slot the item's picture stays.
    pub item_inset: Option<u16>,
    /// The height of the count (and of the name of an item without a picture).
    pub count_size: Option<u16>,
    /// The colour of the count.
    pub count_color: Option<String>,
    /// Where the count is, from the slot's top left corner.
    pub count_at: Option<Offset>,
    /// How many characters of its name an item without a picture shows.
    pub name_chars: Option<u16>,
    /// The bar of what is left of a worn tool.
    pub wear_color: Option<String>,
    /// How thick the bar is.
    pub wear_height: Option<u16>,
    /// The side of the slot the bar runs along.
    pub wear_edge: Option<Direction>,
    /// The veil over an item that its player must wait to use again, which goes away with the time left. All
    /// transparent (`00000000`), there is none.
    pub cooldown_color: Option<String>,
    /// The side of the slot the veil goes down to.
    pub cooldown_edge: Option<Direction>,
    /// The veil over what a grid would make (`Made`) when what lies in it does not let it be made: the tooltip says
    /// why. All transparent (`00000000`), there is none.
    pub refused_color: Option<String>,
    /// The height of the item's name, shown while the pointer is on the slot.
    pub tip_size: Option<u16>,
    /// The colour of that name.
    pub tip_color: Option<String>,
    /// The colour behind that name.
    pub tip_background: Option<String>,
    /// Where that name is, from the slot's top left corner; above the slot without it.
    pub tip_at: Option<Offset>,
    /// Whether it follows the pointer instead, `tip_at` then counted from the pointer.
    pub tip_follows: Option<bool>,
    /// How long the pointer stays on a slot before it shows, in milliseconds.
    pub tip_delay: Option<u16>,
    /// The room around what it shows.
    pub tip_padding: Option<u16>,
    /// The widest it is: a longer line goes on under itself. 160 when left out.
    pub tip_width: Option<u16>,
    /// The lines the game writes by itself of an item, in this order, under the words of its file and over those of
    /// mods: `[Uses, Mends, Cooldown]` when left out, none for an empty list.
    pub tip_facts: Option<Vec<TipFact>>,
    /// The colour of every line under the name.
    pub tip_line_color: Option<String>,
    /// The colour of a mod's bar, and of what is behind it.
    pub tip_bar_color: Option<String>,
    pub tip_bar_back: Option<String>,
    /// How long and how thick that bar is.
    pub tip_bar_width: Option<u16>,
    pub tip_bar_height: Option<u16>,
}

impl SlotLook {
    /// This look, `base`'s where it says nothing.
    #[must_use]
    pub fn over(&self, base: &Self) -> Self {
        let text =
            |own: &Option<String>, base: &Option<String>| own.clone().or_else(|| base.clone());
        Self {
            side: self.side.or(base.side),
            image: text(&self.image, &base.image),
            background: text(&self.background, &base.background),
            border: text(&self.border, &base.border),
            border_width: self.border_width.or(base.border_width),
            picked: text(&self.picked, &base.picked),
            hover: text(&self.hover, &base.hover),
            item_inset: self.item_inset.or(base.item_inset),
            count_size: self.count_size.or(base.count_size),
            count_color: text(&self.count_color, &base.count_color),
            count_at: self.count_at.or(base.count_at),
            name_chars: self.name_chars.or(base.name_chars),
            wear_color: text(&self.wear_color, &base.wear_color),
            wear_height: self.wear_height.or(base.wear_height),
            wear_edge: self.wear_edge.or(base.wear_edge),
            cooldown_color: text(&self.cooldown_color, &base.cooldown_color),
            cooldown_edge: self.cooldown_edge.or(base.cooldown_edge),
            refused_color: text(&self.refused_color, &base.refused_color),
            tip_size: self.tip_size.or(base.tip_size),
            tip_color: text(&self.tip_color, &base.tip_color),
            tip_background: text(&self.tip_background, &base.tip_background),
            tip_at: self.tip_at.or(base.tip_at),
            tip_follows: self.tip_follows.or(base.tip_follows),
            tip_width: self.tip_width.or(base.tip_width),
            tip_facts: self.tip_facts.clone().or_else(|| base.tip_facts.clone()),
            tip_delay: self.tip_delay.or(base.tip_delay),
            tip_padding: self.tip_padding.or(base.tip_padding),
            tip_line_color: text(&self.tip_line_color, &base.tip_line_color),
            tip_bar_color: text(&self.tip_bar_color, &base.tip_bar_color),
            tip_bar_back: text(&self.tip_bar_back, &base.tip_bar_back),
            tip_bar_width: self.tip_bar_width.or(base.tip_bar_width),
            tip_bar_height: self.tip_bar_height.or(base.tip_bar_height),
        }
    }
}

/// How a texture takes the shape of its element.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
pub enum ImageFit {
    /// Drawn whole, stretched to that shape.
    #[default]
    Stretch,
    /// Never stretched: it covers the element, and what goes past is cut.
    Cover,
}

/// A point of a texture, in percent of it: `(x: 50, y: 50)` is its middle.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Focus {
    /// From its left, 0 to 100.
    pub x: u8,
    /// From its top, 0 to 100.
    pub y: u8,
}

impl Default for Focus {
    fn default() -> Self {
        Self { x: 50, y: 50 }
    }
}

/// Reveals an image from one side, as far as a number is between its bounds.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fill {
    /// The name of one of the screen's values, a number: at its `min` nothing shows, at its `max`
    /// all of it.
    pub value: String,
    /// The way the image is revealed as the number grows.
    pub toward: Direction,
}

/// A line the game writes of an item under the pointer, where there is something to say.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
pub enum TipFact {
    /// What it is improved by, one line each.
    Improvements,
    /// How many of its uses are left.
    Uses,
    /// What mends it, and by how much.
    Mends,
    /// How long its player waits before they use it again.
    Cooldown,
}

impl TipFact {
    /// Those of a look that says nothing of them.
    pub const ALL: [Self; 4] = [Self::Improvements, Self::Uses, Self::Mends, Self::Cooldown];
}

/// Whether `code` is a colour: `RRGGBB` or `RRGGBBAA`.
pub(crate) fn is_color(code: &str) -> bool {
    matches!(code.len(), 6 | 8) && code.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// What a click does: tell the server, or change the screen without it.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
pub enum Click {
    Action(String),
    Show(String),
    Hide(String),
    Toggle(String),
    /// Something the engine does: in a menu, one of its actions; in a row of a mod's list, `choose`, which gives the row
    /// to the input that is one of that list. Elsewhere in the screen, `<list>.clear` empties the search of a list and
    /// `<list>.reverse` turns its order round.
    Do(String),
}

/// A button's texture in each of its states; the others fall back to `normal`.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ButtonTextures {
    pub normal: String,
    #[serde(default)]
    pub hover: Option<String>,
    #[serde(default)]
    pub pressed: Option<String>,
    #[serde(default)]
    pub disabled: Option<String>,
}

/// Where an element is and how it lays out its children. Lengths are in the look's pixels.
#[derive(Clone, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Layout {
    /// Placed here from its parent's top left corner; without it, in its parent's flow.
    pub at: Option<Offset>,
    /// How wide it is, `Px(90)` or `Percent(50)` of its parent; without it, as wide as what it
    /// holds.
    pub width: Option<Length>,
    /// How high it is, written as `width`; without it, as high as what it holds.
    pub height: Option<Length>,
    /// The direction its children flow in (a row without it).
    pub direction: Option<Flow>,
    /// The space between two children.
    pub gap: u16,
    /// The space kept free inside its four sides.
    pub padding: u16,
    /// Its children are in its middle, both ways; without it, they start from its top left corner.
    pub center: bool,
    /// The corner `at` is measured from, inward.
    pub from: Corner,
    /// Room kept around it.
    pub margin: Margin,
    /// The widest it may be, written as `width`.
    pub max_width: Option<Length>,
    /// It takes the room its siblings leave, and gives it back when there is less.
    pub grow: bool,
    /// Its children are at its far end: the bottom in a column, the right in a row.
    pub end: bool,
    /// What does not fit in it is cut, and it gives back the room its parent has not.
    pub clip: bool,
    /// What changes with the room its parent leaves inside its padding, or in a mod's screen with the window: every rule
    /// that holds applies, in this order, the last one kept where two say the same. Not over the game.
    pub responsive: Vec<ResponsiveRule>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
pub enum Corner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Margin {
    /// Above it.
    pub top: u16,
    /// To its right.
    pub right: u16,
    /// Below it.
    pub bottom: u16,
    /// To its left.
    pub left: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
pub enum Flow {
    Row,
    Column,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offset {
    /// To the right.
    pub x: i16,
    /// Downwards.
    pub y: i16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
pub enum Length {
    Px(u16),
    Percent(u8),
}
