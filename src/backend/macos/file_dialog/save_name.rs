//! Keeps the extension of a save panel's name in step with the selected format.

use std::path::{Path, PathBuf};

use crate::compound_extension;

/// The name to show in a save panel once the user has selected another format, or `None` when the
/// name should stay as it is.
///
/// - `name` is what the name field holds now.
/// - `previous` holds the extensions of the format that was selected until now.
/// - `suggested` is the name the panel was opened with (`FileDialog::set_file_name`).
/// - `selected` holds the extensions of the format that has just been selected.
///
/// The name gets the first extension of the selected format when it has none, or when it still has
/// the extension of the previous format or of the suggested name, and that extension is not one of
/// the selected format's own. An extension the user typed is kept, and so is any extension the
/// selected format lists, whatever its case. A format whose first extension is `*` or empty accepts
/// any name, so it never changes one.
///
/// An extension of two parts that either format lists is taken as one: all of it goes, or stays.
pub(super) fn name_for_format(
    name: &str,
    previous: &[String],
    suggested: Option<&str>,
    selected: &[String],
) -> Option<String> {
    let new_ext = selected
        .first()
        .map(String::as_str)
        .filter(|ext| !ext.is_empty() && *ext != "*")?;
    if name.trim().is_empty() {
        return None;
    }

    let known = || previous.iter().chain(selected);
    let Some((stem, ext)) = split_name(name, known()) else {
        // No extension, or only dots at the end
        let stem = name.trim_end_matches('.');
        return (!stem.is_empty()).then(|| format!("{stem}.{new_ext}"));
    };
    if has_extension(selected, ext) {
        return None;
    }
    let suggested_ext = suggested
        .and_then(|suggested| split_name(suggested, known()))
        .map(|(_, suggested_ext)| suggested_ext);
    let was_ours = has_extension(previous, ext)
        || suggested_ext.is_some_and(|suggested_ext| suggested_ext.eq_ignore_ascii_case(ext));
    was_ours.then(|| format!("{stem}.{new_ext}"))
}

/// Whether the panel can be given the types of a format, for it to name the file by them.
///
/// The panel changes the extension of the name it returns to the preferred extension of the
/// allowed type, and which type an extension resolves to depends on the applications that are
/// installed: an application may declare a type that lists the extension among its tags and
/// prefers another. A format is exact when, for each of its extensions, `preferred` (the preferred
/// extension of the type the system gives for it, if there is one) is that extension, whatever its
/// case. For any other format the panel must be left to accept every name, and the extension is
/// kept by [`name_for_format`] and [`name_with_format_extension`] alone.
///
/// A format with no extension, and one that lists `*` or an empty extension, accepts any name and
/// is never exact.
pub(super) fn format_is_exact(
    extensions: &[String],
    preferred: impl Fn(&str) -> Option<String>,
) -> bool {
    let names_extensions =
        !extensions.is_empty() && extensions.iter().all(|ext| !ext.is_empty() && ext != "*");
    names_extensions
        && extensions
            .iter()
            .all(|ext| preferred(ext).is_some_and(|preferred| preferred.eq_ignore_ascii_case(ext)))
}

/// The extensions a save panel may write in place of one of a format's own: the preferred
/// extension, by `preferred`, of the type of each of `extensions` when it is another one that the
/// format does not list. A panel takes the type of a name from its extension, and an installed
/// application may declare one type for several extensions whose preferred extension is not the
/// format's (LibreOffice gives `vsd` for every Visio extension), so a name the format gave can come
/// back with that one. A format whose types prefer their own extensions has none.
///
/// No type is of an extension of two parts: the panel knows only the last part, so it can write
/// that one, or the preferred extension of its type, in place of the whole.
pub(super) fn substitute_extensions(
    extensions: &[String],
    preferred: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    let mut substitutes: Vec<String> = Vec::new();
    for ext in extensions
        .iter()
        .filter(|ext| !ext.is_empty() && *ext != "*")
    {
        let written = if compound_extension::is_compound(ext) {
            let last = compound_extension::last_part(ext);
            [Some(last.to_string()), preferred(last)]
        } else {
            [preferred(ext), None]
        };
        for other in written.into_iter().flatten() {
            if !has_extension(extensions, &other) && !has_extension(&substitutes, &other) {
                substitutes.push(other);
            }
        }
    }
    substitutes
}

/// The extensions of a name that are not the person's own when another format is selected: the ones
/// of the format selected until now, and the ones a panel may have written for either of the two
/// (see [`substitute_extensions`]).
pub(super) fn replaceable_extensions(
    previous: &[String],
    previous_substitutes: &[String],
    selected_substitutes: &[String],
) -> Vec<String> {
    [previous, previous_substitutes, selected_substitutes].concat()
}

/// What a save panel is told of a format, which decides what the panel may write on a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PanelNaming {
    /// The types the system gives for the format's extensions, which prefer them
    /// ([`format_is_exact`]). The panel names the file by them, and its path is used as it is.
    Systems,
    /// Types of our own, one for each extension, that prefer it, so the panel writes no other
    /// extension. The panel asks the person about a name that ends in another one, and the answer
    /// is used as it is.
    Ours,
    /// No types, with every name allowed: the panel writes the extension that the type of the
    /// name prefers.
    Free,
    /// The format has an extension of two parts, of which no system has a type. The panel is
    /// given the types of the last parts ([`panel_extensions`]), with every name allowed, and the
    /// whole extension is kept by [`name_for_format`] and [`returned_name`].
    LastPart,
}

/// What to tell a save panel of a format. `systems` gives the preferred extension of the type the
/// system gives for an extension, and `ours` that of the type of our own made for it, if one can be.
pub(super) fn panel_naming(
    extensions: &[String],
    systems: impl Fn(&str) -> Option<String>,
    ours: impl Fn(&str) -> Option<String>,
) -> PanelNaming {
    if extensions
        .iter()
        .any(|ext| compound_extension::is_compound(ext))
    {
        PanelNaming::LastPart
    } else if format_is_exact(extensions, systems) {
        PanelNaming::Systems
    } else if format_is_exact(extensions, ours) {
        PanelNaming::Ours
    } else {
        PanelNaming::Free
    }
}

