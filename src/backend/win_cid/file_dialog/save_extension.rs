//! Applies the file type selected in a save dialog to the extension of the returned path.

use std::path::{Path, PathBuf};

use crate::compound_extension;

/// The path with the first extension of the file type that was selected in the save dialog, or
/// `None` when the path should stay as the dialog returned it.
///
/// - `path` is what the dialog returned.
/// - `file_name` is the name the dialog was opened with (`FileDialog::set_file_name`).
/// - `extensions` holds the extensions of the selected file type.
/// - `known` holds the extensions of every file type, of which those of two parts (`drawio.svg`)
///   are taken as one.
///
/// An extension the user typed is kept: the path only changes when it has no extension, or still
/// has the extension of `file_name` and that extension is not one of the file type's. An extension
/// the file type lists is kept whatever its case. A file type whose first extension is `*` or empty
/// accepts any name, so it never changes one.
fn with_chosen_extension(
    path: &Path,
    file_name: Option<&str>,
    extensions: &[String],
    known: &[String],
) -> Option<PathBuf> {
    let new_ext = extensions
        .first()
        .map(String::as_str)
        .filter(|ext| !ext.is_empty() && *ext != "*")?;
    let name = path.file_name()?;

    let compound = name
        .to_str()
        .and_then(|name| compound_extension::split(name, known));
    let (ext, renamed) = match compound {
        Some((stem, ext)) => (
            ext.to_string(),
            path.with_file_name(format!("{stem}.{new_ext}")),
        ),
        None => {
            let Some(ext) = extension(path) else {
                return Some(path.with_extension(new_ext));
            };
            (ext, path.with_extension(new_ext))
        }
    };
    if extensions
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(&ext))
    {
        return None;
    }
    let file_name = file_name?;
    let suggested = compound_extension::split(file_name, known)
        .map(|(_, suggested)| suggested.to_string())
        .or_else(|| extension(Path::new(file_name)))?;
    suggested.eq_ignore_ascii_case(&ext).then_some(renamed)
}

/// Like `with_chosen_extension`, for the file type the dialog reports by its `index`. That is the
/// 1-based position of the type in `file_types`, the extensions of the types the dialog was given.
/// An index that names no type changes nothing.
pub(super) fn with_selected_file_type<'a>(
    path: &Path,
    file_name: Option<&str>,
    file_types: impl IntoIterator<Item = &'a [String]>,
    index: Option<u32>,
) -> Option<PathBuf> {
    let position = usize::try_from(index?.checked_sub(1)?).ok()?;
    let file_types: Vec<&[String]> = file_types.into_iter().collect();
    let extensions = *file_types.get(position)?;
    let known = file_types.concat();
    with_chosen_extension(path, file_name, extensions, &known)
}

