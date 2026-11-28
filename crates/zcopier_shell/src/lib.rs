//! Zcopier shell extension for Windows Explorer.
//!
//! One DLL, two COM classes:
//! * `CLSID_CONTEXT_MENU`: right-click on files, folders, drives and folder
//!   background. Adds a "Zcopier" submenu (queue a copy/move to..., copy to...
//!   at the top of the queue, paste here) and paste items on the folder background.
//! * `CLSID_DRAG_DROP`: right-button drag and drop. Adds "Copy here with
//!   Zcopier" (end or top of the queue) and "Move here" to the menu shown on drop.
//!
//! Commands never copy anything inside Explorer: they write a job file and
//! start `zcopier.exe --job <file>` (located next to this DLL), which adds the
//! job to the queue of the running instance.
//!
//! Registration is per user (HKCU), no admin rights:
//! `regsvr32 zcopier_shell.dll` / `regsvr32 /u zcopier_shell.dll`.

#![cfg(windows)]
#![allow(non_snake_case)]

use std::cell::RefCell;
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};

use windows::core::{implement, w, Error, Interface, Result, GUID, HRESULT, IUnknown, PCWSTR, PSTR};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, E_NOTIMPL, E_POINTER, HGLOBAL,
    HINSTANCE, HMODULE, S_FALSE, S_OK, ERROR_SUCCESS,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl, IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::ReleaseStgMedium;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    DragQueryFileW, IContextMenu, IContextMenu_Impl, IShellExtInit, IShellExtInit_Impl, SHChangeNotify, SHGetPathFromIDListW,
    CMINVOKECOMMANDINFO, HDROP, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, InsertMenuW, HMENU, MF_BYPOSITION, MF_POPUP, MF_SEPARATOR, MF_STRING,
};

/// {1FDFEAE5-AA6E-48E6-A628-17C12F333856}
pub const CLSID_CONTEXT_MENU: GUID = GUID::from_u128(0x1fdfeae5_aa6e_48e6_a628_17c12f333856);
/// {C1E53AD4-6675-4F16-B5A0-CF2F6247D1FE}
pub const CLSID_DRAG_DROP: GUID = GUID::from_u128(0xc1e53ad4_6675_4f16_b5a0_cf2f6247d1fe);

const CF_HDROP: u16 = 15;
const CMF_DEFAULTONLY: u32 = 0x0000_0001;
const GCS_VERBW: u32 = 0x0000_0004;
const GCS_HELPTEXTW: u32 = 0x0000_0005;
const DROPEFFECT_MOVE: u32 = 2;
const ASFW_ANY: u32 = u32::MAX;

static DLL_MODULE: AtomicIsize = AtomicIsize::new(0);
static OBJECTS: AtomicUsize = AtomicUsize::new(0);
static LOCKS: AtomicUsize = AtomicUsize::new(0);

// ---------------------------------------------------------------- DLL entry points

#[no_mangle]
pub extern "system" fn DllMain(hinst: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        DLL_MODULE.store(hinst.0 as isize, Ordering::SeqCst);
    }
    true.into()
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if OBJECTS.load(Ordering::SeqCst) == 0 && LOCKS.load(Ordering::SeqCst) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

/// # Safety
/// Called by COM with valid pointers, as documented for `DllGetClassObject`.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(rclsid: *const GUID, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    *ppv = std::ptr::null_mut();
    let mode = match *rclsid {
        CLSID_CONTEXT_MENU => Mode::ContextMenu,
        CLSID_DRAG_DROP => Mode::DragDrop,
        _ => return CLASS_E_CLASSNOTAVAILABLE,
    };
    let factory: IClassFactory = Factory { mode }.into();
    factory.query(riid, ppv)
}

#[no_mangle]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    match register() {
        Ok(()) => {
            notify_shell();
            S_OK
        }
        Err(e) => e.code(),
    }
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    unregister();
    notify_shell();
    S_OK
}