/// The extensions a panel can be given types for: the last part of each of `extensions`, each once.
pub(super) fn panel_extensions(extensions: &[String]) -> Vec<String> {
    let mut last_parts: Vec<String> = Vec::new();
    for ext in extensions {
        let last = compound_extension::last_part(ext);
        if !has_extension(&last_parts, last) {
            last_parts.push(last.to_string());
        }
    }
    last_parts
}

/// The name to set in the name field after a switch of format, or `None` to leave the field alone.
/// `name` is what the field held and `renamed` what [`name_for_format`] gave.
///
/// A panel given the types of the last parts can change the name in the field when the types
/// change, so the whole name is set even when it stays as it was.
pub(super) fn name_to_set(
    naming: PanelNaming,
    name: &str,
    renamed: Option<String>,
) -> Option<String> {
    renamed.or_else(|| (naming == PanelNaming::LastPart).then(|| name.to_string()))
}

/// The line to show under the format list for a format whose first extension has two parts, of
/// which the panel's name field may show only the last: `None` for any other format, which has no
/// line.
pub(super) fn format_note(extensions: &[String]) -> Option<String> {
    extensions
        .first()
        .filter(|ext| compound_extension::is_compound(ext))
        .map(|ext| format!("Saved as .{ext}"))
}

/// The index, in `selected`, of the type a panel with types of our own, or of the last parts,
/// should hold as its current type for the name `name`: the one of the name's extension, else the
/// first. `selected` holds the extensions the panel's types are for. `None` when the panel should
/// be left alone, which is any other `naming`.
///
/// The panel keeps the current type of the name it held when the allowed types change (the one an
/// installed application declares for a Visio extension, say) and rewrites the name to the extension
/// that type prefers.
pub(super) fn current_type(naming: PanelNaming, name: &str, selected: &[String]) -> Option<usize> {
    if !matches!(naming, PanelNaming::Ours | PanelNaming::LastPart) {
        return None;
    }
    let named = split_extension(name).and_then(|(_, extension)| {
        selected
            .iter()
            .position(|candidate| candidate.eq_ignore_ascii_case(extension))
    });
    Some(named.unwrap_or(0))
}

/// The name to return for a save panel that returned `raw`, or `None` when `raw` should stay, for
/// a format the panel was told of as `naming`. See [`returned_name`] for the other arguments.
pub(super) fn corrected_name(
    naming: PanelNaming,
    raw: &str,
    field: &str,
    selected: &[String],
    substitutes: &[String],
) -> Option<String> {
    match naming {
        PanelNaming::Systems => None,
        // A name that ends in another type's extension is one the panel asked about
        PanelNaming::Ours => returned_name(raw, field, selected, &[]),
        // The last part alone is what the panel writes for a format of two parts
        PanelNaming::Free | PanelNaming::LastPart => {
            returned_name(raw, field, selected, substitutes)
        }
    }
}

/// The name a save panel returned, with the first extension of the selected format when it has no
/// extension, or `None` when it should stay as it is.
///
/// This is for a format that is not exact, whose panel returns the name as it was typed.
pub(super) fn name_with_format_extension(name: &str, selected: &[String]) -> Option<String> {
    name_for_format(name, &[], None, selected)
}

/// The name to return for a save panel that returned `raw`, or `None` when `raw` should stay.
///
/// - `raw` is the name of the file the panel returned.
/// - `field` is what the panel's name field holds.
/// - `selected` holds the extensions of the selected format.
/// - `substitutes` holds the extensions the panel may write for them, see
///   [`substitute_extensions`].
///
/// This is for a format that is not exact. The panel may still return an extension of its own for
/// the one in the name field (it does when it hides the extension: it takes the name's type
/// from the extension, and the type may prefer another), so `field` is returned when `raw` does not
/// end in an extension the format lists, `field` does, and both are names of the same file. A
/// `raw` that ends in one of `substitutes` gets the first extension of the format instead: the
/// panel shows and returns that extension even when the name field has it too, and a name the
/// person typed with it cannot be told apart from the panel's. Else a `raw` with no extension gets
/// the first extension of the format, see [`name_with_format_extension`]. Any other extension the
/// person typed is kept.
pub(super) fn returned_name(
    raw: &str,
    field: &str,
    selected: &[String],
    substitutes: &[String],
) -> Option<String> {
    let lists = |name: &str| {
        split_name(name, selected).is_some_and(|(_, extension)| has_extension(selected, extension))
    };
    let first = selected
        .first()
        .filter(|ext| !ext.is_empty() && *ext != "*")?;
    if lists(raw) {
        return None;
    }
    if lists(field) && stem(raw, selected) == stem(field, selected) {
        return Some(field.to_string());
    }
    if let Some((stem, extension)) = split_extension(raw) {
        if has_extension(substitutes, extension) {
            return Some(format!("{stem}.{first}"));
        }
    }
    name_with_format_extension(raw, selected)
}

/// What to do with the path a save panel returned, once the name has been corrected.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Correction {
    /// Return the path the panel returned: nothing was corrected, or the corrected path is it.
    Panels,
    /// Return this path, the panel's with its name corrected.
    Use(PathBuf),
    /// Another file has the corrected name, and the panel asked about replacing the one it
    /// returned: ask whether to replace this one, and return it if the answer is yes.
    Ask(PathBuf),
}

