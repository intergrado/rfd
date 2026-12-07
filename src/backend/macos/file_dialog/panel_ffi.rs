use core::str;
use std::cell::{Cell, OnceCell};
use std::path::Path;
use std::path::PathBuf;

use block2::Block;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSModalResponse, NSOpenPanel, NSPopUpButton, NSSavePanel,
    NSTextField, NSView, NSWindow, NSWindowLevel,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_uniform_type_identifiers::UTType;
use raw_window_handle::RawWindowHandle;

use super::super::{
    message_dialog::Alert,
    modal_future::{AsModal, InnerModal},
    utils::{FocusManager, PolicyManager},
};
use super::save_name::{self, Correction, PanelNaming};
use crate::backend::macos::utils::window_from_raw_window_handle;
use crate::file_dialog::Filter;
use crate::message_dialog::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use crate::FileDialog;

extern "C" {
    pub fn CGShieldingWindowLevel() -> i32;
}

pub struct Panel {
    // Either `NSSavePanel` or the subclass `NSOpenPanel`
    pub(crate) panel: Retained<NSSavePanel>,
    parent: Option<Retained<NSWindow>>,
    _focus_manager: FocusManager,
    _policy_manager: PolicyManager,
    // NSControl.target is an unretained (assign) reference, so this is the
    // only thing keeping the save panel's format-picker handler alive.
    _save_panel_handler: Option<Retained<SavePanelHandler>>,
}

impl AsModal for Panel {
    fn inner_modal(&self) -> &(impl InnerModal + 'static) {
        &*self.panel
    }
}

impl InnerModal for NSSavePanel {
    fn begin_modal(&self, window: &NSWindow, handler: &Block<dyn Fn(NSModalResponse)>) {
        unsafe { self.beginSheetModalForWindow_completionHandler(window, handler) }
    }

    fn run_modal(&self) -> NSModalResponse {
        unsafe { self.runModal() }
    }
}

impl Panel {
    fn as_open_panel(&self) -> Option<&NSOpenPanel> {
        self.panel.downcast_ref::<NSOpenPanel>()
    }

    pub fn new(panel: Retained<NSSavePanel>, parent: Option<&RawWindowHandle>) -> Self {
        let _policy_manager = PolicyManager::new(MainThreadMarker::from(&*panel));

        let _focus_manager = FocusManager::new(MainThreadMarker::from(&*panel));

        panel.setLevel(unsafe { CGShieldingWindowLevel() } as NSWindowLevel);
        Self {
            panel,
            parent: parent.map(window_from_raw_window_handle),
            _focus_manager,
            _policy_manager,
            _save_panel_handler: None,
        }
    }

    pub fn run_modal(&self) -> NSModalResponse {
        if let Some(parent) = self.parent.clone() {
            let completion = block2::StackBlock::new(|_: isize| {});

            unsafe {
                self.panel
                    .beginSheetModalForWindow_completionHandler(&parent, &completion)
            }
        }

        unsafe { self.panel.runModal() }
    }

    pub fn get_result(&self) -> PathBuf {
        unsafe {
            let url = self.panel.URL().unwrap();
            url.path().unwrap().to_string().into()
        }
    }

    /// The file a save panel chose, with the extension of the selected format, or `None` when the
    /// file that name gives it exists and the person does not want to replace it.
    pub fn get_save_result(&self) -> Option<PathBuf> {
        let path = self.get_result();
        let Some(handler) = &self._save_panel_handler else {
            return Some(path);
        };
        let name_field = unsafe { self.panel.nameFieldStringValue() }.to_string();
        match handler.corrected_path(&path, &name_field) {
            Correction::Panels => Some(path),
            Correction::Use(corrected) => Some(corrected),
            // The panel asked about replacing the file it returned, which is not this one
            Correction::Ask(corrected) => self.confirm_replace(&corrected).then_some(corrected),
        }
    }

