//! What is wrong with sounds without being refused, for the content report: words that no language has, a warning that
//! says nothing to who does not hear, and one that stopped warning as another took its place.

use std::collections::BTreeSet;

use super::Sounds;
use crate::lang::Languages;

impl Sounds {
    /// One line for each, `languages` being all that the packs say.
    #[must_use]
    pub fn notes(&self, languages: &Languages) -> Vec<String> {
        let mut notes = Vec::new();
        // One that another replaces is there under both names: each file is told once.
        let own = (self.sounds.iter()).filter(|(name, sound)| **name == sound.name);
        for (name, sound) in own {
            match &sound.says {
                Some(key) => {
                    let without: Vec<&str> = (languages.names())
                        .map(|(code, _)| code)
                        .filter(|code| !languages.has(code, key))
                        .collect();
                    if !without.is_empty() {
                        notes.push(format!(
                            "sound `{name}` says `{key}`, which has no text in {}: the key is shown",
                            without.join(", ")
                        ));
                    }
                }
                None if sound.warns => notes.push(format!(
                    "sound `{name}` warns and `says` nothing: who does not hear it is not told"
                )),
                None => {}
            }
        }
        let mut told: BTreeSet<(&str, &str)> = BTreeSet::new();
        for (old, new) in &self.replaced {
            if !told.insert((&old.name, &new.name)) {
                continue;
            }
            let mut lost = Vec::new();
            if old.warns && !new.warns {
                lost.push("`warns`: no room is kept for it any more".to_owned());
            }
            if let (Some(key), None) = (&old.says, &new.says) {
                lost.push(format!("`says`: `{key}` is no longer written"));
            }
            if !lost.is_empty() {
                notes.push(format!(
                    "sound `{}` takes the place of `{}` without its {}",
                    new.name,
                    old.name,
                    lost.join(", nor its ")
                ));
            }
        }
        notes
    }
}