/// What to do with `path`, which the panel returned, when `renamed` is the path with the name
/// corrected (`None` when it needs no correction) and `exists` says whether a file has a path.
pub(super) fn correction(
    path: &Path,
    renamed: Option<PathBuf>,
    exists: impl Fn(&Path) -> bool,
) -> Correction {
    match renamed {
        Some(renamed) if renamed != path => {
            if exists(&renamed) {
                Correction::Ask(renamed)
            } else {
                Correction::Use(renamed)
            }
        }
        _ => Correction::Panels,
    }
}

/// What to ask the person who is to replace the file at `path`: the question and its explanation.
pub(super) fn replace_question(path: &Path) -> (String, String) {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let title = format!("\u{201c}{name}\u{201d} already exists. Do you want to replace it?");
    let folder = path
        .parent()
        .and_then(Path::file_name)
        .map(|folder| {
            format!(
                " in the folder \u{201c}{}\u{201d}",
                folder.to_string_lossy()
            )
        })
        .unwrap_or_default();
    let text = format!(
        "A file or folder with the same name already exists{folder}. Replacing it will overwrite its current contents."
    );
    (title, text)
}

/// The part of `name` before its extension, or the whole name when it has none. `known` holds the
/// extensions, of which those of two parts are taken as one.
fn stem<'a>(name: &'a str, known: &[String]) -> &'a str {
    split_name(name, known).map_or_else(|| name.trim_end_matches('.'), |(stem, _)| stem)
}

/// The part of `name` before its extension, and the extension: one of two parts that `known`
/// holds, else what follows the last dot (see [`split_extension`]).
fn split_name<'name, 'known>(
    name: &'name str,
    known: impl IntoIterator<Item = &'known String>,
) -> Option<(&'name str, &'name str)> {
    compound_extension::split(name, known).or_else(|| split_extension(name))
}

/// The part of `name` before its extension, and the extension. A leading dot does not start an
/// extension (`.plan` has none), and neither does a dot at the end.
fn split_extension(name: &str) -> Option<(&str, &str)> {
    name.rsplit_once('.')
        .filter(|(stem, ext)| !stem.is_empty() && !ext.is_empty())
}