// ---------------------------------------------------------------- registration

const HANDLER_NAME: &str = "Zcopier";
const CONTEXT_MENU_TARGETS: &[&str] = &["*", "Directory", "Directory\\Background", "Drive"];
const DRAG_DROP_TARGETS: &[&str] = &["Directory", "Drive", "Folder"];

fn guid_string(g: &GUID) -> String {
    format!("{{{:?}}}", g)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn set_value(subkey: &str, name: Option<&str>, value: &str) -> Result<()> {
    unsafe {
        let mut key = HKEY::default();
        let sub = wide(subkey);
        let err = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        );
        if err != ERROR_SUCCESS {
            return Err(Error::from_hresult(err.to_hresult()));
        }
        let data = wide(value);
        let bytes = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
        let name_w = name.map(wide);
        let name_p = name_w.as_ref().map(|n| PCWSTR(n.as_ptr())).unwrap_or(PCWSTR::null());
        let err = RegSetValueExW(key, name_p, 0, REG_SZ, Some(bytes));
        let _ = RegCloseKey(key);
        if err != ERROR_SUCCESS {
            return Err(Error::from_hresult(err.to_hresult()));
        }
    }
    Ok(())
}

fn delete_tree(subkey: &str) {
    let sub = wide(subkey);
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()));
    }
}

fn dll_path() -> PathBuf {
    let mut buf = vec![0u16; 32768];
    let module = HMODULE(DLL_MODULE.load(Ordering::SeqCst) as *mut c_void);
    let n = unsafe { GetModuleFileNameW(module, &mut buf) } as usize;
    PathBuf::from(String::from_utf16_lossy(&buf[..n]))
}

fn register() -> Result<()> {
    let dll = dll_path();
    let dll = dll.to_string_lossy();
    for (clsid, title) in [(CLSID_CONTEXT_MENU, "Zcopier menu contestuale"), (CLSID_DRAG_DROP, "Zcopier trascinamento")] {
        let base = format!("Software\\Classes\\CLSID\\{}", guid_string(&clsid));
        set_value(&base, None, title)?;
        set_value(&format!("{base}\\InprocServer32"), None, &dll)?;
        set_value(&format!("{base}\\InprocServer32"), Some("ThreadingModel"), "Apartment")?;
    }
    let ctx = guid_string(&CLSID_CONTEXT_MENU);
    for t in CONTEXT_MENU_TARGETS {
        set_value(&format!("Software\\Classes\\{t}\\shellex\\ContextMenuHandlers\\{HANDLER_NAME}"), None, &ctx)?;
    }
    let dd = guid_string(&CLSID_DRAG_DROP);
    for t in DRAG_DROP_TARGETS {
        set_value(&format!("Software\\Classes\\{t}\\shellex\\DragDropHandlers\\{HANDLER_NAME}"), None, &dd)?;
    }
    Ok(())
}

fn unregister() {
    for t in CONTEXT_MENU_TARGETS {
        delete_tree(&format!("Software\\Classes\\{t}\\shellex\\ContextMenuHandlers\\{HANDLER_NAME}"));
    }
    for t in DRAG_DROP_TARGETS {
        delete_tree(&format!("Software\\Classes\\{t}\\shellex\\DragDropHandlers\\{HANDLER_NAME}"));
    }
    for clsid in [CLSID_CONTEXT_MENU, CLSID_DRAG_DROP] {
        delete_tree(&format!("Software\\Classes\\CLSID\\{}", guid_string(&clsid)));
    }
}

fn notify_shell() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

// ---------------------------------------------------------------- class factory

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    ContextMenu,
    DragDrop,
}

