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

mod icons;

use icons::Icon;

use std::cell::RefCell;
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};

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
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegGetValueW, RegSetValueExW, HKEY, RRF_RT_REG_DWORD, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    DragQueryFileW, IContextMenu, IContextMenu_Impl, IShellExtInit, IShellExtInit_Impl, SHChangeNotify, SHGetPathFromIDListW,
    CMINVOKECOMMANDINFO, HDROP, SHCNE_ASSOCCHANGED, SHCNF_IDLIST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, InsertMenuW, SetMenuDefaultItem, HMENU, MF_BYPOSITION, MF_DISABLED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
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
    for (clsid, title) in [(CLSID_CONTEXT_MENU, "Zcopier context menu"), (CLSID_DRAG_DROP, "Zcopier drag and drop")] {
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

/// What a menu item does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    /// Copy / move the selection to a folder the app asks for.
    CopyTo,
    MoveTo,
    /// Paste the clipboard into the selected folder.
    PasteInto,
    /// Paste the clipboard into the current folder (background menu).
    PasteHere,
    /// Drop targets (right-button drag, or plain drag when Zcopier is the default).
    CopyHere,
    MoveHere,
    /// A preset from Settings, by index in `State::presets`.
    Preset(u8),
    /// Opens Zcopier's Settings at the presets.
    ManagePresets,
}

/// Where the job goes in Zcopier's queue (same names as the job file).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pos {
    /// Starts right away.
    Now,
    /// End of the queue.
    End,
    /// Next to start.
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Command {
    op: Op,
    pos: Pos,
}

const fn cmd(op: Op, pos: Pos) -> Command {
    Command { op, pos }
}

// ---------------------------------------------------------------- language

/// Italian menu entries; refreshed from the app's setting at every menu.
static ITALIAN: AtomicBool = AtomicBool::new(false);

/// HKCU\Software\Zcopier Language ("auto", "en", "it"), written by the app;
/// "auto" or missing follows the Windows display language.
fn refresh_language() {
    let mut buf = [0u16; 16];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Zcopier"),
            w!("Language"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        )
    };
    let setting = if r == ERROR_SUCCESS {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    } else {
        String::new()
    };
    let italian = match setting.as_str() {
        "it" => true,
        "en" => false,
        // LANG_ITALIAN is primary language 0x10.
        _ => (unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() } & 0x3ff) == 0x10,
    };
    ITALIAN.store(italian, Ordering::Relaxed);
}

fn tr(en: &'static str, it: &'static str) -> &'static str {
    if ITALIAN.load(Ordering::Relaxed) { it } else { en }
}

impl Command {
    fn icon(&self, clipboard_is_move: bool) -> Icon {
        match self.op {
            Op::CopyTo | Op::CopyHere => Icon::Copy,
            Op::MoveTo | Op::MoveHere => Icon::Move,
            Op::PasteInto | Op::PasteHere if clipboard_is_move => Icon::Move,
            Op::PasteInto | Op::PasteHere => Icon::Copy,
            Op::ManagePresets => Icon::Gear,
            Op::Preset(_) => match self.pos {
                Pos::Now => Icon::Now,
                Pos::End => Icon::End,
                Pos::Top => Icon::Top,
            },
        }
    }