    /// Asks whether to replace the file at `path`, as the panel does for the file it returned.
    /// Cancel is the default button.
    fn confirm_replace(&self, path: &Path) -> bool {
        let (title, description) = save_name::replace_question(path);
        let dialog = MessageDialog::new()
            .set_level(MessageLevel::Info)
            .set_title(title)
            .set_description(description)
            .set_buttons(MessageButtons::OkCancelCustom(
                "Cancel".to_string(),
                "Replace".to_string(),
            ));
        let mtm = MainThreadMarker::from(&*self.panel);
        matches!(
            Alert::new(dialog, mtm).run(),
            MessageDialogResult::Custom(answer) if answer == "Replace"
        )
    }

    pub fn get_results(&self) -> Vec<PathBuf> {
        unsafe {
            let urls = self.as_open_panel().unwrap().URLs();

            let mut res = Vec::new();
            for url in urls {
                res.push(url.path().unwrap().to_string().into());
            }

            res
        }
    }
}

fn utype_for_extension(ext: &str) -> Option<Retained<UTType>> {
    unsafe { UTType::typeWithFilenameExtension(&NSString::from_str(ext)) }
}

fn utypes(
    extensions: &[String],
    utype: impl Fn(&str) -> Option<Retained<UTType>>,
) -> Retained<NSArray<UTType>> {
    let types: Vec<_> = extensions.iter().filter_map(|ext| utype(ext)).collect();

    NSArray::from_retained_slice(&types)
}

/// A type of our own for `ext`: the one the system gives for `ext` that conforms to a ZIP archive.
/// Where no installed application declares such a type, as for a Visio or a picture type, the
/// system makes a dynamic one, which prefers `ext`. `save_name::panel_naming` checks that it does.
fn own_type_for_extension(ext: &str) -> Option<Retained<UTType>> {
    unsafe {
        let archive = UTType::typeWithIdentifier(&NSString::from_str("public.zip-archive"))?;
        UTType::typeWithFilenameExtension_conformingToType(&NSString::from_str(ext), &archive)
    }
}

fn preferred_extension(utype: Option<Retained<UTType>>) -> Option<String> {
    let preferred = unsafe { utype?.preferredFilenameExtension() };
    preferred.map(|preferred| preferred.to_string())
}

trait PanelExt {
    fn panel(&self) -> &NSSavePanel;

    fn set_can_create_directories(&self, can: bool) {
        unsafe { self.panel().setCanCreateDirectories(can) }
    }

    fn set_shows_hidden_files(&self, show: bool) {
        unsafe { self.panel().setShowsHiddenFiles(show) }
    }

    fn add_filters(&self, opt: &FileDialog) {
        let mut exts: Vec<String> = Vec::new();

        for filter in opt.filters.iter() {
            exts.append(&mut filter.extensions.to_vec());
        }

        let f_raw: Vec<_> = exts.iter().map(|ext| NSString::from_str(ext)).collect();
        let array = NSArray::from_retained_slice(&f_raw);

        unsafe {
            #[allow(deprecated)]
            self.panel().setAllowedFileTypes(Some(&array));
        }
    }

    fn set_path(&self, path: &Path) {
        // directoryURL must point at a directory; a starting file name is
        // applied separately through `setNameFieldStringValue`.
        if let Some(path) = path.to_str() {
            unsafe {
                let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(path), true);
                self.panel().setDirectoryURL(Some(&url));
            }
        }
    }

    fn set_file_name(&self, file_name: &str) {
        unsafe {
            self.panel()
                .setNameFieldStringValue(&NSString::from_str(file_name))
        }
    }

    fn set_title(&self, title: &str) {
        unsafe { self.panel().setMessage(Some(&NSString::from_str(title))) }
    }
}

impl PanelExt for Retained<NSSavePanel> {
    fn panel(&self) -> &NSSavePanel {
        &self
    }
}

impl PanelExt for Retained<NSOpenPanel> {
    fn panel(&self) -> &NSSavePanel {
        &self
    }
}

