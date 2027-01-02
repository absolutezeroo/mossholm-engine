//! Names: entries a file writes by name, read so that one written twice is told, and the one that a person names shortly.

use std::collections::BTreeMap;

use serde::de::{Deserializer, Error as _, MapAccess, Visitor};

/// What names the land every world has, where a file names realms: no file of `world/realms/` is called so.
pub const MAIN_REALM: &str = "main";
/// What names the place where one was before the realm one is in.
pub const WAY_BACK: &str = "back";

/// The one of `all`, full names (`pack:name`), that `name` names: the whole name, or the part after the pack when one
/// alone has it.
pub(crate) fn one_named<'a>(all: impl Iterator<Item = &'a String>, name: &str) -> Option<&'a str> {
    let of =
        |full: &str| full == name || full.split_once(':').is_some_and(|(_, path)| path == name);
    let mut found = all.filter(|full| of(full));
    let one = found.next()?;
    found.next().is_none().then_some(one.as_str())
}

/// Reads entries by name; one written twice is an error, where a map would keep the last.
pub(crate) fn unique_names<'de, D, T>(deserializer: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    struct Named<T>(std::marker::PhantomData<T>);
    impl<'de, T: serde::Deserialize<'de>> Visitor<'de> for Named<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("entries by name")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((name, entry)) = map.next_entry::<String, T>()? {
                if entries.contains_key(&name) {
                    return Err(A::Error::custom(format!("`{name}` is written twice")));
                }
                entries.insert(name, entry);
            }
            Ok(entries)
        }
    }
    deserializer.deserialize_map(Named(std::marker::PhantomData))
}
