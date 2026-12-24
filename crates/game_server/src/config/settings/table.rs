//! The macro behind the settings table: from one row per setting, `server_settings!` writes the
//! fields, the value from the file, the bound check, the template entry and the start-up log line.

/// One bound of a file-only setting, as written in the table: `floor_and_ceiling` for
/// `ceiling(min, max)` (a code ceiling a setting may lower, never raise), `check_range` for
/// `range(r)`, nothing for `none`.
macro_rules! check_bound {
    ($field:expr, $value:expr, $errors:expr; ceiling($min:expr, $max:expr)) => {
        floor_and_ceiling($field, $value, $min, $max, $errors)
    };
    ($field:expr, $value:expr, $errors:expr; range($range:expr)) => {
        check_range($field, $value, $range, $errors)
    };
    ($field:expr, $value:expr, $errors:expr; none) => {};
}

/// The bounds of a table row for the tests: `Some((min, max, is_ceiling))`, through text
/// because the settings have several integer types.
#[cfg(test)]
macro_rules! bound_of {
    (ceiling($min:expr, $max:expr)) => {
        Some(($min.to_string(), $max.to_string(), true))
    };
    (range($range:expr)) => {{
        let range = $range;
        Some((range.start().to_string(), range.end().to_string(), false))
    }};
    (none) => {
        None
    };
}

/// Writes [`ServerConfigLayer`](super::ServerConfigLayer) and [`ServerConfig`](super::ServerConfig)
/// with the hand-written fields given, the file-only settings of the table appended to the layer
/// and inserted at `@file_settings` in the configuration, and for those settings:
/// `ServerConfig::assemble` (the file's value, else the default), `check_file_settings` (each
/// bound, then the row's `then` check, in table order), `file_settings_template` (in table order)
/// and `file_setting_lines` (the start-up log, in table order).
///
/// A row: `name: Type = default, bound [then check],` then the template's text for it, an
/// expression giving a `&str` or a `String`. `bound` is `ceiling(min, max)`, `range(r)` or
/// `none`; `check` is a method of `ServerConfig` run right after the bound (the checks across
/// settings), so errors come in table order.
macro_rules! server_settings {
    (
        $(#[$layer_attr:meta])*
        $layer_vis:vis struct ServerConfigLayer { $($layer_fields:tt)* }

        $(#[$config_attr:meta])*
        $config_vis:vis struct ServerConfig {
            $( $(#[$before_attr:meta])* $before_vis:vis $before:ident: $before_ty:ty, )*
            @file_settings;
            $( $(#[$after_attr:meta])* $after_vis:vis $after:ident: $after_ty:ty, )*
        }

        file_settings {
            $(
                $(#[doc = $doc:literal])*
                $name:ident: $ty:ty = $default:expr,
                $bound:ident $(($($bound_arg:expr),+))? $(then $check:ident)?,
                $template:expr;
            )*
        }
    ) => {
        $(#[$layer_attr])*
        $layer_vis struct ServerConfigLayer {
            $($layer_fields)*
            $(pub $name: Option<$ty>,)*
        }

        $(#[$config_attr])*
        $config_vis struct ServerConfig {
            $( $(#[$before_attr])* $before_vis $before: $before_ty, )*
            $( $(#[doc = $doc])* pub $name: Sourced<$ty>, )*
            $( $(#[$after_attr])* $after_vis $after: $after_ty, )*
        }

        /// The fields of [`ServerConfig`] outside the file-only table, resolved by `load`.
        struct Resolved {
            $( $before: $before_ty, )*
            $( $after: $after_ty, )*
        }

        impl ServerConfig {
            /// The configuration of `resolved` and, for each file-only setting, the value of
            /// `layer` (read from `file`), else its default.
            fn assemble(file: &ConfigOrigin, layer: ServerConfigLayer, resolved: Resolved) -> Self {
                let Resolved { $($before,)* $($after,)* } = resolved;
                Self {
                    $( $before, )*
                    $( $name: from_file(file, $default, layer.$name), )*
                    $( $after, )*
                }
            }

            /// The bound of each file-only setting, each followed by its checks across
            /// settings, in table order.
            fn check_file_settings(&self, errors: &mut ConfigErrors) {
                $(
                    check_bound!(
                        stringify!($name),
                        &self.$name,
                        errors;
                        $bound $(($($bound_arg),+))?
                    );
                    $( self.$check(errors); )?
                )*
            }

            /// The template entries of the file-only settings, in table order.
            fn file_settings_template(template: Template) -> Template {
                template $( .field(stringify!($name), &$template, &$default) )*
            }

            /// The start-up log lines of the file-only settings, in table order.
            fn file_setting_lines(
                &self,
                line: &mut impl FnMut(&str, &dyn Display) -> fmt::Result,
            ) -> fmt::Result {
                $( line(stringify!($name), &self.$name)?; )*
                Ok(())
            }
        }

        #[cfg(test)]
        impl ServerConfigLayer {
            /// Every file-only setting at its default (what the template writes).
            pub(super) fn file_defaults() -> Self {
                Self {
                    $( $name: Some($default), )*
                    ..Self::default()
                }
            }
        }

        /// The bounds of a bounded file-only setting, from the table (tests).
        #[cfg(test)]
        pub(super) struct SettingBounds {
            pub field: &'static str,
            pub min: i64,
            pub max: i64,
            /// `ceiling(min, max)`: above `max` is "never raise it"; else a plain range.
            pub ceiling: bool,
        }

        /// Every bounded file-only setting, in table order (tests).
        #[cfg(test)]
        pub(super) fn file_setting_bounds() -> Vec<SettingBounds> {
            let mut bounds = Vec::new();
            $(
                let row: Option<(String, String, bool)> =
                    bound_of!($bound $(($($bound_arg),+))?);
                if let Some((min, max, ceiling)) = row {
                    bounds.push(SettingBounds {
                        field: stringify!($name),
                        min: min.parse().expect("an integer bound"),
                        max: max.parse().expect("an integer bound"),
                        ceiling,
                    });
                }
            )*
            bounds
        }
    };
}