struct FormatOption {
    // The types the panel is given, see `naming`: none when it is `PanelNaming::Free`
    types: Retained<NSArray<UTType>>,
    // The extensions `types` are for: `extensions`, or their last parts
    typed: Vec<String>,
    extensions: Vec<String>,
    // The extensions the panel may write in place of one of `extensions`, see
    // `save_name::substitute_extensions`
    substitutes: Vec<String>,
    // What the panel is told of the format, see `save_name::panel_naming`. A panel names a file
    // by the type of the extension it finds, and an installed application may declare one that
    // prefers another extension, so a format whose system types do that gets types of our own.
    naming: PanelNaming,
}

impl FormatOption {
    fn new(filter: &Filter) -> Self {
        let systems = |ext: &str| preferred_extension(utype_for_extension(ext));
        let ours = |ext: &str| preferred_extension(own_type_for_extension(ext));
        let naming = save_name::panel_naming(&filter.extensions, systems, ours);
        // For an extension of two parts the types are those of the last parts, which are chosen as
        // the types of any other format are
        let (typed, kind) = match naming {
            PanelNaming::LastPart => {
                let typed = save_name::panel_extensions(&filter.extensions);
                let kind = save_name::panel_naming(&typed, systems, ours);
                (typed, kind)
            }
            _ => (filter.extensions.clone(), naming),
        };
        let types = match kind {
            PanelNaming::Systems => utypes(&typed, utype_for_extension),
            PanelNaming::Ours => utypes(&typed, own_type_for_extension),
            PanelNaming::Free | PanelNaming::LastPart => NSArray::from_retained_slice(&[]),
        };
        Self {
            types,
            typed,
            extensions: filter.extensions.clone(),
            substitutes: save_name::substitute_extensions(&filter.extensions, systems),
            naming,
        }
    }
}

/// What the panel's own settings were before a format changed them.
#[derive(Clone, Copy)]
struct PanelSettings {
    allows_other_file_types: bool,
    extension_hidden: bool,
}

impl PanelSettings {
    fn of(panel: &NSSavePanel) -> Self {
        unsafe {
            Self {
                allows_other_file_types: panel.allowsOtherFileTypes(),
                extension_hidden: panel.isExtensionHidden(),
            }
        }
    }
}

/// Gives the panel what the format needs: its types and, for the system's own, the panel's own
/// settings (`original`). For types of our own, types of the last parts, or none, other file types
/// are allowed, and the extension is shown: a panel that hides the extension takes the type of the
/// name from the extension in the name field, and returns the preferred extension of that type.
fn apply_format(panel: &NSSavePanel, option: &FormatOption, original: PanelSettings) {
    let (other, hidden) = match option.naming {
        PanelNaming::Systems => (original.allows_other_file_types, original.extension_hidden),
        PanelNaming::Ours | PanelNaming::Free | PanelNaming::LastPart => (true, false),
    };
    unsafe {
        panel.setAllowedContentTypes(&option.types);
        panel.setAllowsOtherFileTypes(other);
        panel.setExtensionHidden(hidden);
    }
}

