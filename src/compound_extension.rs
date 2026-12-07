//! Extensions of two or more parts, such as `drawio.svg`. `Path::extension`, and the system's file
//! dialogs, see only the last part of one, so a name that has such an extension is taken apart here.

/// The part of `name` before the extension of two or more parts that it ends with, and that
/// extension as the name writes it: the longest of `known` that matches, whatever its case. `None`
/// when `name` ends with none of them, or is nothing but one of them.
pub(crate) fn split<'name, 'known>(
    name: &'name str,
    known: impl IntoIterator<Item = &'known String>,
) -> Option<(&'name str, &'name str)> {
    known
        .into_iter()
        .filter(|ext| is_compound(ext))
        .filter_map(|ext| {
            let at = name.len().checked_sub(ext.len())?;
            let stem = name
                .get(..at)?
                .strip_suffix('.')
                .filter(|stem| !stem.is_empty())?;
            let written = name.get(at..)?;
            written.eq_ignore_ascii_case(ext).then_some((stem, written))
        })
        .max_by_key(|(_, written)| written.len())
}

/// Whether `ext` has two or more parts.
pub(crate) fn is_compound(ext: &str) -> bool {
    last_part(ext) != ext
}

/// The part of `ext` after its last dot, or all of it when it has none.
pub(crate) fn last_part(ext: &str) -> &str {
    ext.rsplit_once('.').map_or(ext, |(_, last)| last)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(list: &[&str]) -> Vec<String> {
        list.iter().map(|ext| ext.to_string()).collect()
    }

    #[test]
    fn the_longest_extension_of_two_parts_that_matches_is_taken() {
        let known = known(&["svg", "drawio.svg", "v2.drawio.svg"]);
        assert_eq!(split("a.drawio.svg", &known), Some(("a", "drawio.svg")));
        assert_eq!(split("a.Drawio.SVG", &known), Some(("a", "Drawio.SVG")));
        assert_eq!(
            split("a.v2.drawio.svg", &known),
            Some(("a", "v2.drawio.svg"))
        );
    }

    #[test]
    fn a_name_that_does_not_end_with_one_is_left() {
        let known = known(&["svg", "drawio.svg"]);
        // An extension of one part is not looked for
        assert_eq!(split("a.svg", &known), None);
        // Neither is a name that is nothing but the extension, with or without its dot
        assert_eq!(split("drawio.svg", &known), None);
        assert_eq!(split(".drawio.svg", &known), None);
        // The extension starts at a dot
        assert_eq!(split("mydrawio.svg", &known), None);
        assert_eq!(split("a.drawio.svg.bak", &known), None);
        // A name shorter than the extension, and one that would be cut inside a character
        assert_eq!(split("a", &known), None);
        assert_eq!(split("\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}", &known), None);
        assert_eq!(split("", &known), None);
    }
}
