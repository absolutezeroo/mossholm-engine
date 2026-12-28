//! Reads and checks the tabs of a set of packs (`assets/catalogue/<name>.ron`, ADR 0099), every error collected.

use std::collections::{BTreeMap, BTreeSet};

use super::{
    Catalogue, CatalogueTabFile, MAX_CATALOGUE_FILE_BYTES, MAX_CATALOGUE_LINES, MAX_CATALOGUE_TABS,
    Tab,
};
use crate::checks::Checks;
use crate::pack::{PackManifest, pack_set};
use crate::{ContentError, LoadError, file_stem, parse_ron_with};

/// One pack's `assets/catalogue/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct CataloguePack<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// The tabs of `packs`. Whether the items they name are there is known in a world alone
/// ([`Catalogue::shown`]).
pub fn load_catalogue<S: AsRef<str>>(
    packs: &[CataloguePack<'_, S>],
) -> Result<Catalogue, LoadError> {
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let mut errors = Vec::new();
    let mut tabs: BTreeMap<String, Tab> = BTreeMap::new();
    // What goes in a tab of another pack: that tab, the file that says so, its items.
    let mut added: Vec<(String, String, Vec<String>)> = Vec::new();
    let mut hides = Vec::new();
    for pack in packs {
        let needs = pack_set(&manifests, [pack.manifest.id.as_str()]);
        for (file_name, text) in pack.files {
            let file_name = file_name.as_ref();
            let file = format!("{}/assets/catalogue/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let written = match read(&file, text.as_ref()) {
                Ok(written) => written,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            let mut checks = Checks {
                at: file.clone(),
                pack: &pack.manifest.id,
                needs: &needs,
                errors: &mut errors,
                problem,
            };
            let items = lines(&mut checks, "items", &written.items);
            hides.extend(lines(&mut checks, "hides", &written.hides));
            let Some(other) = &written.adds_to else {
                let icon = (written.icon.as_deref()).and_then(|icon| checks.name("icon", icon));
                let name = format!("{}:{stem}", pack.manifest.id);
                let tab = Tab {
                    name: name.clone(),
                    icon,
                    order: written.order,
                    items,
                };
                tabs.insert(name, tab);
                continue;
            };
            if written.icon.is_some() || written.order != 0 {
                checks.refuse("`icon` and `order` are for a tab, not with `adds_to`".to_owned());
            }
            if let Some(other) = checks.name("adds_to", other) {
                added.push((other, file, items));
            }
        }
    }
    for (name, file, mut items) in added {
        if let Some(tab) = tabs.get_mut(&name) {
            tab.items.append(&mut items);
        } else {
            errors.push(problem(
                &file,
                format!("`adds_to`: no loaded pack has the tab `{name}`"),
            ));
        }
    }
    if tabs.len() > MAX_CATALOGUE_TABS {
        let message = format!("{} tabs, at most {MAX_CATALOGUE_TABS}", tabs.len());
        errors.push(problem("assets/catalogue", message));
    }
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    let mut tabs: Vec<Tab> = tabs.into_values().collect();
    // Stable: those of one order stay by name.
    tabs.sort_by_key(|tab| tab.order);
    Ok(Catalogue { tabs, hides })
}

/// The lines of `field`, each with its pack.
fn lines(checks: &mut Checks<'_>, field: &str, written: &[String]) -> Vec<String> {
    checks.count(field, written.len(), 0..=MAX_CATALOGUE_LINES);
    let mut there = BTreeSet::new();
    let mut whole = Vec::with_capacity(written.len());
    for line in written {
        let Some(name) = whole_line(checks, field, line) else {
            continue;
        };
        if there.insert(name.clone()) {
            whole.push(name);
        } else {
            checks.refuse(format!("`{field}`: `{line}` is there twice"));
        }
    }
    whole
}

/// `line` with its pack. A `*` is judged as a letter: what is around it must be of a name.
fn whole_line(checks: &mut Checks<'_>, field: &str, line: &str) -> Option<String> {
    let (pack, name) = line.split_once(':').unwrap_or((checks.pack, line));
    if pack.contains('*') {
        checks.refuse(format!("`{field}`: `{line}`: a `*` goes after the `:`"));
        return None;
    }
    checks.name(field, &format!("{pack}:{}", name.replace('*', "a")))?;
    Some(format!("{pack}:{name}"))
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Catalogue {
        at: at.to_owned(),
        message,
    }
}

fn read(file: &str, text: &str) -> Result<CatalogueTabFile, ContentError> {
    if text.len() > MAX_CATALOGUE_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_CATALOGUE_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    // `implicit_some`: a file writes `icon: "red_block"`, not `Some("red_block")`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}
