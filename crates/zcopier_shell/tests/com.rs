//! Loads the built DLL the way Explorer does and checks the menus it builds.
#![cfg(windows)]

use std::ffi::c_void;
use std::path::PathBuf;

use windows::core::{Interface, GUID, HRESULT, HSTRING, PCSTR};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Com::{CoInitializeEx, IClassFactory, IDataObject, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::HKEY;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IContextMenu, IShellExtInit, IShellItem, ILFree, SHCreateItemFromParsingName, SHParseDisplayName, BHID_DataObject,
};
use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu, GetMenuItemCount, GetSubMenu};

const CLSID_CONTEXT_MENU: GUID = GUID::from_u128(0x1fdfeae5_aa6e_48e6_a628_17c12f333856);
const CLSID_DRAG_DROP: GUID = GUID::from_u128(0xc1e53ad4_6675_4f16_b5a0_cf2f6247d1fe);

type GetClassObject = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
type NoArgs = unsafe extern "system" fn() -> HRESULT;

fn dll_path() -> PathBuf {
    if let Ok(p) = std::env::var("ZCOPIER_SHELL_DLL") {
        return PathBuf::from(p);
    }
    // The test binary lives somewhere below target/<profile>/ (the exact
    // layout depends on the cargo version); the DLL is in target/<profile>/.
    let exe = std::env::current_exe().unwrap();
    exe.ancestors()
        .skip(1)
        .map(|d| d.join("zcopier_shell.dll"))
        .find(|p| p.exists())
        .unwrap_or_else(|| panic!("zcopier_shell.dll non trovata sopra {}: esegui `cargo build -p zcopier_shell` e imposta ZCOPIER_SHELL_DLL", exe.display()))
}

fn load() -> HMODULE {
    let p = dll_path();
    assert!(p.exists(), "DLL non trovata: {}", p.display());
    unsafe { LoadLibraryW(&HSTRING::from(p.as_os_str())).unwrap() }
}

fn proc<T>(m: HMODULE, name: &str) -> T {
    let cname = format!("{name}\0");
    let f = unsafe { GetProcAddress(m, PCSTR(cname.as_ptr())) }.unwrap_or_else(|| panic!("{name} non esportata"));
    unsafe { std::mem::transmute_copy(&f) }
}

fn extension(m: HMODULE, clsid: GUID) -> IShellExtInit {
    let get: GetClassObject = proc(m, "DllGetClassObject");
    let mut raw = std::ptr::null_mut();
    unsafe { get(&clsid, &IClassFactory::IID, &mut raw).ok().unwrap() };
    let factory = unsafe { IClassFactory::from_raw(raw) };
    unsafe { factory.CreateInstance::<_, IShellExtInit>(None) }.unwrap()
}

fn data_object(path: &std::path::Path) -> IDataObject {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None).unwrap();
        item.BindToHandler(None, &BHID_DataObject).unwrap()
    }
}

fn pidl(path: &std::path::Path) -> *mut ITEMIDLIST {
    let mut p = std::ptr::null_mut();
    unsafe { SHParseDisplayName(&HSTRING::from(path.as_os_str()), None, &mut p, 0, None).unwrap() };
    p
}

fn temp_tree() -> (PathBuf, PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("zcopier-shell-test-{}", std::process::id()));
    let dir = base.join("cartella");
    std::fs::create_dir_all(&dir).unwrap();
    let file = base.join("file.txt");
    std::fs::write(&file, b"x").unwrap();
    (base, dir, file)
}

#[test]
fn context_and_drag_drop_menus() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let m = load();
    let (base, dir, file) = temp_tree();

    // Right-click on a file: one "Zcopier" submenu with Copy to / Move to.
    let ext = extension(m, CLSID_CONTEXT_MENU);
    unsafe {
        ext.Initialize(None, &data_object(&file), HKEY::default()).unwrap();
        let menu = CreatePopupMenu().unwrap();
        let cm: IContextMenu = ext.cast().unwrap();
        cm.QueryContextMenu(menu, 0, 100, 200, 0).unwrap();
        assert_eq!(GetMenuItemCount(menu), 1);
        let sub = GetSubMenu(menu, 0);
        assert!(!sub.is_invalid());
        assert_eq!(GetMenuItemCount(sub), 5); // 4 items + separator
        // CMF_DEFAULTONLY adds nothing.
        let empty = CreatePopupMenu().unwrap();
        cm.QueryContextMenu(empty, 0, 100, 200, 1).unwrap();
        assert_eq!(GetMenuItemCount(empty), 0);
        let _ = DestroyMenu(menu);
        let _ = DestroyMenu(empty);
    }

    // Right-button drag of the file onto the folder: two items + separator.
    let ext = extension(m, CLSID_DRAG_DROP);
    unsafe {
        let target = pidl(&dir);
        ext.Initialize(Some(target), &data_object(&file), HKEY::default()).unwrap();
        ILFree(Some(target));
        let menu = CreatePopupMenu().unwrap();
        let cm: IContextMenu = ext.cast().unwrap();
        cm.QueryContextMenu(menu, 0, 1, 0x7fff, 0).unwrap();
        assert_eq!(GetMenuItemCount(menu), 4); // 2 items + submenu + separator
        assert_eq!(GetMenuItemCount(GetSubMenu(menu, 2)), 2);
        let mut verb = [0u16; 64];
        cm.GetCommandString(0, 4 /* GCS_VERBW */, None, windows::core::PSTR(verb.as_mut_ptr() as *mut u8), 64).unwrap();
        let n = verb.iter().position(|&c| c == 0).unwrap();
        assert_eq!(String::from_utf16_lossy(&verb[..n]), "zcopier.copyhere");
        let _ = DestroyMenu(menu);
    }

    let _ = std::fs::remove_dir_all(base);
}

/// Writes to HKCU, so it only runs when asked (CI sets ZCOPIER_TEST_REGISTER=1).
#[test]
fn register_and_unregister() {
    if std::env::var("ZCOPIER_TEST_REGISTER").as_deref() != Ok("1") {
        return;
    }
    let m = load();
    let reg: NoArgs = proc(m, "DllRegisterServer");
    let unreg: NoArgs = proc(m, "DllUnregisterServer");
    let key = r"HKCU\Software\Classes\Directory\shellex\DragDropHandlers\Zcopier";
    let exists = || std::process::Command::new("reg").args(["query", key]).output().unwrap().status.success();
    unsafe { reg().ok().unwrap() };
    assert!(exists());
    unsafe { unreg().ok().unwrap() };
    assert!(!exists());
}
