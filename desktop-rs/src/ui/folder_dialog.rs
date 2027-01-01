//! The folder dialog of Windows, for several folders. It has a bug: with more than one folder selected,
//! Enter ends in "The folder name is not valid", whatever they are called. Only the button takes them
//! all, so Enter presses it here. No option of the dialog helps, not even `FOS_NOVALIDATE`.

use std::cell::RefCell;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::core::{Interface, Result};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
};
use windows::Win32::System::Ole::IOleWindow;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, VK_RETURN};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetClassNameW, GetDlgItem, GetParent, PostMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, BM_CLICK, IDOK, MSG, PM_REMOVE, WH_GETMESSAGE, WM_KEYDOWN, WM_NULL,
};

thread_local! {
    static OPEN: RefCell<Option<IFileOpenDialog>> = const { RefCell::new(None) };
}

/// Lets the user choose folders. None when nothing was chosen.
pub fn pick_folders() -> Option<Vec<PathBuf>> {
    unsafe {
        // Fails when the thread already uses COM in another way, which is fine for the dialog.
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let picked = show();
        if com.is_ok() {
            CoUninitialize();
        }
        picked.ok().filter(|folders| !folders.is_empty())
    }
}

unsafe fn show() -> Result<Vec<PathBuf>> {
    let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
    let options = dialog.GetOptions()?;
    dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_ALLOWMULTISELECT | FOS_FORCEFILESYSTEM)?;
    OPEN.set(Some(dialog.clone()));
    let hook = SetWindowsHookExW(WH_GETMESSAGE, Some(on_message), None, GetCurrentThreadId());
    let shown = dialog.Show(None);
    if let Ok(hook) = hook {
        let _ = UnhookWindowsHookEx(hook);
    }
    OPEN.set(None);
    shown?;

    let chosen = dialog.GetResults()?;
    let mut folders = Vec::new();
    for i in 0..chosen.GetCount()? {
        let name = chosen.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
        folders.push(PathBuf::from(OsString::from_wide(name.as_wide())));
        CoTaskMemFree(Some(name.as_ptr().cast()));
    }
    Ok(folders)
}

/// Turns Enter into a click on the button, where Windows would fail.
unsafe extern "system" fn on_message(code: i32, removed: WPARAM, message: LPARAM) -> LRESULT {
    if code >= 0 && removed.0 as u32 == PM_REMOVE.0 {
        let message = &mut *(message.0 as *mut MSG);
        if message.message == WM_KEYDOWN && message.wParam.0 == VK_RETURN.0 as usize {
            if let Some(button) = button_for_enter() {
                message.message = WM_NULL;
                let _ = PostMessageW(button, BM_CLICK, WPARAM(0), LPARAM(0));
            }
        }
    }
    CallNextHookEx(None, code, removed, message)
}

/// The button, when the list has the focus and several folders are selected in it. With one of them,
/// Enter opens it, and while a folder is renamed it ends that.
unsafe fn button_for_enter() -> Option<HWND> {
    let focus = GetFocus();
    if class_of(focus) != "DirectUIHWND" || class_of(GetParent(focus).ok()?) != "SHELLDLL_DefView" {
        return None;
    }
    let dialog = OPEN.with_borrow(Clone::clone)?;
    if dialog.GetSelectedItems().ok()?.GetCount().ok()? < 2 {
        return None;
    }
    let window = dialog.cast::<IOleWindow>().ok()?.GetWindow().ok()?;
    GetDlgItem(window, IDOK.0).ok()
}

unsafe fn class_of(window: HWND) -> String {
    let mut name = [0u16; 64];
    let length = GetClassNameW(window, &mut name);
    String::from_utf16_lossy(&name[..length as usize])
}
