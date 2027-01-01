//! What the files with which a pack changes things of others share, be it creatures or their looks: the order they are
//! made in, and which two may not both hold. What a file says is given as its [`Parts`], whatever it is about.

use std::collections::{BTreeMap, BTreeSet};

/// What each pack needs, itself among them ([`pack_set`](crate::pack::pack_set)).
pub(crate) type Needs<'a> = BTreeMap<&'a str, BTreeSet<String>>;

/// Each thing that a change says, and how, as text: enough to tell whether two say the same. `None` is taken away. A thing
/// in a field is `field.name`.
pub(crate) type Parts = BTreeMap<String, Option<String>>;

/// A file of changes.
pub(crate) struct FileParts<'c> {
    pub file: &'c str,
    pub pack: &'c str,
    pub parts: Parts,
}

/// Two files that may not both hold.
pub(crate) struct Clash {
    /// Their places among those there are, the later first.
    pub files: [usize; 2],
    /// The later one, and what is wrong with it: the message names the other.
    pub at: String,
    pub message: String,
}

/// The pack that `name` is of.
pub(crate) fn pack_of(name: &str) -> &str {
    name.split(':').next().unwrap_or_default()
}

/// Whether the pack `one` depends on `other`, which it is not.
pub(crate) fn depends(one: &str, other: &str, needs: &Needs<'_>) -> bool {
    one != other && (needs.get(one)).is_some_and(|needs| needs.contains(other))
}

/// The place of what `pack` changes among what others change, whatever order they are loaded in: a pack needs all that
/// those it depends on need, and them, so that it needs more than each.
pub(crate) fn place(pack: &str, needs: &Needs<'_>) -> (usize, String) {
    let count = needs.get(pack).map_or(0, BTreeSet::len);
    (count, pack.to_owned())
}

/// Two files that say one thing of one creature otherwise, neither of a pack that depends on the other's: which holds
/// would be a matter of order, and nobody would be told. `of`: the places in `all` of those that change each creature, in the
/// order they are made.
pub(crate) fn clashes(
    all: &[FileParts<'_>],
    of: &BTreeMap<String, Vec<usize>>,
    needs: &Needs<'_>,
) -> Vec<Clash> {
    let mut found = Vec::new();
    // What two files say otherwise does not hang on the creature: once for each two is enough.
    let mut held = BTreeSet::new();
    for (creature, places) in of {
        for (nth, &later) in places.iter().enumerate() {
            for &first in places.iter().take(nth) {
                if !held.insert((first, later)) {
                    continue;
                }
                let (Some(one), Some(other)) = (all.get(later), all.get(first)) else {
                    continue;
                };
                if depends(one.pack, other.pack, needs) {
                    continue;
                }
                if let Some(part) = clash(&one.parts, &other.parts) {
                    let message = format!(
                        "`{part}` of `{creature}` is changed by {} too, otherwise: one must leave it, or its pack depend on the other's",
                        other.file
                    );
                    found.push(Clash {
                        files: [later, first],
                        at: one.file.to_owned(),
                        message,
                    });
                }
            }
        }
    }
    found
}

/// What two files both say, and not alike: a part that each says otherwise, or that one takes away whole while the other
/// says something in it that the first does not say as well.
fn clash<'p>(one: &'p Parts, other: &'p Parts) -> Option<&'p str> {
    let within = |part: &str, whole: &str| part != whole && holds(whole, part);
    one.iter().find_map(|(part, says)| {
        let clashes = |(others, said): (&String, &Option<String>)| {
            if part == others {
                says != said
            } else {
                let both = one.contains_key(others) && other.contains_key(part);
                // Both only take away: what is left is the same, whichever comes first.
                let says = says.is_some() || said.is_some();
                says && !both && (within(part, others) || within(others, part))
            }
        };
        other.iter().any(clashes).then_some(part.as_str())
    })
}

/// Whether the part `gone` of a file is `part`, or the field it is in.
pub(crate) fn holds(gone: &str, part: &str) -> bool {
    (part.strip_prefix(gone)).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}