#[implement(IClassFactory)]
struct Factory {
    mode: Mode,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Option<&IUnknown>, riid: *const GUID, ppv: *mut *mut c_void) -> Result<()> {
        if ppv.is_null() || riid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *ppv = std::ptr::null_mut() };
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let ext: IShellExtInit = Extension::new(self.mode).into();
        unsafe { ext.query(riid, ppv).ok() }
    }

    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            LOCKS.fetch_add(1, Ordering::SeqCst);
        } else {
            LOCKS.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- the extension

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    /// Copy the selection to a folder the app asks for (end of the queue).
    CopyTo,
    /// Same, but the job goes to the top of the queue and runs next.
    CopyToTop,
    MoveTo,
    MoveToTop,
    /// Paste the clipboard into the selected folder.
    PasteInto,
    PasteIntoTop,
    /// Paste the clipboard into the current folder (background menu).
    PasteHere,
    PasteHereTop,
    /// Right-drag drop targets.
    CopyHere,
    CopyHereTop,
    MoveHere,
    MoveHereTop,
}

impl Command {
    fn top(&self) -> bool {
        matches!(
            self,
            Command::CopyToTop | Command::MoveToTop | Command::PasteIntoTop | Command::PasteHereTop | Command::CopyHereTop | Command::MoveHereTop
        )
    }

    fn label(&self, clipboard_is_move: bool) -> &'static str {
        let m = clipboard_is_move;
        match self {
            Command::CopyTo => "Accoda: copia in...",
            Command::MoveTo => "Accoda: sposta in...",
            Command::CopyToTop => "In cima alla coda: copia in...",
            Command::MoveToTop => "In cima alla coda: sposta in...",
            Command::PasteInto if m => "Accoda: sposta qui dentro",
            Command::PasteInto => "Accoda: incolla qui dentro",
            Command::PasteIntoTop if m => "In cima alla coda: sposta qui dentro",
            Command::PasteIntoTop => "In cima alla coda: incolla qui dentro",
            Command::PasteHere if m => "Accoda a Zcopier: sposta qui",
            Command::PasteHere => "Accoda a Zcopier: incolla qui",
            Command::PasteHereTop if m => "Zcopier, in cima alla coda: sposta qui",
            Command::PasteHereTop => "Zcopier, in cima alla coda: incolla qui",
            Command::CopyHere => "Accoda a Zcopier: copia qui",
            Command::MoveHere => "Accoda a Zcopier: sposta qui",
            Command::CopyHereTop => "Copia qui",
            Command::MoveHereTop => "Sposta qui",
        }
    }

    fn verb(&self) -> &'static str {
        match self {
            Command::CopyTo => "zcopier.copyto",
            Command::CopyToTop => "zcopier.copyto.top",
            Command::MoveTo => "zcopier.moveto",
            Command::MoveToTop => "zcopier.moveto.top",
            Command::PasteInto => "zcopier.pasteinto",
            Command::PasteIntoTop => "zcopier.pasteinto.top",
            Command::PasteHere => "zcopier.paste",
            Command::PasteHereTop => "zcopier.paste.top",
            Command::CopyHere => "zcopier.copyhere",
            Command::CopyHereTop => "zcopier.copyhere.top",
            Command::MoveHere => "zcopier.movehere",
            Command::MoveHereTop => "zcopier.movehere.top",
        }
    }

    fn help(&self) -> &'static str {
        if self.top() {
            return "Aggiunge il job in cima alla coda di Zcopier: parte appena finisce quello in corso";
        }
        match self {
            Command::MoveTo | Command::MoveHere => "Aggiunge uno spostamento in fondo alla coda di Zcopier",
            _ => "Aggiunge il job in fondo alla coda di Zcopier",
        }
    }
}

#[derive(Default)]
struct State {
    files: Vec<PathBuf>,
    folder: Option<PathBuf>,
    /// Commands by offset from `idCmdFirst`.
    commands: Vec<Command>,
}

#[implement(IShellExtInit, IContextMenu)]
struct Extension {
    mode: Mode,
    state: RefCell<State>,
}

impl Extension {
    fn new(mode: Mode) -> Self {
        OBJECTS.fetch_add(1, Ordering::SeqCst);
        Extension { mode, state: RefCell::new(State::default()) }
    }
}

