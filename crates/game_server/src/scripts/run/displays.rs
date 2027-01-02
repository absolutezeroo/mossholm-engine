//! What scripts ask to show over the game of a player ([`crate::screens::Displays`]): screens of values alone, by the
//! names of their files.

use game_content::screens::ValueKind;
use game_protocol::ScreenValue;
use game_script::Command;

use super::super::screens;
use super::Present;
use crate::screens::Displays;

impl Present<'_, '_> {
    /// Does what `command`, one of the module `displays`, asks.
    pub(super) fn display(&mut self, command: &Command) -> Result<(), String> {
        match command {
            Command::DisplaysShow(show) => {
                let (screen, values) = self.display_named(&show.screen)?;
                let shown = self.displays_of(show.player)?.show(screen, values);
                let many = "the player is shown as many displays as may be";
                shown.then_some(()).ok_or_else(|| many.to_owned())
            }
            Command::DisplaysHide(hide) => {
                let (screen, _) = self.display_named(&hide.screen)?;
                self.displays_of(hide.player)?.hide(screen);
                Ok(())
            }
            Command::DisplaysSetNumber(set) => self
                .set_display((set.player, &set.screen, &set.name), |kind| {
                    screens::number(kind, set.number)
                }),
            Command::DisplaysSetFlag(set) => self
                .set_display((set.player, &set.screen, &set.name), |kind| {
                    screens::flag(kind, set.flag)
                }),
            Command::DisplaysSetText(set) => self
                .set_display((set.player, &set.screen, &set.name), |kind| {
                    screens::text(kind, &set.text)
                }),
            _ => Err("no command of a display".to_owned()),
        }
    }

    /// The number of the screen `name`, which a display may show, and how many values it has.
    fn display_named(&self, name: &str) -> Result<(u16, usize), String> {
        let number = self.screens.defs.number_of(name);
        let found = number.and_then(|number| Some((number, self.screens.defs.get(number)?.1)));
        let (number, definition) = found.ok_or_else(|| format!("no screen {name:?}"))?;
        if !definition.is_display() {
            return Err(format!(
                "the screen {name:?} has more than values, or an item among them: it is opened, not shown over the game"
            ));
        }
        Ok((number, definition.values.len()))
    }

    fn displays_of(&mut self, player: u32) -> Result<&mut Displays, String> {
        let entity = self.entity(player).ok_or("the player left")?;
        let displays = self.displays.get_mut(entity);
        let displays = displays.map_err(|_| "the player has no displays")?;
        Ok(displays.into_inner())
    }

    fn set_display(
        &mut self,
        (player, screen, name): (u32, &str, &str),
        make: impl FnOnce(ValueKind) -> Option<ScreenValue>,
    ) -> Result<(), String> {
        let (number, _) = self.display_named(screen)?;
        let definition = self
            .screens
            .defs
            .get(number)
            .map(|(_, definition)| definition);
        let (at, kind) = (definition.and_then(|definition| definition.value(name)))
            .ok_or_else(|| format!("the screen has no value {name:?}"))?;
        let now = make(kind).ok_or("the value is not of its kind or past its bounds")?;
        let set = self.displays_of(player)?.set(number, at, now);
        set.then_some(())
            .ok_or_else(|| "the player is not shown that display: `displays.show` first".to_owned())
    }
}