    fn label(&self, clipboard_is_move: bool) -> &'static str {
        let m = clipboard_is_move;
        match (self.op, self.pos) {
            (Op::CopyTo, Pos::Now) => tr("Copy with Zcopier...", "Copia con Zcopier..."),
            (Op::MoveTo, Pos::Now) => tr("Move with Zcopier...", "Sposta con Zcopier..."),
            (Op::CopyTo, _) => tr("Copy to...", "Copia in..."),
            (Op::MoveTo, _) => tr("Move to...", "Sposta in..."),
            (Op::PasteInto, Pos::Now) if m => tr("Move into this folder with Zcopier", "Sposta qui dentro con Zcopier"),
            (Op::PasteInto, Pos::Now) => tr("Paste into this folder with Zcopier", "Incolla qui dentro con Zcopier"),
            (Op::PasteInto, _) if m => tr("Move into this folder", "Sposta qui dentro"),
            (Op::PasteInto, _) => tr("Paste into this folder", "Incolla qui dentro"),
            (Op::PasteHere, Pos::Now) if m => tr("Paste (move) with Zcopier", "Incolla (sposta) con Zcopier"),
            (Op::PasteHere, Pos::Now) => tr("Paste with Zcopier", "Incolla con Zcopier"),
            (Op::PasteHere, _) if m => tr("Move here", "Sposta qui"),
            (Op::PasteHere, _) => tr("Paste here", "Incolla qui"),
            (Op::CopyHere, Pos::Now) => tr("Copy here with Zcopier", "Copia qui con Zcopier"),
            (Op::MoveHere, Pos::Now) => tr("Move here with Zcopier", "Sposta qui con Zcopier"),
            (Op::CopyHere, _) => tr("Copy here", "Copia qui"),
            (Op::MoveHere, _) => tr("Move here", "Sposta qui"),
            (Op::ManagePresets, _) => tr("Manage presets...", "Gestisci preset..."),
            // Named by the user: the menu code writes the label itself.
            (Op::Preset(_), _) => "",
        }
    }

    fn verb(&self) -> String {
        let op = match self.op {
            Op::CopyTo => "copyto",
            Op::MoveTo => "moveto",
            Op::PasteInto => "pasteinto",
            Op::PasteHere => "paste",
            Op::CopyHere => "copyhere",
            Op::MoveHere => "movehere",
            Op::Preset(i) => return format!("zcopier.preset.{i}"),
            Op::ManagePresets => return "zcopier.presets".to_string(),
        };
        match self.pos {
            Pos::Now => format!("zcopier.{op}"),
            Pos::End => format!("zcopier.{op}.end"),
            Pos::Top => format!("zcopier.{op}.top"),
        }
    }

    fn help(&self) -> &'static str {
        if self.op == Op::ManagePresets {
            return tr("Create and change presets in Zcopier's settings", "Crea e modifica i preset nelle impostazioni di Zcopier");
        }
        match self.pos {
            Pos::Now => tr("Start the transfer with Zcopier right away", "Avvia subito il trasferimento con Zcopier"),
            Pos::End => tr("Add the transfer at the end of the Zcopier queue", "Aggiunge il trasferimento in fondo alla coda di Zcopier"),
            Pos::Top => tr(
                "Add the transfer at the top of the Zcopier queue: it starts as soon as the running one ends",
                "Aggiunge il trasferimento in cima alla coda di Zcopier: parte appena finisce quello in corso",
            ),
        }
    }
}

/// A group of items shown as a submenu.
struct Group {
    title: &'static str,
    items: Vec<Command>,
}

#[derive(Default)]
struct State {
    files: Vec<PathBuf>,
    folder: Option<PathBuf>,
    /// "Preferred DropEffect" of the data object: set when Explorer pastes.
    preferred_effect: Option<u32>,
    /// Commands by offset from `idCmdFirst`.
    commands: Vec<Command>,
    /// Presets read from the registry when the menu was built.
    presets: Vec<Preset>,
}

/// A preset as the app writes it to HKCU\Software\Zcopier `Presets`
/// (format in `zcopier_core::presets`, parsed here without that crate).
#[derive(Clone, Debug)]
struct Preset {
    is_move: bool,
    pos: Pos,
    dest: PathBuf,
    name: String,
}

fn parse_preset(line: &str) -> Option<Preset> {
    let mut f = line.splitn(4, '\t');
    let is_move = match f.next()? {
        "copy" => false,
        "move" => true,
        _ => return None,
    };
    let pos = match f.next()? {
        "now" => Pos::Now,
        "end" => Pos::End,
        "top" => Pos::Top,
        _ => return None,
    };
    let dest = f.next()?;
    let name = f.next()?.to_string();
    if dest.is_empty() {
        return None;
    }
    Some(Preset { is_move, pos, dest: PathBuf::from(dest), name })
}

/// At most this many presets in the menu (the app writes no more anyway).
const MAX_PRESETS: usize = 8;