struct SavePanelHandlerIvars {
    panel: Retained<NSSavePanel>,
    options: Vec<FormatOption>,
    // The name the panel was opened with, see `FileDialog::set_file_name`
    file_name: Option<String>,
    // Index in `options` of the selected format
    selected: Cell<usize>,
    // What the panel's settings were before a format changed them
    original: PanelSettings,
    // The line under the format list, when a format has one, see `save_name::format_note`
    note: OnceCell<Retained<NSTextField>>,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = SavePanelHandlerIvars]
    struct SavePanelHandler;

    unsafe impl NSObjectProtocol for SavePanelHandler {}

    impl SavePanelHandler {
        #[unsafe(method(formatChanged:))]
        fn format_changed(&self, sender: &NSPopUpButton) {
            let idx = unsafe { sender.indexOfSelectedItem() };
            if idx < 0 {
                return;
            }

            let ivars = self.ivars();
            let Some(option) = ivars.options.get(idx as usize) else {
                return;
            };
            let previous = ivars.selected.replace(idx as usize);

            // The name is read before the allowed types change, and set after them, so the panel
            // never sees a name whose extension is not allowed.
            let name = unsafe { ivars.panel.nameFieldStringValue() }.to_string();
            let previous = ivars.options.get(previous);
            let replaceable = save_name::replaceable_extensions(
                previous.map_or(&[][..], |previous| &previous.extensions),
                previous.map_or(&[][..], |previous| &previous.substitutes),
                &option.substitutes,
            );
            let renamed = save_name::name_for_format(
                &name,
                &replaceable,
                ivars.file_name.as_deref(),
                &option.extensions,
            );

            apply_format(&ivars.panel, option, ivars.original);

            let shown = save_name::name_to_set(option.naming, &name, renamed);
            if let Some(shown) = &shown {
                unsafe {
                    ivars
                        .panel
                        .setNameFieldStringValue(&NSString::from_str(shown))
                };
            }

            set_current_type(&ivars.panel, option, shown.as_deref().unwrap_or(&name));
            self.show_note(option);
        }
    }
);

/// Sets the panel's current type to the format's own for `name`, see `save_name::current_type`.
/// It is set after the name, which is the order that keeps the name (measured on macOS 26.7.3).
/// Panels before macOS 15 have no current type.
fn set_current_type(panel: &NSSavePanel, option: &FormatOption, name: &str) {
    let Some(index) = save_name::current_type(option.naming, name, &option.typed) else {
        return;
    };
    let Some(utype) = option.types.iter().nth(index) else {
        return;
    };
    if panel.respondsToSelector(sel!(setCurrentContentType:)) {
        panel.setCurrentContentType(Some(&utype));
    }
}

impl SavePanelHandler {
    fn new(
        mtm: MainThreadMarker,
        panel: Retained<NSSavePanel>,
        options: Vec<FormatOption>,
        file_name: Option<String>,
    ) -> Retained<Self> {
        let original = PanelSettings::of(&panel);
        let this = Self::alloc(mtm).set_ivars(SavePanelHandlerIvars {
            panel,
            options,
            file_name,
            selected: Cell::new(0),
            original,
            note: OnceCell::new(),
        });
        unsafe { msg_send![super(this), init] }
    }

    /// Takes the line under the format list, and writes the first format's on it.
    fn set_note(&self, note: Retained<NSTextField>) {
        let ivars = self.ivars();
        // Set once, when the accessory view is built
        let _ = ivars.note.set(note);
        if let Some(first) = ivars.options.first() {
            self.show_note(first);
        }
    }

    /// Writes the format's line under the format list, or hides the line for a format with none.
    fn show_note(&self, option: &FormatOption) {
        let Some(field) = self.ivars().note.get() else {
            return;
        };
        let words = save_name::format_note(&option.extensions);
        field.setStringValue(&NSString::from_str(words.as_deref().unwrap_or("")));
        field.setHidden(words.is_none());
    }

    /// Gives the panel what the first format needs, the one that is selected when it opens.
    fn apply_first_format(&self) {
        let ivars = self.ivars();
        if let Some(first) = ivars.options.first() {
            apply_format(&ivars.panel, first, ivars.original);
        }
    }

    /// What to do with `path`, the file the panel returned: the name `save_name::corrected_name`
    /// gives for it, if it is not the panel's, and whether a file has that name. The panel may not
    /// have kept the extension of the name field, or the name has none. `name_field` is what the
    /// name field holds.
    fn corrected_path(&self, path: &Path, name_field: &str) -> Correction {
        let ivars = self.ivars();
        let Some(option) = ivars.options.get(ivars.selected.get()) else {
            return Correction::Panels;
        };
        let renamed = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| {
                save_name::corrected_name(
                    option.naming,
                    name,
                    name_field,
                    &option.extensions,
                    &option.substitutes,
                )
            })
            .map(|name| path.with_file_name(name));
        save_name::correction(path, renamed, Path::exists)
    }
}

