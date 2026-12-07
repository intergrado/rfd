//! Keeps the extension of the name in a save dialog in step with the selected file type.
//!
//! On a switch of file type the dialog changes the name itself, and it knows an extension only as
//! the part after the last dot: from `x.drawio.svg` it shows `x.drawio.vsdx`. An event sink that the
//! dialog calls on each switch sets the name `save_extension::name_for_selected_file_type` gives.
//! That takes the name as the sink reads it, changed by the dialog or not yet; the dialog is
//! expected to change it before it calls the sink, as `OnTypeChange` reports a change made.

use std::cell::Cell;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{fence, AtomicU32, Ordering};

use windows_sys::core::{GUID, HRESULT, PWSTR};
use windows_sys::Win32::Foundation::{E_NOINTERFACE, E_NOTIMPL, E_POINTER, S_OK};
use windows_sys::Win32::System::Com::CoTaskMemFree;

use super::super::utils::str_to_vec_u16;
use super::com::{IFileDialogV, Interface};
use super::save_extension;

const IUNKNOWN_IID: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const FILE_DIALOG_EVENTS_IID: GUID = GUID::from_u128(0x973510db_7d7f_452b_8975_74a85828d354);

/// <https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-ifiledialogevents>
#[repr(C)]
struct IFileDialogEventsV {
    query_interface: unsafe extern "system" fn(
        this: *mut c_void,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT,
    add_ref: unsafe extern "system" fn(this: *mut c_void) -> u32,
    release: unsafe extern "system" fn(this: *mut c_void) -> u32,
    on_file_ok: unsafe extern "system" fn(this: *mut c_void, pfd: *mut c_void) -> HRESULT,
    on_folder_changing: unsafe extern "system" fn(
        this: *mut c_void,
        pfd: *mut c_void,
        psi_folder: *mut c_void,
    ) -> HRESULT,
    on_folder_change: unsafe extern "system" fn(this: *mut c_void, pfd: *mut c_void) -> HRESULT,
    on_selection_change: unsafe extern "system" fn(this: *mut c_void, pfd: *mut c_void) -> HRESULT,
    on_share_violation: unsafe extern "system" fn(
        this: *mut c_void,
        pfd: *mut c_void,
        psi: *mut c_void,
        presponse: *mut c_void,
    ) -> HRESULT,
    on_type_change: unsafe extern "system" fn(this: *mut c_void, pfd: *mut c_void) -> HRESULT,
    on_overwrite: unsafe extern "system" fn(
        this: *mut c_void,
        pfd: *mut c_void,
        psi: *mut c_void,
        presponse: *mut c_void,
    ) -> HRESULT,
}

static VTABLE: IFileDialogEventsV = IFileDialogEventsV {
    query_interface,
    add_ref,
    release,
    on_file_ok: accept,
    on_folder_changing: accept_folder,
    on_folder_change: accept,
    on_selection_change: accept,
    on_share_violation: by_default,
    on_type_change,
    on_overwrite: by_default,
};

/// The event sink. The dialog holds it from `Advise` until `Unadvise`, and calls it on the thread
/// that shows the dialog.
#[repr(C)]
pub(super) struct TypeChangeEvents {
    vtable: *const IFileDialogEventsV,
    references: AtomicU32,
    /// The extensions of the file types the dialog was given
    file_types: Vec<Vec<String>>,
    /// The name the dialog was opened with
    suggested: Option<String>,
    /// The 1-based index of the file type selected until now
    selected: Cell<u32>,
}

impl TypeChangeEvents {
    /// A new sink, as the pointer the dialog's `Advise` takes, with one reference, which the caller
    /// releases with [`release_sink`]. `selected` is the file type the dialog opens with.
    pub(super) fn create(
        file_types: Vec<Vec<String>>,
        suggested: Option<String>,
        selected: u32,
    ) -> *mut c_void {
        Box::into_raw(Box::new(Self {
            vtable: &VTABLE,
            references: AtomicU32::new(1),
            file_types,
            suggested,
            selected: Cell::new(selected),
        }))
        .cast()
    }