fn read_presets() -> Vec<Preset> {
    let mut size: u32 = 0;
    unsafe {
        let r = RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Zcopier"), w!("Presets"), RRF_RT_REG_MULTI_SZ, None, None, Some(&mut size));
        if r != ERROR_SUCCESS || size == 0 || size > 256 * 1024 {
            return Vec::new();
        }
        let mut buf = vec![0u16; size as usize / 2 + 1];
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Zcopier"),
            w!("Presets"),
            RRF_RT_REG_MULTI_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        );
        if r != ERROR_SUCCESS {
            return Vec::new();
        }
        buf.truncate(size as usize / 2);
        buf.split(|&c| c == 0)
            .filter(|s| !s.is_empty())
            .filter_map(|s| parse_preset(&String::from_utf16_lossy(s)))
            .take(MAX_PRESETS)
            .collect()
    }
}

/// Menu text: '&' would underline the next letter.
fn menu_text(s: &str) -> String {
    s.replace('&', "&&")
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

/// "Preferred DropEffect" of a data object: present when Explorer pastes
/// (Ctrl+V simulates a drop), absent on a real drag.
fn preferred_effect(obj: &IDataObject) -> Option<u32> {
    let cf = unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) } as u16;
    let fmt = FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    unsafe {
        let mut medium = obj.GetData(&fmt).ok()?;
        let hglobal: HGLOBAL = medium.u.hGlobal;
        let ptr = GlobalLock(hglobal) as *const u32;
        let value = if ptr.is_null() { None } else { Some(*ptr) };
        let _ = GlobalUnlock(hglobal);
        ReleaseStgMedium(&mut medium);
        value
    }
}