fn build_format_accessory_view(
    mtm: MainThreadMarker,
    filters: &[Filter],
    label_text: &str,
) -> (
    Retained<NSView>,
    Retained<NSPopUpButton>,
    Option<Retained<NSTextField>>,
) {
    // NSSavePanel doesn't add its own padding around the accessory view, so the
    // view's height needs enough slack above/below the controls (once centered)
    // to avoid feeling cramped against the file list and the button row.
    let row_height = 44.0;
    let popup_width = 220.0;
    let popup_height = 25.0;
    // A line under the format list, only when one of the formats has one to show
    let has_note = filters
        .iter()
        .any(|filter| save_name::format_note(&filter.extensions).is_some());
    let note_height = if has_note { 18.0 } else { 0.0 };
    let view_height = row_height + note_height;

    // `labelWithString` already sizes the field to fit, but `sizeToFit` makes that
    // explicit and lets us read back the real (font-metric-based) size below,
    // rather than guessing a pixel width from the string's byte length.
    let label = unsafe { NSTextField::labelWithString(&NSString::from_str(label_text), mtm) };
    unsafe { label.sizeToFit() };
    let label_size = label.frame().size;

    let popup_x = label_size.width + 5.0;

    let view = unsafe {
        NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(popup_x + popup_width, view_height),
            ),
        )
    };
    // Keeps the row centered (rather than pinned to its initial absolute position)
    // if the user resizes the save panel, without stretching it: `ViewWidthSizable`
    // would make NSSavePanel drop the standard margin it gives a fixed-size
    // accessory view, jamming the row against the panel's left edge.
    unsafe {
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinXMargin | NSAutoresizingMaskOptions::ViewMaxXMargin,
        )
    };

    unsafe {
        label.setFrameOrigin(NSPoint::new(
            0.0,
            note_height + (row_height - label_size.height) / 2.0,
        ));
    }

    let popup = unsafe { NSPopUpButton::new(mtm) };
    unsafe {
        popup.setFrame(NSRect::new(
            NSPoint::new(popup_x, note_height + (row_height - popup_height) / 2.0),
            NSSize::new(popup_width, popup_height),
        ))
    };
    for filter in filters {
        unsafe { popup.addItemWithTitle(&NSString::from_str(&filter.name)) };
    }

    unsafe {
        view.addSubview(&label);
        view.addSubview(&popup);
    }

    let note = has_note.then(|| {
        let note = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        // As tall as the "Format:" label, and as wide as the format list it is under
        let origin = NSPoint::new(
            popup_x,
            note_height + (row_height - popup_height) / 2.0 - label_size.height,
        );
        note.setFrame(NSRect::new(
            origin,
            NSSize::new(popup_width, label_size.height),
        ));
        view.addSubview(&note);
        note
    });

    (view, popup, note)
}

impl Panel {
    pub fn build_pick_file(opt: &FileDialog, mtm: MainThreadMarker) -> Self {
        let panel = unsafe { NSOpenPanel::openPanel(mtm) };

        if !opt.filters.is_empty() {
            panel.add_filters(opt);
        }

        if let Some(path) = &opt.starting_directory {
            panel.set_path(path);
        }

        if let Some(file_name) = &opt.file_name {
            panel.set_file_name(file_name);
        }

        if let Some(title) = &opt.title {
            panel.set_title(title);
        }

        if let Some(can) = opt.can_create_directories {
            panel.set_can_create_directories(can);
        }

        if let Some(show) = opt.show_hidden_files {
            panel.set_shows_hidden_files(show);
        }

        unsafe { panel.setCanChooseDirectories(false) };
        unsafe { panel.setCanChooseFiles(true) };

        Self::new(Retained::into_super(panel), opt.parent.as_ref())
    }