fn has_extension(extensions: &[String], ext: &str) -> bool {
    extensions
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exts(list: &[&str]) -> Vec<String> {
        list.iter().map(|ext| ext.to_string()).collect()
    }

    #[test]
    fn a_format_of_two_parts_has_a_line_that_names_the_whole_extension() {
        for (extensions, line) in [
            (&["drawio.svg"][..], Some("Saved as .drawio.svg")),
            (&["drawio.svg", "svg"][..], Some("Saved as .drawio.svg")),
            (&["drawio.png"][..], Some("Saved as .drawio.png")),
            (&["drawio"][..], None),
            (&["svg"][..], None),
            (&["svg", "drawio.svg"][..], None),
            (&["*"][..], None),
            (&[][..], None),
        ] {
            assert_eq!(
                format_note(&exts(extensions)).as_deref(),
                line,
                "{extensions:?}"
            );
        }
    }

    fn renamed(
        name: &str,
        previous: &[&str],
        suggested: Option<&str>,
        selected: &[&str],
    ) -> Option<String> {
        name_for_format(name, &exts(previous), suggested, &exts(selected))
    }

    #[test]
    fn the_previous_formats_extension_is_replaced() {
        assert_eq!(
            renamed("Untitled.psd", &["psd"], None, &["png"]),
            Some("Untitled.png".to_string())
        );
        // A name the user changed keeps its stem
        assert_eq!(
            renamed("Holiday.psd", &["psd"], None, &["tiff"]),
            Some("Holiday.tiff".to_string())
        );
        // The case of the old extension does not matter
        assert_eq!(
            renamed("Holiday.PixMap", &["pixmap"], None, &["tiff"]),
            Some("Holiday.tiff".to_string())
        );
    }

    #[test]
    fn any_extension_of_the_previous_format_is_replaced() {
        assert_eq!(
            renamed("Holiday.jpeg", &["jpg", "jpeg"], None, &["png"]),
            Some("Holiday.png".to_string())
        );
    }

    #[test]
    fn only_the_last_extension_is_replaced() {
        assert_eq!(
            renamed("archive.tar.psd", &["psd"], None, &["png"]),
            Some("archive.tar.png".to_string())
        );
    }

    #[test]
    fn the_extension_of_the_suggested_name_is_replaced() {
        // The suggested extension is not one the first format lists
        assert_eq!(
            renamed("cat.psd", &["png"], Some("Untitled.psd"), &["jpg"]),
            Some("cat.jpg".to_string())
        );
        assert_eq!(
            renamed("cat.PSD", &["png"], Some("Untitled.psd"), &["jpg"]),
            Some("cat.jpg".to_string())
        );
    }

    #[test]
    fn a_typed_extension_is_kept() {
        assert_eq!(
            renamed("notes.txt", &["psd"], Some("Untitled.psd"), &["png"]),
            None
        );
        // Without a suggested name there is nothing to tell a typed extension from
        assert_eq!(renamed("notes.txt", &["psd"], None, &["png"]), None);
    }

    #[test]
    fn an_extension_the_selected_format_lists_is_kept() {
        assert_eq!(
            renamed(
                "Holiday.tiff",
                &["psd"],
                Some("Holiday.tiff"),
                &["tiff", "tif"]
            ),
            None
        );
        assert_eq!(
            renamed("Holiday.tif", &["psd"], None, &["tiff", "tif"]),
            None
        );
        assert_eq!(
            renamed("Holiday.TIF", &["psd"], None, &["tiff", "tif"]),
            None
        );
    }

    #[test]
    fn a_missing_extension_is_added() {
        assert_eq!(
            renamed("Untitled", &["psd"], Some("Untitled.psd"), &["tiff", "tif"]),
            Some("Untitled.tiff".to_string())
        );
        assert_eq!(
            renamed("Untitled", &["psd"], None, &["png"]),
            Some("Untitled.png".to_string())
        );
        // A hidden file's leading dot does not start an extension
        assert_eq!(
            renamed(".notes", &["psd"], None, &["png"]),
            Some(".notes.png".to_string())
        );
        // A dot with nothing after it is not an extension either
        assert_eq!(
            renamed("Untitled.", &["psd"], None, &["png"]),
            Some("Untitled.png".to_string())
        );
    }

    #[test]
    fn a_format_without_an_extension_changes_nothing() {
        for any in [&["*"][..], &[""][..], &[][..]] {
            assert_eq!(
                renamed("Untitled.psd", &["psd"], Some("Untitled.psd"), any),
                None
            );
            assert_eq!(renamed("Untitled", &["psd"], None, any), None);
        }
        // Only the first extension decides
        assert_eq!(renamed("Untitled", &["psd"], None, &["*", "png"]), None);
    }

    #[test]
    fn an_empty_name_stays_empty() {
        assert_eq!(renamed("", &["psd"], None, &["png"]), None);
        assert_eq!(renamed("  ", &["psd"], None, &["png"]), None);
        assert_eq!(renamed("..", &["psd"], None, &["png"]), None);
    }

    #[test]
    fn a_name_follows_a_series_of_formats() {
        let formats = [
            exts(&["psd", "psb"]),
            exts(&["png"]),
            exts(&["tiff", "tif"]),
            exts(&["psd", "psb"]),
        ];
        let mut name = "Untitled.psd".to_string();
        for pair in formats.windows(2) {
            if let Some(next) = name_for_format(&name, &pair[0], Some("Untitled.psd"), &pair[1]) {
                name = next;
            }
        }
        assert_eq!(name, "Untitled.psd");

        // A format that accepts any name leaves the extension, and the next format replaces it
        let mut name = "Untitled.png".to_string();
        assert_eq!(
            name_for_format(&name, &exts(&["png"]), None, &exts(&["*"])),
            None
        );
        name = name_for_format(&name, &exts(&["*"]), Some("Untitled.png"), &exts(&["tiff"]))
            .unwrap_or(name);
        assert_eq!(name, "Untitled.tiff");
    }

    /// What the system gives for made-up extensions: `plain` and `simple` have types that prefer
    /// themselves, `fancy` has one that prefers `fz`, `shouty` one that prefers `SHOUTY`, and
    /// `ghost` has none.
    fn preferred(ext: &str) -> Option<String> {
        match ext.to_ascii_lowercase().as_str() {
            "plain" | "simple" => Some(ext.to_ascii_lowercase()),
            "fancy" => Some("fz".to_string()),
            "shouty" => Some("SHOUTY".to_string()),
            _ => None,
        }
    }

    fn exact(list: &[&str]) -> bool {
        format_is_exact(&exts(list), preferred)
    }

    #[test]
    fn a_format_whose_types_prefer_its_extensions_is_exact() {
        assert!(exact(&["plain"]));
        assert!(exact(&["plain", "simple"]));
        // The case of either side does not matter
        assert!(exact(&["PLAIN"]));
        assert!(exact(&["shouty"]));
    }

    #[test]
    fn a_format_with_an_extension_whose_type_prefers_another_is_not_exact() {
        assert!(!exact(&["fancy"]));
        // Any of the extensions can be the one
        assert!(!exact(&["plain", "fancy"]));
        assert!(!exact(&["fancy", "plain"]));
    }

    #[test]
    fn a_format_with_an_extension_that_has_no_type_is_not_exact() {
        assert!(!exact(&["ghost"]));
        assert!(!exact(&["plain", "ghost"]));
    }

    #[test]
    fn a_format_that_accepts_any_name_is_not_exact_and_asks_nothing() {
        let asked = std::cell::Cell::new(0);
        let lookup = |_: &str| {
            asked.set(asked.get() + 1);
            Some("plain".to_string())
        };
        for any in [
            &[][..],
            &["*"][..],
            &[""][..],
            &["*", "plain"][..],
            &["plain", ""][..],
        ] {
            assert!(!format_is_exact(&exts(any), lookup), "{any:?}");
        }
        assert_eq!(asked.get(), 0);
    }

    #[test]
    fn a_returned_name_with_no_extension_gets_the_first_extension() {
        let named =
            |name: &str, selected: &[&str]| name_with_format_extension(name, &exts(selected));
        assert_eq!(
            named("Untitled", &["fancy", "fz"]),
            Some("Untitled.fancy".to_string())
        );
        assert_eq!(
            named("Untitled.", &["fancy"]),
            Some("Untitled.fancy".to_string())
        );
        assert_eq!(
            named(".notes", &["fancy"]),
            Some(".notes.fancy".to_string())
        );
    }

    #[test]
    fn a_returned_name_with_an_extension_stays() {
        let named =
            |name: &str, selected: &[&str]| name_with_format_extension(name, &exts(selected));
        assert_eq!(named("Untitled.fancy", &["fancy"]), None);
        assert_eq!(named("Untitled.FZ", &["fancy", "fz"]), None);
        // An extension the person typed is theirs, even when the format does not list it
        assert_eq!(named("Untitled.txt", &["fancy"]), None);
    }

    #[test]
    fn a_returned_name_is_left_alone_by_a_format_that_accepts_any_name() {
        let named =
            |name: &str, selected: &[&str]| name_with_format_extension(name, &exts(selected));
        assert_eq!(named("Untitled", &["*"]), None);
        assert_eq!(named("Untitled", &[""]), None);
        assert_eq!(named("Untitled", &[]), None);
        assert_eq!(named("", &["fancy"]), None);
    }

    /// What a Mac with LibreOffice gives (read there on 2026-12-04, with
    /// `UTType(filenameExtension:)`): one type for every Visio extension, whose preferred extension
    /// is `vsd`.
    fn libreoffice(ext: &str) -> Option<String> {
        match ext.to_ascii_lowercase().as_str() {
            "vsd" | "vss" | "vst" | "vdx" | "vsx" | "vtx" | "vsdx" | "vsdm" | "vssx" | "vssm"
            | "vstx" | "vstm" => Some("vsd".to_string()),
            "diacraft" => Some("diacraft".to_string()),
            "odg" => Some("odg".to_string()),
            "drawio" => Some("drawio".to_string()),
            _ => None,
        }
    }

    const VISIO: [&str; 6] = ["vsdx", "vsdm", "vssx", "vssm", "vstx", "vstm"];

    #[test]
    fn a_visio_format_is_not_exact_where_one_type_prefers_vsd_for_all_of_them() {
        for ext in VISIO {
            assert!(!format_is_exact(&exts(&[ext]), libreoffice), "{ext}");
            assert_eq!(
                substitute_extensions(&exts(&[ext]), libreoffice),
                exts(&["vsd"]),
                "{ext}"
            );
        }
        for ext in ["diacraft", "odg", "drawio"] {
            assert!(format_is_exact(&exts(&[ext]), libreoffice), "{ext}");
            assert!(
                substitute_extensions(&exts(&[ext]), libreoffice).is_empty(),
                "{ext}"
            );
        }
    }

    #[test]
    fn substitutes_are_each_named_once_and_never_one_the_format_lists() {
        assert_eq!(
            substitute_extensions(&exts(&["vsdx", "vssx"]), libreoffice),
            exts(&["vsd"])
        );
        assert!(substitute_extensions(&exts(&["vsdx", "vsd"]), libreoffice).is_empty());
        assert!(substitute_extensions(&exts(&["*"]), libreoffice).is_empty());
        assert!(substitute_extensions(&exts(&["ghost"]), libreoffice).is_empty());
    }

    /// The name that follows a switch from `previous` to `selected`, as the panel's handler works
    /// it out.
    fn switched(name: &str, previous: &str, selected: &str) -> Option<String> {
        let previous = exts(&[previous]);
        let selected = exts(&[selected]);
        let replaceable = replaceable_extensions(
            &previous,
            &substitute_extensions(&previous, libreoffice),
            &substitute_extensions(&selected, libreoffice),
        );
        name_for_format(name, &replaceable, Some("Drawing3.diacraft"), &selected)
    }

    #[test]
    fn choosing_a_visio_format_gives_its_own_extension() {
        for ext in VISIO {
            assert_eq!(
                switched("Drawing3.diacraft", "diacraft", ext),
                Some(format!("Drawing3.{ext}")),
                "{ext}"
            );
            // A bare name gets it too
            assert_eq!(
                switched("foo", "diacraft", ext),
                Some(format!("foo.{ext}")),
                "{ext}"
            );
            // The `vsd` the panel writes is not the person's, even before any other Visio format
            // was selected
            assert_eq!(
                switched("Drawing3.vsd", "diacraft", ext),
                Some(format!("Drawing3.{ext}")),
                "{ext}"
            );
        }
    }

    #[test]
    fn the_vsd_the_panel_wrote_for_a_format_goes_when_another_is_selected() {
        assert_eq!(
            switched("Drawing3.vsd", "vsdx", "vsdm"),
            Some("Drawing3.vsdm".to_string())
        );
        assert_eq!(
            switched("Drawing3.vsd", "vsdx", "odg"),
            Some("Drawing3.odg".to_string())
        );
        assert_eq!(
            switched("Drawing3.vsd", "vsdx", "diacraft"),
            Some("Drawing3.diacraft".to_string())
        );
        // Any other extension the person typed is theirs
        assert_eq!(switched("notes.txt", "vsdx", "odg"), None);
    }

    #[test]
    fn the_preferred_extension_of_the_formats_type_is_not_returned() {
        let selected = exts(&["vsdx"]);
        let substitutes = substitute_extensions(&selected, libreoffice);
        let returned = |raw: &str, field: &str| returned_name(raw, field, &selected, &substitutes);
        let vsdx = |stem: &str| Some(format!("{stem}.vsdx"));
        // The panel wrote `vsd` in the name field and returned it
        assert_eq!(returned("Drawing3.vsd", "Drawing3.vsd"), vsdx("Drawing3"));
        assert_eq!(returned("Drawing3.VSD", "Drawing3.VSD"), vsdx("Drawing3"));
        // The name field kept the format's own extension and the panel returned `vsd`
        assert_eq!(returned("Drawing3.vsd", "Drawing3.vsdx"), vsdx("Drawing3"));
        // A bare name
        assert_eq!(returned("foo", "foo"), vsdx("foo"));
        // `foo.vsd` typed by the person: it is the panel's own extension, so it is replaced too
        assert_eq!(returned("foo.vsd", "foo.vsd"), vsdx("foo"));
        // The format's own, and any other typed extension, stay
        assert_eq!(returned("foo.vsdx", "foo.vsdx"), None);
        assert_eq!(returned("foo.txt", "foo.txt"), None);
    }

    /// A type of our own, one no application declares, prefers the extension it was made for.
    fn own_type(ext: &str) -> Option<String> {
        Some(ext.to_ascii_lowercase())
    }

    #[test]
    fn a_panel_is_given_our_own_types_where_the_systems_prefer_another_extension() {
        for ext in VISIO {
            assert_eq!(
                panel_naming(&exts(&[ext]), libreoffice, own_type),
                PanelNaming::Ours,
                "{ext}"
            );
        }
        // A format whose system types prefer its extensions gets those
        assert_eq!(
            panel_naming(&exts(&["diacraft"]), libreoffice, own_type),
            PanelNaming::Systems
        );
        // Where no type of ours can be made that prefers every extension, no types
        assert_eq!(
            panel_naming(&exts(&["vsdx"]), libreoffice, |_| None),
            PanelNaming::Free
        );
        assert_eq!(
            panel_naming(&exts(&["vsdx"]), libreoffice, libreoffice),
            PanelNaming::Free
        );
        assert_eq!(
            panel_naming(&exts(&["*"]), libreoffice, own_type),
            PanelNaming::Free
        );
    }

    /// The name returned for a save panel that returned `raw` with `field` in its name field,
    /// for the format `vsdx` on a Mac with LibreOffice.
    fn kept(naming: PanelNaming, raw: &str, field: &str) -> Option<String> {
        let selected = exts(&["vsdx"]);
        let substitutes = substitute_extensions(&selected, libreoffice);
        corrected_name(naming, raw, field, &selected, &substitutes)
    }

    #[test]
    fn a_vsd_the_person_chose_to_keep_stays_when_the_panel_has_our_types() {
        // The panel asked: "Use .vsd, Use .vsdx or Cancel", and the person answered
        assert_eq!(kept(PanelNaming::Ours, "foo.vsd", "foo.vsd"), None);
        // It returned `vsd` although the name field kept our extension
        assert_eq!(
            kept(PanelNaming::Ours, "foo.vsd", "foo.vsdx"),
            Some("foo.vsdx".to_string())
        );
        assert_eq!(
            kept(PanelNaming::Ours, "foo", "foo"),
            Some("foo.vsdx".to_string())
        );
        assert_eq!(kept(PanelNaming::Ours, "foo.vsdx", "foo.vsdx"), None);
    }

    #[test]
    fn a_vsd_is_replaced_when_the_panel_has_no_types_to_write_it_itself() {
        assert_eq!(
            kept(PanelNaming::Free, "foo.vsd", "foo.vsd"),
            Some("foo.vsdx".to_string())
        );
        assert_eq!(kept(PanelNaming::Free, "foo.txt", "foo.txt"), None);
    }

    #[test]
    fn a_format_the_system_types_serve_is_never_corrected() {
        assert_eq!(kept(PanelNaming::Systems, "foo.vsd", "foo.vsdx"), None);
        assert_eq!(kept(PanelNaming::Systems, "foo", "foo"), None);
    }

    /// Measured on macOS 26.7.3: after a switch from one Visio format to another the panel keeps
    /// the current type of the old name, LibreOffice's, and rewrites the name to `.vsd` unless the
    /// current type is set to the format's own.
    #[test]
    fn a_panel_with_our_types_is_given_the_current_type_of_the_names_extension() {
        let current =
            |naming, name: &str, selected: &[&str]| current_type(naming, name, &exts(selected));
        assert_eq!(
            current(PanelNaming::Ours, "Drawing3.vssm", &["vssm"]),
            Some(0)
        );
        assert_eq!(
            current(PanelNaming::Ours, "x.JPEG", &["jpg", "jpeg"]),
            Some(1)
        );
        // A name with no extension, or another one, is for the format's first type
        assert_eq!(current(PanelNaming::Ours, "Drawing3", &["vssm"]), Some(0));
        assert_eq!(current(PanelNaming::Ours, "notes.txt", &["vssm"]), Some(0));
        // The system's own types and a panel with no types are left as they are
        assert_eq!(current(PanelNaming::Systems, "x.odg", &["odg"]), None);
        assert_eq!(current(PanelNaming::Free, "x.vsdx", &["vsdx"]), None);
    }

    #[test]
    fn the_name_field_is_returned_when_the_panel_changed_its_extension() {
        let returned =
            |raw: &str, field: &str| returned_name(raw, field, &exts(&["fancy", "fz"]), &[]);
        assert_eq!(
            returned("Untitled.other", "Untitled.fancy"),
            Some("Untitled.fancy".to_string())
        );
        // Any extension the format lists, whatever its case
        assert_eq!(
            returned("Untitled.OTHER", "Untitled.FZ"),
            Some("Untitled.FZ".to_string())
        );
        assert_eq!(
            returned("a.b.other", "a.b.fancy"),
            Some("a.b.fancy".to_string())
        );
        // A panel that took the extension away
        assert_eq!(
            returned("Untitled", "Untitled.fz"),
            Some("Untitled.fz".to_string())
        );
        assert_eq!(
            returned(".notes", ".notes.fancy"),
            Some(".notes.fancy".to_string())
        );
    }

    #[test]
    fn a_returned_name_that_has_an_extension_the_format_lists_stays() {
        let returned =
            |raw: &str, field: &str| returned_name(raw, field, &exts(&["fancy", "fz"]), &[]);
        assert_eq!(returned("Untitled.fancy", "Untitled.fancy"), None);
        assert_eq!(returned("Untitled.FZ", "Untitled.fancy"), None);
        assert_eq!(returned("Untitled.fz", ""), None);
    }

    #[test]
    fn a_name_field_that_is_not_the_returned_file_is_not_used() {
        let returned = |raw: &str, field: &str| returned_name(raw, field, &exts(&["fancy"]), &[]);
        // Another stem
        assert_eq!(returned("Holiday.other", "Untitled.fancy"), None);
        // An extension the format does not list
        assert_eq!(returned("Untitled.other", "Untitled.txt"), None);
        assert_eq!(returned("Untitled.other", "Untitled"), None);
        assert_eq!(returned("Untitled.other", ""), None);
    }

    #[test]
    fn a_typed_extension_stays_when_the_name_field_has_it_too() {
        let returned = |raw: &str, field: &str| returned_name(raw, field, &exts(&["fancy"]), &[]);
        assert_eq!(returned("Untitled.txt", "Untitled.txt"), None);
    }

    #[test]
    fn a_returned_name_with_no_extension_gets_the_first_extension_when_the_name_field_has_none() {
        let returned =
            |raw: &str, field: &str| returned_name(raw, field, &exts(&["fancy", "fz"]), &[]);
        assert_eq!(
            returned("Untitled", "Untitled"),
            Some("Untitled.fancy".to_string())
        );
        assert_eq!(returned("Untitled", ""), Some("Untitled.fancy".to_string()));
        assert_eq!(
            returned("Untitled", "Holiday.txt"),
            Some("Untitled.fancy".to_string())
        );
    }

    #[test]
    fn a_format_that_accepts_any_name_never_changes_a_returned_name() {
        for any in [&[][..], &["*"][..], &[""][..]] {
            assert_eq!(
                returned_name("Untitled", "Untitled.fancy", &exts(any), &[]),
                None
            );
            assert_eq!(
                returned_name("Untitled.other", "Untitled.fancy", &exts(any), &[]),
                None
            );
        }
    }

    /// What the system gives for the extensions DiaCraft's formats end in, on a Mac (read on
    /// macOS 26.7.3 with `UTType(filenameExtension:)`): no type for an extension of two parts,
    /// `drawio.svg` or `drawio.png`.
    fn pictures(ext: &str) -> Option<String> {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "drawio" | "svg" | "png" | "diacraft"
        )
        .then(|| ext.to_ascii_lowercase())
    }

    /// The name the panel holds after a switch from the format with the extensions `previous` to
    /// the one with `selected`, as the panel's handler works it out. `suggested` is the name the
    /// panel was opened with.
    fn after_switch(name: &str, previous: &[&str], suggested: &str, selected: &[&str]) -> String {
        let previous = exts(previous);
        let selected = exts(selected);
        let replaceable = replaceable_extensions(
            &previous,
            &substitute_extensions(&previous, pictures),
            &substitute_extensions(&selected, pictures),
        );
        name_for_format(name, &replaceable, Some(suggested), &selected)
            .unwrap_or_else(|| name.to_string())
    }

    const DRAWIO: &[&str] = &["drawio"];
    const SVG_DIAGRAM: &[&str] = &["drawio.svg"];
    // What DiaCraft passes when the suggested name already ends in `.drawio.svg`
    const SVG_DIAGRAM_AND_SVG: &[&str] = &["drawio.svg", "svg"];
    const PNG_DIAGRAM: &[&str] = &["drawio.png"];

    #[test]
    fn a_switch_gives_the_whole_extension_of_two_parts() {
        let names = [
            ("two-shapes", DRAWIO),
            ("two-shapes.drawio", DRAWIO),
            ("two-shapes.diacraft", &["diacraft"][..]),
            ("two-shapes.drawio.svg", SVG_DIAGRAM),
            ("two-shapes.drawio.svg", SVG_DIAGRAM_AND_SVG),
        ];
        for (name, previous) in names {
            for (selected, whole) in [
                (SVG_DIAGRAM, "two-shapes.drawio.svg"),
                (SVG_DIAGRAM_AND_SVG, "two-shapes.drawio.svg"),
                (PNG_DIAGRAM, "two-shapes.drawio.png"),
                (DRAWIO, "two-shapes.drawio"),
            ] {
                for suggested in ["two-shapes.diacraft", name] {
                    assert_eq!(
                        after_switch(name, previous, suggested, selected),
                        whole,
                        "{name} from {previous:?} to {selected:?}, opened as {suggested}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_format_of_one_part_after_a_name_of_two_drops_both() {
        for previous in [SVG_DIAGRAM, SVG_DIAGRAM_AND_SVG] {
            for suggested in ["two-shapes.diacraft", "two-shapes.drawio.svg"] {
                for (selected, expected) in [
                    (&["vsdx"][..], "two-shapes.vsdx"),
                    (&["diacraft"][..], "two-shapes.diacraft"),
                    (&["svg"][..], "two-shapes.svg"),
                    (&["png"][..], "two-shapes.png"),
                ] {
                    assert_eq!(
                        after_switch("two-shapes.drawio.svg", previous, suggested, selected),
                        expected,
                        "from {previous:?} to {selected:?}, opened as {suggested}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_name_of_a_picture_gets_the_whole_extension_of_the_diagram_in_it() {
        // Export lists the plain pictures beside the diagrams inside them
        assert_eq!(
            after_switch("two-shapes.svg", &["svg"], "two-shapes.png", SVG_DIAGRAM),
            "two-shapes.drawio.svg"
        );
        assert_eq!(
            after_switch("two-shapes.png", &["png"], "two-shapes.png", PNG_DIAGRAM),
            "two-shapes.drawio.png"
        );
        assert_eq!(
            after_switch("two-shapes.pdf", &["pdf"], "two-shapes.png", SVG_DIAGRAM),
            "two-shapes.drawio.svg"
        );
        // The last part alone, which the panel writes for a format of two parts
        assert_eq!(
            after_switch(
                "two-shapes.svg",
                SVG_DIAGRAM,
                "two-shapes.diacraft",
                PNG_DIAGRAM
            ),
            "two-shapes.drawio.png"
        );
        assert_eq!(
            after_switch(
                "two-shapes.png",
                PNG_DIAGRAM,
                "two-shapes.diacraft",
                SVG_DIAGRAM
            ),
            "two-shapes.drawio.svg"
        );
        // Any other extension the person typed is theirs
        assert_eq!(
            after_switch("notes.txt", SVG_DIAGRAM, "two-shapes.diacraft", PNG_DIAGRAM),
            "notes.txt"
        );
    }

    #[test]
    fn a_returned_name_gets_the_whole_extension_of_two_parts() {
        let selected = exts(SVG_DIAGRAM);
        let substitutes = substitute_extensions(&selected, pictures);
        let returned = |raw: &str| returned_name(raw, raw, &selected, &substitutes);
        // The last part alone is what the panel writes, so it cannot be told apart from it
        assert_eq!(
            returned("two-shapes.svg"),
            Some("two-shapes.drawio.svg".to_string())
        );
        assert_eq!(returned("foo"), Some("foo.drawio.svg".to_string()));
        // The whole one stays, and is not written twice
        assert_eq!(returned("two-shapes.drawio.svg"), None);
        assert_eq!(returned("two-shapes.DRAWIO.SVG"), None);
        // Another extension the person typed stays
        assert_eq!(returned("two-shapes.drawio.png"), None);
        assert_eq!(returned("notes.txt"), None);
    }

    #[test]
    fn a_panel_is_given_the_types_of_the_last_parts_of_an_extension_of_two() {
        for extensions in [SVG_DIAGRAM, SVG_DIAGRAM_AND_SVG, PNG_DIAGRAM] {
            // No system has a type of two parts, and no type of ours is made of one
            assert_eq!(
                panel_naming(&exts(extensions), pictures, |_| None),
                PanelNaming::LastPart,
                "{extensions:?}"
            );
        }
        assert_eq!(panel_extensions(&exts(SVG_DIAGRAM)), exts(&["svg"]));
        assert_eq!(panel_extensions(&exts(SVG_DIAGRAM_AND_SVG)), exts(&["svg"]));
        assert_eq!(panel_extensions(&exts(PNG_DIAGRAM)), exts(&["png"]));
        assert_eq!(
            panel_extensions(&exts(&["jpg", "jpeg"])),
            exts(&["jpg", "jpeg"])
        );
        // The types of the last parts are the system's own
        assert_eq!(
            panel_naming(&panel_extensions(&exts(SVG_DIAGRAM)), pictures, |_| None),
            PanelNaming::Systems
        );
    }

    #[test]
    fn a_panel_with_the_types_of_the_last_parts_is_given_the_whole_name_and_its_current_type() {
        let last = PanelNaming::LastPart;
        // The name is set even when it stays, since the new types can change it
        assert_eq!(
            name_to_set(last, "two-shapes.drawio.svg", None),
            Some("two-shapes.drawio.svg".to_string())
        );
        assert_eq!(
            name_to_set(last, "x", Some("x.drawio.png".to_string())),
            Some("x.drawio.png".to_string())
        );
        // Other formats leave a name that stays
        for naming in [PanelNaming::Systems, PanelNaming::Ours, PanelNaming::Free] {
            assert_eq!(name_to_set(naming, "x.odg", None), None);
        }
        assert_eq!(
            current_type(last, "two-shapes.drawio.svg", &exts(&["svg"])),
            Some(0)
        );
    }

    #[test]
    fn a_panel_with_the_types_of_the_last_parts_returns_the_whole_extension() {
        let selected = exts(PNG_DIAGRAM);
        let substitutes = substitute_extensions(&selected, pictures);
        let returned = |raw: &str, field: &str| {
            corrected_name(PanelNaming::LastPart, raw, field, &selected, &substitutes)
        };
        let whole = |stem: &str| Some(format!("{stem}.drawio.png"));
        assert_eq!(returned("foo.png", "foo.png"), whole("foo"));
        assert_eq!(returned("foo.png", "foo.drawio.png"), whole("foo"));
        assert_eq!(returned("foo", "foo"), whole("foo"));
        assert_eq!(returned("foo.drawio.png", "foo.drawio.png"), None);
        assert_eq!(returned("foo.txt", "foo.txt"), None);
    }

    fn corrected(path: &str, renamed: Option<&str>, existing: &[&str]) -> Correction {
        correction(Path::new(path), renamed.map(PathBuf::from), |checked| {
            existing.iter().any(|file| Path::new(file) == checked)
        })
    }

    #[test]
    fn a_path_that_needs_no_correction_is_the_panels() {
        assert_eq!(
            corrected("/d/Untitled.other", None, &[]),
            Correction::Panels
        );
        // Whatever exists, the panel already asked about its own path
        assert_eq!(
            corrected(
                "/d/Untitled.other",
                None,
                &["/d/Untitled.other", "/d/Untitled.fancy"]
            ),
            Correction::Panels
        );
    }

    #[test]
    fn a_corrected_path_nothing_has_is_used() {
        assert_eq!(
            corrected(
                "/d/Untitled.other",
                Some("/d/Untitled.fancy"),
                &["/d/Untitled.other"]
            ),
            Correction::Use(PathBuf::from("/d/Untitled.fancy"))
        );
    }

    #[test]
    fn a_corrected_path_a_file_has_is_asked_about() {
        assert_eq!(
            corrected(
                "/d/Untitled.other",
                Some("/d/Untitled.fancy"),
                &["/d/Untitled.fancy"]
            ),
            Correction::Ask(PathBuf::from("/d/Untitled.fancy"))
        );
        // A name that had no extension, and now has one
        assert_eq!(
            corrected(
                "/d/Untitled",
                Some("/d/Untitled.fancy"),
                &["/d/Untitled.fancy"]
            ),
            Correction::Ask(PathBuf::from("/d/Untitled.fancy"))
        );
    }

    #[test]
    fn a_correction_that_is_the_panels_own_path_is_the_panels() {
        assert_eq!(
            corrected(
                "/d/Untitled.fancy",
                Some("/d/Untitled.fancy"),
                &["/d/Untitled.fancy"]
            ),
            Correction::Panels
        );
    }

    #[test]
    fn the_question_names_the_file_and_its_folder() {
        let (title, text) = replace_question(Path::new("/home/me/Documents/Untitled.fancy"));
        assert_eq!(
            title,
            "\u{201c}Untitled.fancy\u{201d} already exists. Do you want to replace it?"
        );
        assert_eq!(
            text,
            "A file or folder with the same name already exists in the folder \u{201c}Documents\u{201d}. Replacing it will overwrite its current contents."
        );
    }

    #[test]
    fn the_question_has_no_folder_to_name_for_a_file_at_the_root() {
        let (title, text) = replace_question(Path::new("/Untitled.fancy"));
        assert_eq!(
            title,
            "\u{201c}Untitled.fancy\u{201d} already exists. Do you want to replace it?"
        );
        assert_eq!(
            text,
            "A file or folder with the same name already exists. Replacing it will overwrite its current contents."
        );
    }
}
