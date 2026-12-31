//! Takes files that are dragged onto a Recycle Bin tile. The Recycle Bin of Windows does the work, so
//! it behaves the same as dropping them on its icon, questions included.
use super::app::{self, with};
use super::recycle;
use std::cell::RefCell;
use windows::core::{implement, Ref, Result};
use windows::Win32::Foundation::{HWND, POINT, POINTL};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IDataObject, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;

#[implement(IDropTarget)]
struct Target {
    window: HWND,
    key: isize,
    /// The bin's own target, while something is dragged over the tile.
    bin: RefCell<Option<IDropTarget>>,
    /// Draws the picture of what is dragged.
    helper: Option<IDropTargetHelper>,
}

/// Lets a window take files. It ends when the window does.
pub fn accept(window: HWND, key: isize) -> Result<()> {
    unsafe {
        let helper = CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok();
        let target: IDropTarget = Target { window, key, bin: RefCell::new(None), helper }.into();
        RegisterDragDrop(window, &target)
    }
}

pub fn stop(window: HWND) {
    unsafe { _ = RevokeDragDrop(window) };
}

/// The name of what is dragged, or how many items there are.
fn describe(data: &IDataObject) -> Result<String> {
    unsafe {
        let all: IShellItemArray = SHCreateShellItemArrayFromDataObject(data)?;
        let count = all.GetCount()?;
        if count != 1 {
            return Ok(desktiles_core::recycle::count(count as u64));
        }
        let name = all.GetItemAt(0)?.GetDisplayName(SIGDN_NORMALDISPLAY)?;
        let text = String::from_utf16_lossy(name.as_wide());
        CoTaskMemFree(Some(name.0 as _));
        Ok(text)
    }
}

impl Target {
    fn over(&self, name: Option<String>) {
        with(|a| a.dragged_over(self.key, name));
    }
}

// The app is not borrowed while the bin is called, because it can show questions of its own.
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            let bin: Result<IDropTarget> = recycle::folder().and_then(|f| f.BindToHandler(None, &BHID_SFUIObject));
            let entered = bin.and_then(|b| b.DragEnter(data.as_ref(), keys, *at, effect).map(|_| b));
            match entered {
                Ok(b) => *self.bin.borrow_mut() = Some(b),
                Err(_) => *effect = DROPEFFECT_NONE,
            }
            if let (Some(h), Some(data)) = (&self.helper, data.as_ref()) {
                _ = h.DragEnter(self.window, data, &POINT { x: at.x, y: at.y }, *effect);
            }
            if *effect != DROPEFFECT_NONE {
                self.over(Some(data.as_ref().and_then(|d| describe(d).ok()).unwrap_or_default()));
            }
        }
        Ok(())
    }

    fn DragOver(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            let bin = self.bin.borrow().clone();
            if bin.is_none_or(|b| b.DragOver(keys, *at, effect).is_err()) {
                *effect = DROPEFFECT_NONE;
            }
            if let Some(h) = &self.helper {
                _ = h.DragOver(&POINT { x: at.x, y: at.y }, *effect);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        unsafe {
            if let Some(b) = self.bin.take() {
                _ = b.DragLeave();
            }
            if let Some(h) = &self.helper {
                _ = h.DragLeave();
            }
        }
        self.over(None);
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            if let (Some(h), Some(data)) = (&self.helper, data.as_ref()) {
                _ = h.Drop(data, &POINT { x: at.x, y: at.y }, *effect);
            }
            self.over(None);
            match self.bin.take() {
                Some(b) => b.Drop(data.as_ref(), keys, *at, effect)?,
                None => *effect = DROPEFFECT_NONE,
            }
        }
        app::with(|a| a.bin.read());
        Ok(())
    }
}