    pub fn build_save_file(opt: &FileDialog, mtm: MainThreadMarker) -> Self {
        let panel = unsafe { NSSavePanel::savePanel(mtm) };

        let save_panel_handler = match opt.filters.as_slice() {
            [] => None,
            filters => {
                let options = filters.iter().map(FormatOption::new).collect();
                let handler =
                    SavePanelHandler::new(mtm, panel.clone(), options, opt.file_name.clone());
                handler.apply_first_format();

                if filters.len() > 1 {
                    let label_text = opt.format_label.as_deref().unwrap_or("Format:");
                    let (view, popup, note) = build_format_accessory_view(mtm, filters, label_text);
                    if let Some(note) = note {
                        handler.set_note(note);
                    }

                    unsafe {
                        popup.setTarget(Some(&handler));
                        popup.setAction(Some(sel!(formatChanged:)));
                    }

                    unsafe {
                        popup.selectItemAtIndex(0);
                        panel.setAccessoryView(Some(&view));
                    }
                }

                Some(handler)
            }
        };

        if let Some(path) = &opt.starting_directory {
            panel.set_path(path);
        }

        if let Some(file_name) = &opt.file_name {
            panel.set_file_name(file_name);
        }

        if let Some(title) = &opt.title {
            panel.set_title(title);
        }

        if let Some(can) = opt.can_create_directories {
            panel.set_can_create_directories(can);
        }

        if let Some(show) = opt.show_hidden_files {
            panel.set_shows_hidden_files(show);
        }

        let mut result = Self::new(panel, opt.parent.as_ref());
        result._save_panel_handler = save_panel_handler;
        result
    }

    pub fn build_pick_folder(opt: &FileDialog, mtm: MainThreadMarker) -> Self {
        let panel = unsafe { NSOpenPanel::openPanel(mtm) };

        if let Some(path) = &opt.starting_directory {
            panel.set_path(path);
        }

        if let Some(title) = &opt.title {
            panel.set_title(title);
        }

        let can = opt.can_create_directories.unwrap_or(true);
        panel.set_can_create_directories(can);

        if let Some(show) = opt.show_hidden_files {
            panel.set_shows_hidden_files(show);
        }

        unsafe { panel.setCanChooseDirectories(true) };
        unsafe { panel.setCanChooseFiles(false) };

        Self::new(Retained::into_super(panel), opt.parent.as_ref())
    }

    pub fn build_pick_folders(opt: &FileDialog, mtm: MainThreadMarker) -> Self {
        let panel = unsafe { NSOpenPanel::openPanel(mtm) };

        if let Some(path) = &opt.starting_directory {
            panel.set_path(path);
        }

        if let Some(title) = &opt.title {
            panel.set_title(title);
        }

        let can = opt.can_create_directories.unwrap_or(true);
        panel.set_can_create_directories(can);

        if let Some(show) = opt.show_hidden_files {
            panel.set_shows_hidden_files(show);
        }

        unsafe { panel.setCanChooseDirectories(true) };
        unsafe { panel.setCanChooseFiles(false) };
        unsafe { panel.setAllowsMultipleSelection(true) };

        Self::new(Retained::into_super(panel), opt.parent.as_ref())
    }

    pub fn build_pick_files(opt: &FileDialog, mtm: MainThreadMarker) -> Self {
        let panel = unsafe { NSOpenPanel::openPanel(mtm) };

        if !opt.filters.is_empty() {
            panel.add_filters(opt);
        }

        if let Some(path) = &opt.starting_directory {
            panel.set_path(path);
        }

        if let Some(title) = &opt.title {
            panel.set_title(title);
        }

        if let Some(can) = opt.can_create_directories {
            panel.set_can_create_directories(can);
        }

        if let Some(show) = opt.show_hidden_files {
            panel.set_shows_hidden_files(show);
        }

        unsafe { panel.setCanChooseDirectories(false) };
        unsafe { panel.setCanChooseFiles(true) };
        unsafe { panel.setAllowsMultipleSelection(true) };

        Self::new(Retained::into_super(panel), opt.parent.as_ref())
    }