    /// Sets the name the selected file type gives, see the module's notes.
    ///
    /// # Safety
    ///
    /// `pfd` is the dialog that calls the sink.
    unsafe fn type_changed(&self, pfd: *mut c_void) {
        if pfd.is_null() {
            return;
        }
        let dialog = unsafe { (*pfd.cast::<Interface<IFileDialogV>>()).vtbl() };
        let mut index = 0;
        if unsafe { (dialog.GetFileTypeIndex)(pfd, &mut index) } < 0 {
            return;
        }
        let previous = self.selected.replace(index);
        let Some(name) = (unsafe { file_name(pfd, dialog) }) else {
            return;
        };
        let Some(renamed) = save_extension::name_for_selected_file_type(
            &name,
            self.suggested.as_deref(),
            self.file_types.iter().map(Vec::as_slice),
            previous,
            index,
        ) else {
            return;
        };
        let wide = str_to_vec_u16(&renamed);
        unsafe { (dialog.SetFileName)(pfd, wide.as_ptr()) };
    }
}

/// What the name field holds, or `None` when it can't be read as text.
///
/// # Safety
///
/// `pfd` is a dialog whose interface is `dialog`.
unsafe fn file_name(pfd: *mut c_void, dialog: &IFileDialogV) -> Option<String> {
    let mut name: PWSTR = std::ptr::null_mut();
    if unsafe { (dialog.GetFileName)(pfd, &mut name) } < 0 || name.is_null() {
        return None;
    }
    let mut end = name;
    // SAFETY: the dialog gives a string that ends with a zero
    unsafe {
        while *end != 0 {
            end = end.add(1);
        }
    }
    let text = unsafe { std::slice::from_raw_parts(name, end.offset_from(name) as usize) };
    let text = String::from_utf16(text).ok();
    unsafe { CoTaskMemFree(name.cast()) };
    text
}

/// Releases the reference [`TypeChangeEvents::create`] gave.
///
/// # Safety
///
/// `sink` is what `create` returned, and this is called once for it.
pub(super) unsafe fn release_sink(sink: *mut c_void) {
    unsafe { release(sink) };
}

fn same_guid(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

unsafe extern "system" fn query_interface(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    let known = !riid.is_null() && {
        let riid = unsafe { &*riid };
        same_guid(riid, &IUNKNOWN_IID) || same_guid(riid, &FILE_DIALOG_EVENTS_IID)
    };
    if known {
        unsafe {
            add_ref(this);
            *ppv = this;
        }
        S_OK
    } else {
        unsafe { *ppv = std::ptr::null_mut() };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
    let sink = unsafe { &*this.cast::<TypeChangeEvents>() };
    sink.references.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn release(this: *mut c_void) -> u32 {
    let left = {
        let sink = unsafe { &*this.cast::<TypeChangeEvents>() };
        sink.references.fetch_sub(1, Ordering::Release) - 1
    };
    if left == 0 {
        fence(Ordering::Acquire);
        drop(unsafe { Box::from_raw(this.cast::<TypeChangeEvents>()) });
    }
    left
}

unsafe extern "system" fn accept(_this: *mut c_void, _pfd: *mut c_void) -> HRESULT {
    S_OK
}

unsafe extern "system" fn accept_folder(
    _this: *mut c_void,
    _pfd: *mut c_void,
    _psi_folder: *mut c_void,
) -> HRESULT {
    S_OK
}

/// The dialog does what it does by default.
unsafe extern "system" fn by_default(
    _this: *mut c_void,
    _pfd: *mut c_void,
    _psi: *mut c_void,
    _presponse: *mut c_void,
) -> HRESULT {
    E_NOTIMPL
}

unsafe extern "system" fn on_type_change(this: *mut c_void, pfd: *mut c_void) -> HRESULT {
    // A panic must not unwind into the dialog
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        (*this.cast::<TypeChangeEvents>()).type_changed(pfd)
    }));
    S_OK
}