impl Drop for Extension {
    fn drop(&mut self) {
        OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

fn pidl_to_path(pidl: *const ITEMIDLIST) -> Option<PathBuf> {
    if pidl.is_null() {
        return None;
    }
    let mut buf = [0u16; 260];
    unsafe {
        if SHGetPathFromIDListW(pidl, &mut buf).as_bool() {
            let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            if n > 0 {
                return Some(PathBuf::from(String::from_utf16_lossy(&buf[..n])));
            }
        }
    }
    None
}

unsafe fn files_from_hdrop(hdrop: HDROP) -> Vec<PathBuf> {
    let count = DragQueryFileW(hdrop, u32::MAX, None);
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        let len = DragQueryFileW(hdrop, i, None) as usize;
        let mut buf = vec![0u16; len + 1];
        let got = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
        if got > 0 {
            out.push(PathBuf::from(String::from_utf16_lossy(&buf[..got])));
        }
    }
    out
}

fn files_from_data_object(obj: &IDataObject) -> Vec<PathBuf> {
    let fmt = FORMATETC { cfFormat: CF_HDROP, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    unsafe {
        let Ok(mut medium) = obj.GetData(&fmt) else { return Vec::new() };
        let hglobal: HGLOBAL = medium.u.hGlobal;
        let ptr = GlobalLock(hglobal);
        let files = if ptr.is_null() { Vec::new() } else { files_from_hdrop(HDROP(ptr)) };
        let _ = GlobalUnlock(hglobal);
        ReleaseStgMedium(&mut medium);
        files
    }
}

fn clipboard_has_files() -> bool {
    unsafe { IsClipboardFormatAvailable(CF_HDROP as u32).is_ok() }
}

/// Files on the clipboard and whether they were cut (Ctrl+X).
fn read_clipboard() -> Option<(Vec<PathBuf>, bool)> {
    unsafe {
        OpenClipboard(None).ok()?;
        let mut files = Vec::new();
        let mut is_move = false;
        if let Ok(h) = GetClipboardData(CF_HDROP as u32) {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g);
            if !p.is_null() {
                files = files_from_hdrop(HDROP(p));
                let _ = GlobalUnlock(g);
            }
        }
        let cf_effect = RegisterClipboardFormatW(w!("Preferred DropEffect"));
        if let Ok(h) = GetClipboardData(cf_effect) {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u32;
            if !p.is_null() {
                is_move = (*p & DROPEFFECT_MOVE) != 0;
                let _ = GlobalUnlock(g);
            }
        }
        let _ = CloseClipboard();
        if files.is_empty() {
            None
        } else {
            Some((files, is_move))
        }
    }
}

fn clipboard_is_move() -> bool {
    read_clipboard().map(|(_, m)| m).unwrap_or(false)
}

impl IShellExtInit_Impl for Extension_Impl {
    fn Initialize(&self, pidlfolder: *const ITEMIDLIST, pdtobj: Option<&IDataObject>, _hkeyprogid: HKEY) -> Result<()> {
        let mut st = self.state.borrow_mut();
        st.folder = pidl_to_path(pidlfolder);
        st.files = pdtobj.map(files_from_data_object).unwrap_or_default();
        Ok(())
    }
}

/// Success HRESULT carrying a count, as QueryContextMenu must return.
fn menu_result(count: u32) -> Result<()> {
    if count == 0 {
        Ok(())
    } else {
        Err(Error::from_hresult(HRESULT(count as i32)))
    }
}

impl IContextMenu_Impl for Extension_Impl {
    fn QueryContextMenu(&self, hmenu: HMENU, indexmenu: u32, idcmdfirst: u32, idcmdlast: u32, uflags: u32) -> Result<()> {
        if uflags & CMF_DEFAULTONLY != 0 {
            return menu_result(0);
        }
        let mut st = self.state.borrow_mut();
        st.commands.clear();
        let max = idcmdlast.saturating_sub(idcmdfirst) + 1;
        unsafe {
            match self.mode {
                Mode::DragDrop => {
                    if st.files.is_empty() || st.folder.is_none() || max < 4 {
                        return menu_result(0);
                    }
                    // Accoda (copy, move) as direct items; "top of the queue" in a submenu.
                    let mut pos = indexmenu;
                    for cmd in [Command::CopyHere, Command::MoveHere] {
                        let label = wide(cmd.label(false));
                        InsertMenuW(hmenu, pos, MF_BYPOSITION | MF_STRING, (idcmdfirst + st.commands.len() as u32) as usize, PCWSTR(label.as_ptr()))?;
                        st.commands.push(cmd);
                        pos += 1;
                    }
                    let sub = CreatePopupMenu()?;
                    for cmd in [Command::CopyHereTop, Command::MoveHereTop] {
                        let label = wide(cmd.label(false));
                        AppendMenuW(sub, MF_STRING, (idcmdfirst + st.commands.len() as u32) as usize, PCWSTR(label.as_ptr()))?;
                        st.commands.push(cmd);
                    }
                    InsertMenuW(hmenu, pos, MF_BYPOSITION | MF_POPUP, sub.0 as usize, w!("Zcopier, in cima alla coda"))?;
                    InsertMenuW(hmenu, pos + 1, MF_BYPOSITION | MF_SEPARATOR, 0, PCWSTR::null())?;
                }
                Mode::ContextMenu => {
                    if st.files.is_empty() {
                        // Folder background: only paste makes sense.
                        if st.folder.is_none() || !clipboard_has_files() || max < 2 {
                            return menu_result(0);
                        }
                        let is_move = clipboard_is_move();
                        for (pos, cmd) in (indexmenu..).zip([Command::PasteHere, Command::PasteHereTop]) {
                            let label = wide(cmd.label(is_move));
                            InsertMenuW(hmenu, pos, MF_BYPOSITION | MF_STRING, (idcmdfirst + st.commands.len() as u32) as usize, PCWSTR(label.as_ptr()))?;
                            st.commands.push(cmd);
                        }
                    } else {
                        let mut wanted = vec![Command::CopyTo, Command::MoveTo, Command::CopyToTop, Command::MoveToTop];
                        let single_dir = st.files.len() == 1 && st.files[0].is_dir();
                        if single_dir && clipboard_has_files() {
                            wanted.push(Command::PasteInto);
                            wanted.push(Command::PasteIntoTop);
                        }
                        if (wanted.len() as u32) > max {
                            return menu_result(0);
                        }
                        let is_move = wanted.contains(&Command::PasteInto) && clipboard_is_move();
                        let sub = CreatePopupMenu()?;
                        for cmd in wanted {
                            if matches!(cmd, Command::CopyToTop | Command::PasteInto) {
                                AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null())?;
                            }
                            let label = wide(cmd.label(is_move));
                            AppendMenuW(sub, MF_STRING, (idcmdfirst + st.commands.len() as u32) as usize, PCWSTR(label.as_ptr()))?;
                            st.commands.push(cmd);
                        }
                        InsertMenuW(hmenu, indexmenu, MF_BYPOSITION | MF_POPUP, sub.0 as usize, w!("Zcopier"))?;
                    }
                }
            }
        }
        menu_result(st.commands.len() as u32)
    }