    pub fn build_pick_file_or_folder(opt: &FileDialog, mtm: MainThreadMarker) -> Self {
        let panel = unsafe { NSOpenPanel::openPanel(mtm) };

        if !opt.filters.is_empty() {
            panel.add_filters(opt);
        }

        if let Some(path) = &opt.starting_directory {
            panel.set_path(path);
        }

        if let Some(title) = &opt.title {
            panel.set_title(title);
        }

        let can = opt.can_create_directories.unwrap_or(true);
        panel.set_can_create_directories(can);

        if let Some(show) = opt.show_hidden_files {
            panel.set_shows_hidden_files(show);
        }

        unsafe { panel.setCanChooseDirectories(true) };
        unsafe { panel.setCanChooseFiles(true) };
        unsafe { panel.setAllowsMultipleSelection(false) };

        Self::new(Retained::into_super(panel), opt.parent.as_ref())
    }

    pub fn build_pick_files_or_folders(opt: &FileDialog, mtm: MainThreadMarker) -> Self {
        let panel = unsafe { NSOpenPanel::openPanel(mtm) };

        if !opt.filters.is_empty() {
            panel.add_filters(opt);
        }

        if let Some(path) = &opt.starting_directory {
            panel.set_path(path);
        }

        if let Some(title) = &opt.title {
            panel.set_title(title);
        }

        let can = opt.can_create_directories.unwrap_or(true);
        panel.set_can_create_directories(can);

        if let Some(show) = opt.show_hidden_files {
            panel.set_shows_hidden_files(show);
        }

        unsafe { panel.setCanChooseDirectories(true) };
        unsafe { panel.setCanChooseFiles(true) };
        unsafe { panel.setAllowsMultipleSelection(true) };

        Self::new(Retained::into_super(panel), opt.parent.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naming(extensions: &[&str]) -> PanelNaming {
        FormatOption::new(&Filter {
            name: "Format".to_string(),
            extensions: extensions.iter().map(|ext| ext.to_string()).collect(),
        })
        .naming
    }

    fn exact(extensions: &[&str]) -> bool {
        naming(extensions) == PanelNaming::Systems
    }

    /// The types the system itself declares for these extensions prefer them.
    #[test]
    fn formats_of_the_systems_own_types_are_exact() {
        assert!(exact(&["png"]));
        assert!(exact(&["pdf"]));
    }

    /// No system has a type of two parts: the panel is given the type of the last part.
    #[test]
    fn a_format_of_two_parts_gets_the_type_of_its_last_part() {
        for (extensions, last) in [(&["drawio.svg"][..], "svg"), (&["drawio.png"][..], "png")] {
            let option = FormatOption::new(&Filter {
                name: "Format".to_string(),
                extensions: extensions.iter().map(|ext| ext.to_string()).collect(),
            });
            assert_eq!(option.naming, PanelNaming::LastPart, "{extensions:?}");
            let preferred = option
                .types
                .iter()
                .map(|utype| preferred_extension(Some(utype)))
                .collect::<Vec<_>>();
            assert_eq!(preferred, [Some(last.to_string())], "{extensions:?}");
        }
    }

    #[test]
    fn a_format_that_accepts_any_name_is_not_exact() {
        assert!(!exact(&["*"]));
        assert!(!exact(&[""]));
        assert!(!exact(&[]));
    }

    /// Whatever the installed applications declare, a Visio or a picture format gets types, and
    /// our own type prefers the extension it was made for.
    #[test]
    fn a_format_gets_types_that_prefer_its_extensions() {
        for extensions in [&["vsdx"][..], &["jpg"][..], &["jpg", "jpeg"][..]] {
            assert_ne!(naming(extensions), PanelNaming::Free, "{extensions:?}");
        }
        assert_eq!(
            preferred_extension(own_type_for_extension("vsdx")),
            Some("vsdx".to_string())
        );
    }
}