/// The name to show in a save dialog once the user has selected another file type, or `None` when
/// the name the dialog shows should stay.
///
/// - `name` is what the name field holds when the dialog reports the change.
/// - `suggested` is the name the dialog was opened with (`FileDialog::set_file_name`).
/// - `file_types` holds the extensions of the types the dialog was given.
/// - `previous` and `selected` are the 1-based indexes of the type selected until now and of the
///   one that has just been selected. A `previous` that names no type is taken as unknown.
///
/// The name ends with the whole first extension of the selected type, or with another one that the
/// type lists, as written, once it ends with one. The Windows dialog changes the name itself on a
/// switch, and it knows an extension only as the part after the last dot: from `x.drawio.svg` it
/// shows `x.drawio.vsdx`, and from that `x.drawio.drawio`, so the parts pile up. `name` may come
/// changed by the dialog or not. Here the extension the name had for the previous type, or as the
/// suggested name, goes as a whole:
///
/// - when the name ends with an extension of the selected type, what comes before it loses the
///   previous type's or the suggested name's extension that the dialog left in front of it, whole
///   (the dialog added the new one after it) or without its last part (the dialog put the new one
///   in place of that part);
/// - else the name has not been changed yet, and gets the first extension of the selected type in
///   place of its own when that is the previous type's or the suggested name's, or when it has
///   none.
///
/// An extension the person typed, which neither type lists, is kept, as `with_chosen_extension`
/// keeps it in the returned path. A type whose first extension is `*` or empty accepts any name,
/// so it never changes one.
pub(super) fn name_for_selected_file_type<'a>(
    name: &str,
    suggested: Option<&str>,
    file_types: impl IntoIterator<Item = &'a [String]>,
    previous: u32,
    selected: u32,
) -> Option<String> {
    if previous == selected || name.trim().is_empty() {
        return None;
    }
    let file_types: Vec<&[String]> = file_types.into_iter().collect();
    let type_at = |index: u32| -> Option<&[String]> {
        let position = usize::try_from(index.checked_sub(1)?).ok()?;
        file_types.get(position).copied()
    };
    let extensions = type_at(selected)?;
    let new_ext = extensions
        .first()
        .map(String::as_str)
        .filter(|ext| is_named(ext))?;
    let known: Vec<String> = file_types
        .concat()
        .into_iter()
        .filter(|ext| is_named(ext))
        .collect();

    // The extensions that are not the person's own: the previous type's and the suggested name's
    let mut ours: Vec<&str> = type_at(previous)
        .unwrap_or_default()
        .iter()
        .map(String::as_str)
        .filter(|ext| is_named(ext))
        .collect();
    if let Some((_, ext)) = suggested.and_then(|suggested| split_name(suggested, &known)) {
        ours.push(ext);
    }
    let is_ours = |ext: &str| ours.iter().any(|our| our.eq_ignore_ascii_case(ext));

    let renamed = match ends_with_extension(name, extensions) {
        Some((before, ext)) => {
            let stem = match split_name(before, &known) {
                Some((stem, left)) if is_ours(left) => stem,
                _ => without_first_parts(before, &ours).unwrap_or(before),
            };
            format!("{stem}.{ext}")
        }
        None => match split_name(name, &known) {
            Some((stem, ext)) if is_ours(ext) => format!("{stem}.{new_ext}"),
            Some(_) => return None,
            None => {
                let stem = name.trim_end_matches('.');
                if stem.is_empty() {
                    return None;
                }
                format!("{stem}.{new_ext}")
            }
        },
    };
    (renamed != name).then_some(renamed)
}

/// Whether an extension names one: `*` and an empty one accept any name.
fn is_named(ext: &str) -> bool {
    !ext.is_empty() && ext != "*"
}

/// The part of `name` before the longest of `extensions` it ends with, whatever its case, and that
/// extension as the name writes it. `None` when it ends with none, or is nothing but one.
fn ends_with_extension<'name>(
    name: &'name str,
    extensions: &[String],
) -> Option<(&'name str, &'name str)> {
    extensions
        .iter()
        .filter(|ext| is_named(ext))
        .filter_map(|ext| {
            let at = name.len().checked_sub(ext.len())?;
            let before = name
                .get(..at)?
                .strip_suffix('.')
                .filter(|before| !before.trim_end_matches('.').is_empty())?;
            let written = name.get(at..)?;
            written
                .eq_ignore_ascii_case(ext)
                .then_some((before, written))
        })
        .max_by_key(|(_, written)| written.len())
}

/// `name` without the first parts of one of `extensions` of two or more parts (all of it but its
/// last part), when it ends with them: what is left when the dialog has put another extension in
/// place of the last part only.
fn without_first_parts<'name>(name: &'name str, extensions: &[&str]) -> Option<&'name str> {
    extensions
        .iter()
        .filter(|ext| compound_extension::is_compound(ext))
        .filter_map(|ext| {
            let first_parts = ext.rsplit_once('.')?.0;
            let at = name.len().checked_sub(first_parts.len())?;
            let stem = name
                .get(..at)?
                .strip_suffix('.')
                .filter(|stem| !stem.is_empty())?;
            name.get(at..)?
                .eq_ignore_ascii_case(first_parts)
                .then_some(stem)
        })
        .min_by_key(|stem| stem.len())
}