    fn InvokeCommand(&self, pici: *const CMINVOKECOMMANDINFO) -> Result<()> {
        if pici.is_null() {
            return Err(E_INVALIDARG.into());
        }
        let info = unsafe { &*pici };
        let st = self.state.borrow();
        let verb_ptr = info.lpVerb.0 as usize;
        let cmd = if verb_ptr >> 16 == 0 {
            st.commands.get(verb_ptr & 0xFFFF).copied()
        } else {
            let verb = unsafe { info.lpVerb.to_string() }.unwrap_or_default();
            st.commands.iter().copied().find(|c| c.verb() == verb)
        };
        let Some(cmd) = cmd else { return Err(E_FAIL.into()) };
        let top = cmd.top();
        let job = match cmd {
            Command::CopyTo | Command::CopyToTop => Job { op: "copy", dest: None, sources: st.files.clone(), clear_clipboard: false, top },
            Command::MoveTo | Command::MoveToTop => Job { op: "move", dest: None, sources: st.files.clone(), clear_clipboard: false, top },
            Command::CopyHere | Command::CopyHereTop => Job { op: "copy", dest: st.folder.clone(), sources: st.files.clone(), clear_clipboard: false, top },
            Command::MoveHere | Command::MoveHereTop => Job { op: "move", dest: st.folder.clone(), sources: st.files.clone(), clear_clipboard: false, top },
            Command::PasteInto | Command::PasteIntoTop | Command::PasteHere | Command::PasteHereTop => {
                let into = matches!(cmd, Command::PasteInto | Command::PasteIntoTop);
                let dest = if into { st.files.first().cloned() } else { st.folder.clone() };
                let Some((sources, is_move)) = read_clipboard() else { return Err(E_FAIL.into()) };
                Job { op: if is_move { "move" } else { "copy" }, dest, sources, clear_clipboard: is_move, top }
            }
        };
        launch(&job).map_err(|_| Error::from(E_FAIL))
    }