/// HKCU\Software\Zcopier DefaultHandler = 1, written by the app's settings.
fn default_handler_on() -> bool {
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Zcopier"),
            w!("DefaultHandler"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    r == ERROR_SUCCESS && value == 1
}

fn key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

fn drive_of(p: &Path) -> Option<String> {
    match p.components().next()? {
        std::path::Component::Prefix(pre) => Some(pre.as_os_str().to_string_lossy().to_lowercase()),
        _ => None,
    }
}

/// What a plain drop (or Ctrl+V) should do when Zcopier replaces Windows,
/// or None to leave it to Explorer.
fn default_drop_op(st: &State) -> Option<Op> {
    if !default_handler_on() || st.files.is_empty() || !app_path().exists() {
        return None;
    }
    let dest = st.folder.as_ref()?;
    // Alt (link) and Ctrl+Shift (shortcut) stay with Explorer.
    let (ctrl, shift, alt) = (key_down(VK_CONTROL), key_down(VK_SHIFT), key_down(VK_MENU));
    if alt || (ctrl && shift) {
        return None;
    }
    if let Some(effect) = st.preferred_effect {
        return Some(if effect & DROPEFFECT_MOVE != 0 { Op::MoveHere } else { Op::CopyHere });
    }
    // A drop back into the same folder is a no-op for Explorer: leave it alone.
    if st.files.iter().any(|f| f.parent() == Some(dest.as_path())) {
        return None;
    }
    if shift {
        return Some(Op::MoveHere);
    }
    if ctrl {
        return Some(Op::CopyHere);
    }
    let same_drive = drive_of(dest).is_some() && st.files.iter().all(|f| drive_of(f) == drive_of(dest));
    Some(if same_drive { Op::MoveHere } else { Op::CopyHere })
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
        st.preferred_effect = pdtobj.and_then(preferred_effect);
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

/// Appends `items` (and separators) to `menu`, recording their command ids.
unsafe fn append_items(menu: HMENU, items: &[Option<Command>], st: &mut State, idcmdfirst: u32, is_move: bool) -> Result<()> {
    for item in items {
        match item {
            Some(c) => {
                let label = wide(c.label(is_move));
                AppendMenuW(menu, MF_STRING, (idcmdfirst + st.commands.len() as u32) as usize, PCWSTR(label.as_ptr()))?;
                st.commands.push(*c);
            }
            None => AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())?,
        }
    }
    Ok(())
}

/// Inserts top-level items and submenus at `pos`; returns the next position.
unsafe fn insert_block(
    hmenu: HMENU,
    mut pos: u32,
    direct: &[Command],
    groups: &[Group],
    st: &mut State,
    idcmdfirst: u32,
    is_move: bool,
) -> Result<u32> {
    for c in direct {
        let label = wide(c.label(is_move));
        InsertMenuW(hmenu, pos, MF_BYPOSITION | MF_STRING, (idcmdfirst + st.commands.len() as u32) as usize, PCWSTR(label.as_ptr()))?;
        icons::set(hmenu, pos, true, c.icon(is_move));
        st.commands.push(*c);
        pos += 1;
    }
    for g in groups {
        let sub = CreatePopupMenu()?;
        let items: Vec<Option<Command>> = g.items.iter().map(|c| Some(*c)).collect();
        append_items(sub, &items, st, idcmdfirst, is_move)?;
        let title = wide(g.title);
        InsertMenuW(hmenu, pos, MF_BYPOSITION | MF_POPUP, sub.0 as usize, PCWSTR(title.as_ptr()))?;
        icons::set(hmenu, pos, true, Icon::Badge);
        pos += 1;
    }
    Ok(pos)
}

/// The "Zcopier" submenu: the presets first (when `with_presets`), then the
/// items grouped by where they put the job, separated between "end" and "top",
/// and last "Manage presets...".
unsafe fn insert_queue_submenu(
    hmenu: HMENU,
    pos: u32,
    items: &[Command],
    st: &mut State,
    idcmdfirst: u32,
    is_move: bool,
    with_presets: bool,
) -> Result<()> {
    let sub = CreatePopupMenu()?;
    if with_presets && !st.presets.is_empty() {
        // A heading, as in the settings: greyed out, never chosen.
        let heading = wide(tr("Presets", "Preset"));
        AppendMenuW(sub, MF_STRING | MF_GRAYED | MF_DISABLED, 0, PCWSTR(heading.as_ptr()))?;
        for i in 0..st.presets.len() {
            let p = &st.presets[i];
            let label = wide(&format!("{}\t{}", menu_text(&p.name), pos_text(p.pos)));
            let c = cmd(Op::Preset(i as u8), p.pos);
            let id = idcmdfirst + st.commands.len() as u32;
            AppendMenuW(sub, MF_STRING, id as usize, PCWSTR(label.as_ptr()))?;
            icons::set(sub, id, false, c.icon(is_move));
            st.commands.push(c);
        }
        AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null())?;
    }
    let mut last: Option<Pos> = None;
    for c in items {
        if last.is_some() && last != Some(c.pos) {
            AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null())?;
        }
        let label = match c.pos {
            Pos::End => format!("{}: {}", tr("End of queue", "In fondo alla coda"), c.label(is_move)),
            Pos::Top => format!("{}: {}", tr("Top of queue", "In cima alla coda"), c.label(is_move)),
            Pos::Now => c.label(is_move).to_string(),
        };
        let w = wide(&label);
        AppendMenuW(sub, MF_STRING, (idcmdfirst + st.commands.len() as u32) as usize, PCWSTR(w.as_ptr()))?;
        st.commands.push(*c);
        last = Some(c.pos);
    }
    if with_presets {
        AppendMenuW(sub, MF_SEPARATOR, 0, PCWSTR::null())?;
        let c = cmd(Op::ManagePresets, Pos::Now);
        let id = idcmdfirst + st.commands.len() as u32;
        let label = wide(c.label(is_move));
        AppendMenuW(sub, MF_STRING, id as usize, PCWSTR(label.as_ptr()))?;
        icons::set(sub, id, false, Icon::Gear);
        st.commands.push(c);
    }
    InsertMenuW(hmenu, pos, MF_BYPOSITION | MF_POPUP, sub.0 as usize, w!("Zcopier"))?;
    icons::set(hmenu, pos, true, Icon::Badge);
    Ok(())
}

/// Short note on the right of a preset: when its job starts.
fn pos_text(pos: Pos) -> &'static str {
    match pos {
        Pos::Now => tr("now", "subito"),
        Pos::End => tr("end of queue", "in fondo alla coda"),
        Pos::Top => tr("top of queue", "in cima alla coda"),
    }
}

const MAX_ITEMS: u32 = 16;