/// The part of `name` before its extension, and the extension: the longest of `known` of two or
/// more parts that it ends with, else what follows its last dot. A leading dot does not start an
/// extension (`.plan` has none), and neither does a dot at the end.
fn split_name<'name>(name: &'name str, known: &[String]) -> Option<(&'name str, &'name str)> {
    compound_extension::split(name, known).or_else(|| {
        name.rsplit_once('.')
            .filter(|(stem, ext)| !stem.is_empty() && !ext.is_empty())
    })
}

/// The extension of `path`, unless it is empty (`name.` has none)
fn extension(path: &Path) -> Option<String> {
    path.extension()
        .map(|ext| ext.to_string_lossy().into_owned())
        .filter(|ext| !ext.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exts(list: &[&str]) -> Vec<String> {
        list.iter().map(|ext| ext.to_string()).collect()
    }

    fn renamed(path: &str, file_name: Option<&str>, extensions: &[&str]) -> Option<PathBuf> {
        let extensions = exts(extensions);
        with_chosen_extension(Path::new(path), file_name, &extensions, &extensions)
    }

    #[test]
    fn the_suggested_extension_is_replaced() {
        assert_eq!(
            renamed("/a/Untitled.psd", Some("Untitled.psd"), &["png"]),
            Some(PathBuf::from("/a/Untitled.png"))
        );
        // The user renamed the file but kept the suggested extension
        assert_eq!(
            renamed("/a/cat.psd", Some("Untitled.psd"), &["png"]),
            Some(PathBuf::from("/a/cat.png"))
        );
        assert_eq!(
            renamed("/a/Untitled.PSD", Some("Untitled.psd"), &["png"]),
            Some(PathBuf::from("/a/Untitled.png"))
        );
        assert_eq!(
            renamed("/a/x.png.psd", Some("x.png.psd"), &["png"]),
            Some(PathBuf::from("/a/x.png.png"))
        );
    }

    #[test]
    fn a_typed_extension_is_kept() {
        assert_eq!(
            renamed("/a/Untitled.png", Some("Untitled.psd"), &["psd", "psb"]),
            None
        );
        // Without a suggested name there is nothing to tell a typed extension from
        assert_eq!(renamed("/a/Untitled.png", None, &["psd", "psb"]), None);
    }

    #[test]
    fn an_extension_the_file_type_lists_is_kept() {
        assert_eq!(
            renamed("/a/Untitled.psd", Some("Untitled.psd"), &["psd", "psb"]),
            None
        );
        assert_eq!(
            renamed("/a/Untitled.psb", Some("Untitled.psd"), &["psd", "psb"]),
            None
        );
        assert_eq!(
            renamed("/a/Untitled.PSB", Some("Untitled.psd"), &["psd", "psb"]),
            None
        );
    }

    #[test]
    fn a_missing_extension_is_added() {
        assert_eq!(
            renamed("/a/Untitled", Some("Untitled.psd"), &["psd", "psb"]),
            Some(PathBuf::from("/a/Untitled.psd"))
        );
        assert_eq!(
            renamed("/a/Untitled", None, &["psd", "psb"]),
            Some(PathBuf::from("/a/Untitled.psd"))
        );
        // A dot with nothing after it is not an extension
        assert_eq!(
            renamed("/a/Untitled.", None, &["png"]),
            Some(PathBuf::from("/a/Untitled.png"))
        );
    }

    #[test]
    fn a_file_type_without_an_extension_changes_nothing() {
        for any in [&["*"][..], &[""][..], &[][..]] {
            assert_eq!(renamed("/a/Untitled.psd", Some("Untitled.psd"), any), None);
            assert_eq!(renamed("/a/Untitled", None, any), None);
        }
        // Only the first extension decides
        assert_eq!(renamed("/a/Untitled", None, &["*", "png"]), None);
    }

    #[test]
    fn an_extension_of_two_parts_is_replaced_and_kept_as_one() {
        let types = [
            exts(&["drawio"]),
            exts(&["drawio.svg"]),
            exts(&["drawio.png"]),
            exts(&["vsdx"]),
        ];
        // `index` is 1-based
        let selected = |path: &str, file_name: &str, index: u32| {
            with_selected_file_type(
                Path::new(path),
                Some(file_name),
                types.iter().map(Vec::as_slice),
                Some(index),
            )
        };
        let to = |path: &str| Some(PathBuf::from(path));
        // Kept as it is, not written twice
        assert_eq!(selected("/a/x.drawio.svg", "x.drawio.svg", 2), None);
        // The whole of it goes, whatever the case
        assert_eq!(
            selected("/a/x.drawio.svg", "x.drawio.svg", 3),
            to("/a/x.drawio.png")
        );
        assert_eq!(
            selected("/a/x.Drawio.SVG", "x.drawio.svg", 4),
            to("/a/x.vsdx")
        );
        assert_eq!(
            selected("/a/x.drawio.svg", "x.drawio.svg", 1),
            to("/a/x.drawio")
        );
        // The suggested name's one part gives way to two
        assert_eq!(
            selected("/a/x.drawio", "x.drawio", 2),
            to("/a/x.drawio.svg")
        );
        // A name the person typed, which is not the suggested one's extension, stays
        assert_eq!(selected("/a/y.drawio.svg", "x.vsdx", 1), None);
    }

    #[test]
    fn the_file_type_is_found_by_its_one_based_index() {
        let types = [
            exts(&["psd", "psb"]),
            exts(&["png"]),
            exts(&["jpg", "jpeg"]),
        ];
        let selected = |index| {
            with_selected_file_type(
                Path::new("/a/Untitled.psd"),
                Some("Untitled.psd"),
                types.iter().map(Vec::as_slice),
                index,
            )
        };
        // The type the name already has is kept
        assert_eq!(selected(Some(1)), None);
        assert_eq!(selected(Some(2)), Some(PathBuf::from("/a/Untitled.png")));
        assert_eq!(selected(Some(3)), Some(PathBuf::from("/a/Untitled.jpg")));
    }

    #[test]
    fn an_index_that_names_no_file_type_changes_nothing() {
        let types = [exts(&["png"]), exts(&["jpg"])];
        for index in [None, Some(0), Some(3), Some(u32::MAX)] {
            assert_eq!(
                with_selected_file_type(
                    Path::new("/a/Untitled.psd"),
                    Some("Untitled.psd"),
                    types.iter().map(Vec::as_slice),
                    index,
                ),
                None
            );
        }
        // A dialog with no file types has none to select
        assert_eq!(
            with_selected_file_type(
                Path::new("/a/Untitled.psd"),
                Some("Untitled.psd"),
                std::iter::empty(),
                Some(1),
            ),
            None
        );
    }

    /// The file types of a drawing program's Save As, in the order it gives them (1-based).
    const DRAWING: u32 = 1;
    const VISIO: [u32; 6] = [2, 3, 4, 5, 6, 7];
    const DRAWIO: u32 = 8;
    const DRAWIO_SVG: u32 = 9;
    const DRAWIO_PNG: u32 = 10;
    const ALL_FILES: u32 = 11;

    fn drawing_types() -> Vec<Vec<String>> {
        [
            "diacraft",
            "vsdx",
            "vsdm",
            "vssx",
            "vssm",
            "vstx",
            "vstm",
            "drawio",
            "drawio.svg",
            "drawio.png",
            "*",
        ]
        .iter()
        .map(|ext| exts(&[ext]))
        .collect()
    }

    /// What the name field should show after a switch from type `previous` to type `selected`,
    /// when it holds `name` as the dialog reports the switch.
    fn switched(name: &str, suggested: &str, previous: u32, selected: u32) -> Option<String> {
        let types = drawing_types();
        name_for_selected_file_type(
            name,
            Some(suggested),
            types.iter().map(Vec::as_slice),
            previous,
            selected,
        )
    }

    /// What the Windows 11 dialog itself does to the name field on a switch, as seen on screen: when
    /// the name matches the previous type, its last part (the part after its last dot) gives way to
    /// the whole first extension of the selected type; any other name gets that extension added.
    fn dialog_switch(name: &str, previous: u32, selected: u32) -> String {
        let types = drawing_types();
        let previous = &types[previous as usize - 1][0];
        let selected = &types[selected as usize - 1][0];
        let lower = name.to_ascii_lowercase();
        let base = match lower.strip_suffix(previous.as_str()) {
            Some(rest) if rest.ends_with('.') => name.rsplit_once('.').unwrap().0,
            _ => name,
        };
        format!("{base}.{selected}")
    }

    #[test]
    fn dialog_switch_matches_what_the_windows_dialog_showed() {
        // The model of the dialog's own change, against the field contents the tester read
        assert_eq!(
            dialog_switch("freeze-026.drawio.svg", DRAWIO_SVG, VISIO[0]),
            "freeze-026.drawio.vsdx"
        );
        assert_eq!(
            dialog_switch("typed.drawio.svg", DRAWIO_SVG, DRAWIO),
            "typed.drawio.drawio"
        );
        assert_eq!(
            dialog_switch("typed.drawio.drawio", DRAWIO, DRAWIO_PNG),
            "typed.drawio.drawio.png"
        );
        assert_eq!(
            dialog_switch("typed.drawio.drawio.png", DRAWIO_PNG, VISIO[0]),
            "typed.drawio.drawio.vsdx"
        );
        assert_eq!(
            dialog_switch("typed.drawio.svg", DRAWIO_SVG, DRAWING),
            "typed.drawio.diacraft"
        );
        assert_eq!(
            dialog_switch("freeze-026.drawio", DRAWIO, DRAWIO_SVG),
            "freeze-026.drawio.svg"
        );
    }

    #[test]
    fn a_switch_from_two_parts_leaves_none_of_them() {
        let to = |name: &str| Some(name.to_string());
        // The field as the tester read it after the switch
        assert_eq!(
            switched(
                "freeze-026.drawio.vsdx",
                "freeze-026.drawio.svg",
                DRAWIO_SVG,
                VISIO[0]
            ),
            to("freeze-026.vsdx")
        );
        for (index, ext) in VISIO
            .into_iter()
            .zip(["vsdx", "vsdm", "vssx", "vssm", "vstx", "vstm"])
        {
            assert_eq!(
                switched(
                    &format!("typed.drawio.{ext}"),
                    "typed.drawio.svg",
                    DRAWIO_SVG,
                    index
                ),
                Some(format!("typed.{ext}"))
            );
        }
        assert_eq!(
            switched(
                "typed.drawio.drawio",
                "typed.drawio.svg",
                DRAWIO_SVG,
                DRAWIO
            ),
            to("typed.drawio")
        );
        assert_eq!(
            switched(
                "typed.drawio.diacraft",
                "typed.drawio.svg",
                DRAWIO_SVG,
                DRAWING
            ),
            to("typed.diacraft")
        );
        assert_eq!(
            switched(
                "typed.drawio.drawio.svg",
                "typed.drawio.png",
                DRAWIO_PNG,
                DRAWIO_SVG
            ),
            to("typed.drawio.svg")
        );
        // Whatever the case of the name
        assert_eq!(
            switched(
                "typed.DrawIO.vsdx",
                "typed.drawio.svg",
                DRAWIO_SVG,
                VISIO[0]
            ),
            to("typed.vsdx")
        );
    }

    #[test]
    fn a_name_the_dialog_has_not_changed_yet_gets_the_whole_extension() {
        let to = |name: &str| Some(name.to_string());
        assert_eq!(
            switched("typed.drawio.svg", "typed.drawio.svg", DRAWIO_SVG, VISIO[0]),
            to("typed.vsdx")
        );
        assert_eq!(
            switched("typed.drawio.svg", "typed.drawio.svg", DRAWIO_SVG, DRAWIO),
            to("typed.drawio")
        );
        assert_eq!(
            switched("typed.vsdx", "typed.drawio.svg", VISIO[0], DRAWIO_PNG),
            to("typed.drawio.png")
        );
        // A name without an extension gets one
        assert_eq!(
            switched("typed", "typed.drawio.svg", DRAWIO_SVG, VISIO[0]),
            to("typed.vsdx")
        );
    }

    #[test]
    fn a_name_that_already_ends_in_the_whole_extension_stays() {
        // From one part to two: the dialog got these right
        assert_eq!(
            switched(
                "freeze-026.drawio.svg",
                "freeze-026.drawio",
                DRAWIO,
                DRAWIO_SVG
            ),
            None
        );
        assert_eq!(
            switched(
                "freeze-026.drawio.png",
                "freeze-026.drawio",
                DRAWIO,
                DRAWIO_PNG
            ),
            None
        );
        assert_eq!(
            switched("typed.vsdm", "typed.vsdx", VISIO[0], VISIO[1]),
            None
        );
        // The dialog reports the type it opened with: nothing has changed
        assert_eq!(
            switched(
                "typed.drawio.svg",
                "typed.drawio.svg",
                DRAWIO_SVG,
                DRAWIO_SVG
            ),
            None
        );
    }

    #[test]
    fn switches_one_after_another_never_pile_up() {
        let mut name = "typed.drawio.svg".to_string();
        let mut previous = DRAWIO_SVG;
        let sequence = [
            DRAWIO, DRAWIO_PNG, VISIO[0], DRAWIO_SVG, DRAWING, DRAWIO_PNG, DRAWIO_SVG, VISIO[5],
            DRAWIO, DRAWIO_SVG, DRAWIO_PNG, DRAWIO, VISIO[2], DRAWING, DRAWIO_SVG,
        ];
        let types = drawing_types();
        for selected in sequence {
            // The dialog changes the field, then reports the switch
            let shown = dialog_switch(&name, previous, selected);
            name = switched(&shown, "typed.drawio.svg", previous, selected).unwrap_or(shown);
            let ext = &types[selected as usize - 1][0];
            assert_eq!(name, format!("typed.{ext}"), "after a switch to {ext}");
            previous = selected;
        }
    }

    #[test]
    fn an_extension_of_the_persons_own_stays() {
        // Typed over the suggested name, with an extension no file type lists
        assert_eq!(
            switched("notes.txt", "typed.drawio.svg", DRAWIO_SVG, VISIO[0]),
            None
        );
        // ... and after the dialog has added the selected type's
        assert_eq!(
            switched("notes.txt.vsdx", "typed.drawio.svg", DRAWIO_SVG, VISIO[0]),
            None
        );
        // An extension of the selected type that the person typed is kept as written
        assert_eq!(
            switched("notes.VSDX", "typed.drawio.svg", DRAWIO_SVG, VISIO[0]),
            None
        );
    }

    #[test]
    fn a_type_that_accepts_any_name_changes_none() {
        assert_eq!(
            switched(
                "typed.drawio.svg",
                "typed.drawio.svg",
                DRAWIO_SVG,
                ALL_FILES
            ),
            None
        );
        assert_eq!(
            switched("typed.drawio.*", "typed.drawio.svg", DRAWIO_SVG, ALL_FILES),
            None
        );
        // From it, the suggested name's extension still gives way to the selected type's, which
        // the dialog added after it
        assert_eq!(
            switched(
                "typed.drawio.svg.vsdx",
                "typed.drawio.svg",
                ALL_FILES,
                VISIO[0]
            ),
            Some("typed.vsdx".to_string())
        );
    }

    #[test]
    fn an_index_that_names_no_file_type_changes_no_name() {
        for (previous, selected) in [(DRAWIO_SVG, 0), (DRAWIO_SVG, 12), (DRAWIO_SVG, u32::MAX)] {
            assert_eq!(
                switched("typed.drawio.svg", "typed.drawio.svg", previous, selected),
                None
            );
        }
        // An unknown previous type: the suggested name's extension still goes
        assert_eq!(
            switched("typed.drawio.vsdx", "typed.drawio.svg", 0, VISIO[0]),
            Some("typed.vsdx".to_string())
        );
        assert_eq!(
            switched("typed.drawio.svg", "typed.drawio.svg", 0, VISIO[0]),
            Some("typed.vsdx".to_string())
        );
        // Nothing to name
        assert_eq!(switched("", "typed.drawio.svg", DRAWIO_SVG, VISIO[0]), None);
        assert_eq!(
            switched("  ", "typed.drawio.svg", DRAWIO_SVG, VISIO[0]),
            None
        );
    }

    #[test]
    fn a_path_without_a_file_name_stays() {
        assert_eq!(renamed("", None, &["png"]), None);
        assert_eq!(renamed("/", None, &["png"]), None);
    }
}