    fn GetCommandString(&self, idcmd: usize, utype: u32, _reserved: *const u32, pszname: PSTR, cchmax: u32) -> Result<()> {
        let st = self.state.borrow();
        let Some(cmd) = st.commands.get(idcmd) else { return Err(E_INVALIDARG.into()) };
        let text = match utype {
            GCS_VERBW => cmd.verb(),
            GCS_HELPTEXTW => cmd.help(),
            _ => return Err(E_NOTIMPL.into()),
        };
        if pszname.is_null() || cchmax == 0 {
            return Err(E_INVALIDARG.into());
        }
        let w: Vec<u16> = text.encode_utf16().take(cchmax as usize - 1).chain(std::iter::once(0)).collect();
        unsafe { std::ptr::copy_nonoverlapping(w.as_ptr(), pszname.0 as *mut u16, w.len()) };
        Ok(())
    }
}

// ---------------------------------------------------------------- launching the app

struct Job {
    op: &'static str,
    dest: Option<PathBuf>,
    sources: Vec<PathBuf>,
    clear_clipboard: bool,
    top: bool,
}

/// Same format as `zcopier_core::jobfile` (kept dependency-free here on purpose).
fn job_text(job: &Job) -> String {
    let mut s = String::from("zcopier-job 1\n");
    s.push_str(&format!("op={}\n", job.op));
    match &job.dest {
        Some(d) => s.push_str(&format!("dest={}\n", d.display())),
        None => s.push_str("ask-dest=1\n"),
    }
    if job.clear_clipboard {
        s.push_str("clear-clipboard=1\n");
    }
    if job.top {
        s.push_str("position=top\n");
    }
    for src in &job.sources {
        s.push_str(&format!("src={}\n", src.display()));
    }
    s
}

fn app_path() -> PathBuf {
    dll_path().parent().map(Path::to_path_buf).unwrap_or_default().join("zcopier.exe")
}

fn launch(job: &Job) -> std::io::Result<()> {
    if job.sources.is_empty() {
        return Ok(());
    }
    let dir = std::env::temp_dir().join("Zcopier");
    std::fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let file = dir.join(format!("job-{}-{stamp}.zcj", std::process::id()));
    std::fs::write(&file, job_text(job))?;
    // Let the app bring its window (or folder picker) to the front.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    std::process::Command::new(app_path())
        .arg("--job")
        .arg(&file)
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .map(|_| ())
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&file);
        })
}
