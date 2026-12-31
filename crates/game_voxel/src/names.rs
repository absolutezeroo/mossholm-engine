//! What a name of a pack's content may be, `namespace:path`.

/// `namespace:path`, both parts valid for [`is_valid_name_part`].
pub fn is_valid_name(name: &str) -> bool {
    name.split_once(':')
        .is_some_and(|(ns, path)| is_valid_name_part(ns) && is_valid_name_part(path))
}

/// One part of a block name (namespace or path): non-empty, only `[a-z0-9_]`. A pack id is a
/// namespace, so it follows this rule too.
pub fn is_valid_name_part(part: &str) -> bool {
    !part.is_empty()
        && part
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
