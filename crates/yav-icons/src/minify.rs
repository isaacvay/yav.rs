//! Icon allowlist recorded at build time by the `icon-minify` feature.
//!
//! Set `YAV_ICON_ALLOWLIST=home,user,settings` before building with
//! `--features icon-minify` to emit pruned catalog files (`yav_icon_pruned`)
//! containing only the allowlisted icon names, as well as the sorted allowlist
//! exposed through [`allowed_icon_names`] and [`is_allowed`]. When unset or
//! empty, all icons from the enabled families are compiled.

/// Names supplied through `YAV_ICON_ALLOWLIST`, sorted and deduplicated.
pub fn allowed_icon_names() -> impl Iterator<Item = &'static str> {
    const ALLOWLIST: &str = include_str!(concat!(env!("OUT_DIR"), "/allowed_icons.txt"));
    ALLOWLIST.lines().filter(|line| !line.is_empty())
}

/// Whether `name` was supplied through `YAV_ICON_ALLOWLIST`.
pub fn is_allowed(name: &str) -> bool {
    allowed_icon_names().any(|allowed| allowed == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_is_readable() {
        let names: Vec<_> = allowed_icon_names().collect();
        assert!(names.windows(2).all(|w| w[0] <= w[1]));
    }
}