impl IContextMenu_Impl for Extension_Impl {
    fn QueryContextMenu(&self, hmenu: HMENU, indexmenu: u32, idcmdfirst: u32, idcmdlast: u32, uflags: u32) -> Result<()> {
        refresh_language();
        let mut st = self.state.borrow_mut();
        st.commands.clear();
        let max = idcmdlast.saturating_sub(idcmdfirst) + 1;
        // "Use Zcopier instead of Windows": a plain left drop (and the drop
        // Explorer simulates for Ctrl+V) builds this same drag and drop menu
        // without showing it and runs its default item. Depending on the
        // Windows version the menu is asked for with CMF_DEFAULTONLY or as a
        // full menu, so both paths must make the Zcopier item the default.
        let default_op = if self.mode == Mode::DragDrop { default_drop_op(&st) } else { None };
        unsafe {
            if let Some(op) = default_op {
                if uflags & CMF_DEFAULTONLY != 0 || max < MAX_ITEMS {
                    if max < 1 {
                        return menu_result(0);
                    }
                    let c = cmd(op, Pos::Now);
                    let label = wide(c.label(false));
                    let id = idcmdfirst;
                    InsertMenuW(hmenu, indexmenu, MF_BYPOSITION | MF_STRING, id as usize, PCWSTR(label.as_ptr()))?;
                    let _ = SetMenuDefaultItem(hmenu, id, 0);
                    st.commands.push(c);
                    return menu_result(1);
                }
            }
        }
        if max < MAX_ITEMS || uflags & CMF_DEFAULTONLY != 0 {
            return menu_result(0);
        }
        unsafe {
            match self.mode {
                Mode::DragDrop => {
                    if st.files.is_empty() || st.folder.is_none() {
                        return menu_result(0);
                    }
                    let direct = [cmd(Op::CopyHere, Pos::Now), cmd(Op::MoveHere, Pos::Now)];
                    let groups = [
                        Group {
                            title: tr("Zcopier, end of queue", "Zcopier, in fondo alla coda"),
                            items: vec![cmd(Op::CopyHere, Pos::End), cmd(Op::MoveHere, Pos::End)],
                        },
                        Group {
                            title: tr("Zcopier, top of queue", "Zcopier, in cima alla coda"),
                            items: vec![cmd(Op::CopyHere, Pos::Top), cmd(Op::MoveHere, Pos::Top)],
                        },
                    ];
                    let pos = insert_block(hmenu, indexmenu, &direct, &groups, &mut st, idcmdfirst, false)?;
                    InsertMenuW(hmenu, pos, MF_BYPOSITION | MF_SEPARATOR, 0, PCWSTR::null())?;
                    if let Some(op) = default_op {
                        // Bold in the right-drag menu, and what a plain drop runs.
                        if let Some(i) = st.commands.iter().position(|c| *c == cmd(op, Pos::Now)) {
                            let _ = SetMenuDefaultItem(hmenu, idcmdfirst + i as u32, 0);
                        }
                    }
                }
                Mode::ContextMenu if st.files.is_empty() => {
                    // Folder background: paste.
                    if st.folder.is_none() || !clipboard_has_files() {
                        return menu_result(0);
                    }
                    let is_move = clipboard_is_move();
                    let groups = [Group {
                        title: "Zcopier",
                        items: vec![cmd(Op::PasteHere, Pos::End), cmd(Op::PasteHere, Pos::Top)],
                    }];
                    let pos = insert_block(hmenu, indexmenu, &[cmd(Op::PasteHere, Pos::Now)], &[], &mut st, idcmdfirst, is_move)?;
                    insert_queue_submenu(hmenu, pos, &groups[0].items, &mut st, idcmdfirst, is_move, false)?;
                }
                Mode::ContextMenu => {
                    // Right-click on files: direct "copy/move with Zcopier..." plus a queue submenu.
                    let is_move = clipboard_is_move();
                    let single_dir = st.files.len() == 1 && st.files[0].is_dir();
                    let paste = single_dir && clipboard_has_files();
                    let pos = insert_block(hmenu, indexmenu, &[cmd(Op::CopyTo, Pos::Now), cmd(Op::MoveTo, Pos::Now)], &[], &mut st, idcmdfirst, is_move)?;
                    let mut items = vec![cmd(Op::CopyTo, Pos::End), cmd(Op::MoveTo, Pos::End), cmd(Op::CopyTo, Pos::Top), cmd(Op::MoveTo, Pos::Top)];
                    if paste {
                        items.extend([cmd(Op::PasteInto, Pos::Now), cmd(Op::PasteInto, Pos::End), cmd(Op::PasteInto, Pos::Top)]);
                    }
                    // Presets, as many as the command ids left allow.
                    let mut presets = read_presets();
                    let used = st.commands.len() + items.len() + 1; // + "Manage presets..."
                    presets.truncate((max as usize).saturating_sub(used));
                    st.presets = presets;
                    insert_queue_submenu(hmenu, pos, &items, &mut st, idcmdfirst, is_move, true)?;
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
        let pos = cmd.pos;
        let job = match cmd.op {
            Op::ManagePresets => return start_app(&["--presets"]).map_err(|_| Error::from(E_FAIL)),
            Op::Preset(i) => {
                let Some(p) = st.presets.get(i as usize) else { return Err(E_FAIL.into()) };
                Job {
                    op: if p.is_move { "move" } else { "copy" },
                    dest: Some(p.dest.clone()),
                    sources: st.files.clone(),
                    clear_clipboard: false,
                    pos: p.pos,
                    // A preset with no name of its own is labelled with its
                    // destination in the menu; in the queue it keeps the
                    // usual name, after its sources.
                    name: if p.dest.as_os_str() == p.name.as_str() { String::new() } else { p.name.clone() },
                }
            }
            Op::CopyTo => Job { op: "copy", dest: None, sources: st.files.clone(), clear_clipboard: false, pos, name: String::new() },
            Op::MoveTo => Job { op: "move", dest: None, sources: st.files.clone(), clear_clipboard: false, pos, name: String::new() },
            Op::CopyHere => Job { op: "copy", dest: st.folder.clone(), sources: st.files.clone(), clear_clipboard: false, pos, name: String::new() },
            Op::MoveHere => {
                // A plain-drag "move" that came from a cut-and-paste empties the clipboard like Explorer.
                let from_paste = st.preferred_effect.is_some();
                Job { op: "move", dest: st.folder.clone(), sources: st.files.clone(), clear_clipboard: from_paste, pos, name: String::new() }
            }
            Op::PasteInto | Op::PasteHere => {
                let dest = if cmd.op == Op::PasteInto { st.files.first().cloned() } else { st.folder.clone() };
                let Some((sources, is_move)) = read_clipboard() else { return Err(E_FAIL.into()) };
                Job { op: if is_move { "move" } else { "copy" }, dest, sources, clear_clipboard: is_move, pos, name: String::new() }
            }
        };
        launch(&job).map_err(|_| Error::from(E_FAIL))
    }

    fn GetCommandString(&self, idcmd: usize, utype: u32, _reserved: *const u32, pszname: PSTR, cchmax: u32) -> Result<()> {
        let st = self.state.borrow();
        let Some(cmd) = st.commands.get(idcmd) else { return Err(E_INVALIDARG.into()) };
        let verb = cmd.verb();
        let text = match utype {
            GCS_VERBW => verb.as_str(),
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
    pos: Pos,
    /// The job's name in the queue (a preset's); empty: named after its sources.
    name: String,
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
    match job.pos {
        Pos::Now => s.push_str("position=now\n"),
        Pos::Top => s.push_str("position=top\n"),
        Pos::End => {}
    }
    if !job.name.is_empty() {
        s.push_str(&format!("name={}\n", job.name.replace(['\r', '\n'], " ")));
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
    let file_arg = file.display().to_string();
    start_app(&["--job", &file_arg]).inspect_err(|_| {
        let _ = std::fs::remove_file(&file);
    })
}

fn start_app(args: &[&str]) -> std::io::Result<()> {
    // Let the app bring its window (or folder picker) to the front.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    std::process::Command::new(app_path()).args(args).creation_flags(DETACHED_PROCESS).spawn().map(|_| ())
}
