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
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, GetMenuDefaultItem, GetMenuItemCount, GetSubMenu, GET_MENU_DEFAULT_ITEM_FLAGS,
};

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
        .unwrap_or_else(|| panic!("zcopier_shell.dll not found above {}: run `cargo build -p zcopier_shell` and set ZCOPIER_SHELL_DLL", exe.display()))
}

fn load() -> HMODULE {
    let p = dll_path();
    assert!(p.exists(), "DLL not found: {}", p.display());
    unsafe { LoadLibraryW(&HSTRING::from(p.as_os_str())).unwrap() }
}

fn proc<T>(m: HMODULE, name: &str) -> T {
    let cname = format!("{name}\0");
    let f = unsafe { GetProcAddress(m, PCSTR(cname.as_ptr())) }.unwrap_or_else(|| panic!("{name} not exported"));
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

fn verb_of(cm: &IContextMenu, id: usize) -> String {
    let mut verb = [0u16; 64];
    unsafe { cm.GetCommandString(id, 4 /* GCS_VERBW */, None, windows::core::PSTR(verb.as_mut_ptr() as *mut u8), 64).unwrap() };
    let n = verb.iter().position(|&c| c == 0).unwrap();
    String::from_utf16_lossy(&verb[..n])
}

/// Each test gets its own tree: tests run in parallel and clean up after themselves.
fn temp_tree(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("zcopier-shell-test-{name}-{}", std::process::id()));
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
    let (base, dir, file) = temp_tree("menus");

    // Right-click on a file: "Copia/Sposta con Zcopier..." plus the queue submenu.
    let ext = extension(m, CLSID_CONTEXT_MENU);
    unsafe {
        ext.Initialize(None, &data_object(&file), HKEY::default()).unwrap();
        let menu = CreatePopupMenu().unwrap();
        let cm: IContextMenu = ext.cast().unwrap();
        cm.QueryContextMenu(menu, 0, 100, 200, 0).unwrap();
        assert_eq!(GetMenuItemCount(menu), 3); // 2 items + submenu
        assert_eq!(verb_of(&cm, 0), "zcopier.copyto");
        assert_eq!(verb_of(&cm, 1), "zcopier.moveto");
        let sub = GetSubMenu(menu, 2);
        assert!(!sub.is_invalid());
        // 2 "in fondo" + separator + 2 "in cima" + separator + "Manage presets..."
        // (no presets saved on the test machine unless the preset test runs).
        let n = GetMenuItemCount(sub);
        assert!(n == 7 || n > 8, "{n}");
        if n == 7 {
            assert_eq!(verb_of(&cm, 2), "zcopier.copyto.end");
            assert_eq!(verb_of(&cm, 4), "zcopier.copyto.top");
            assert_eq!(verb_of(&cm, 6), "zcopier.presets");
        }
        // CMF_DEFAULTONLY adds nothing.
        let empty = CreatePopupMenu().unwrap();
        cm.QueryContextMenu(empty, 0, 100, 200, 1).unwrap();
        assert_eq!(GetMenuItemCount(empty), 0);
        let _ = DestroyMenu(menu);
        let _ = DestroyMenu(empty);
    }

    // Right-button drag of the file onto the folder: Copia qui / Sposta qui,
    // two queue submenus and a separator.
    let ext = extension(m, CLSID_DRAG_DROP);
    unsafe {
        let target = pidl(&dir);
        ext.Initialize(Some(target), &data_object(&file), HKEY::default()).unwrap();
        ILFree(Some(target));
        let menu = CreatePopupMenu().unwrap();
        let cm: IContextMenu = ext.cast().unwrap();
        cm.QueryContextMenu(menu, 0, 1, 0x7fff, 0).unwrap();
        assert_eq!(GetMenuItemCount(menu), 5); // 2 items + 2 submenus + separator
        assert_eq!(GetMenuItemCount(GetSubMenu(menu, 2)), 2);
        assert_eq!(GetMenuItemCount(GetSubMenu(menu, 3)), 2);
        assert_eq!(verb_of(&cm, 0), "zcopier.copyhere");
        assert_eq!(verb_of(&cm, 1), "zcopier.movehere");
        assert_eq!(verb_of(&cm, 2), "zcopier.copyhere.end");
        assert_eq!(verb_of(&cm, 5), "zcopier.movehere.top");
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

fn reg(args: &[&str]) {
    let ok = std::process::Command::new("reg").args(args).output().unwrap().status.success();
    assert!(ok, "reg {args:?}");
}

/// "Usa Zcopier al posto di Windows": a plain drop (CMF_DEFAULTONLY) gets one
/// default item only when HKCU\Software\Zcopier DefaultHandler = 1 and
/// zcopier.exe sits next to the DLL. Writes to HKCU, so it only runs when asked.
#[test]
fn default_handler_takes_plain_drop() {
    if std::env::var("ZCOPIER_TEST_REGISTER").as_deref() != Ok("1") {
        return;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let (base, dir, file) = temp_tree("default");
    // A private copy of the DLL with a stand-in zcopier.exe beside it.
    let bin = base.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let dll = bin.join("zcopier_shell_default_test.dll");
    std::fs::copy(dll_path(), &dll).unwrap();
    std::fs::write(bin.join("zcopier.exe"), b"").unwrap();
    let m = unsafe { LoadLibraryW(&HSTRING::from(dll.as_os_str())).unwrap() };

    let key = r"HKCU\Software\Zcopier";
    let query = |flag: &str| unsafe {
        reg(&["add", key, "/v", "DefaultHandler", "/t", "REG_DWORD", "/d", flag, "/f"]);
        let ext = extension(m, CLSID_DRAG_DROP);
        let target = pidl(&dir);
        ext.Initialize(Some(target), &data_object(&file), HKEY::default()).unwrap();
        ILFree(Some(target));
        let menu = CreatePopupMenu().unwrap();
        let cm: IContextMenu = ext.cast().unwrap();
        cm.QueryContextMenu(menu, 0, 1, 0x7fff, 1 /* CMF_DEFAULTONLY */).unwrap();
        let count = GetMenuItemCount(menu);
        let default = GetMenuDefaultItem(menu, 0, GET_MENU_DEFAULT_ITEM_FLAGS(0));
        let verb = if count > 0 { verb_of(&cm, 0) } else { String::new() };
        let _ = DestroyMenu(menu);
        (count, default, verb)
    };
    // Full drag and drop menu, as some Windows versions build it for a plain
    // drop: returns the verb of the default item, if it is one of Zcopier's.
    let full = |flag: &str| unsafe {
        reg(&["add", key, "/v", "DefaultHandler", "/t", "REG_DWORD", "/d", flag, "/f"]);
        let ext = extension(m, CLSID_DRAG_DROP);
        let target = pidl(&dir);
        ext.Initialize(Some(target), &data_object(&file), HKEY::default()).unwrap();
        ILFree(Some(target));
        let menu = CreatePopupMenu().unwrap();
        let cm: IContextMenu = ext.cast().unwrap();
        cm.QueryContextMenu(menu, 0, 100, 0x7fff, 0).unwrap();
        let default = GetMenuDefaultItem(menu, 0, GET_MENU_DEFAULT_ITEM_FLAGS(0));
        let verb = if default != u32::MAX { verb_of(&cm, (default - 100) as usize) } else { String::new() };
        let _ = DestroyMenu(menu);
        verb
    };

    let off = query("0");
    let on = query("1");
    let full_off = full("0");
    let full_on = full("1");
    reg(&["delete", key, "/v", "DefaultHandler", "/f"]);
    let _ = std::fs::remove_dir_all(&base);

    assert_eq!(off.0, 0, "switched off: Explorer keeps the drop");
    assert_eq!(on.0, 1);
    assert_eq!(on.1, 1, "the Zcopier item is the default");
    // Same drive and no modifier keys: a move, like Explorer (unless the data
    // object says it was a copy).
    assert!(on.2 == "zcopier.movehere" || on.2 == "zcopier.copyhere", "{}", on.2);
    assert_eq!(full_off, "", "switched off: Windows keeps the default");
    assert_eq!(full_on, on.2, "full menu: the same Zcopier item is the default");
}

/// Presets saved by the app (HKCU\Software\Zcopier Presets) come first in the
/// Zcopier submenu, under a heading. Writes to HKCU, so it only runs when asked.
#[test]
fn presets_in_the_submenu() {
    if std::env::var("ZCOPIER_TEST_REGISTER").as_deref() != Ok("1") {
        return;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let m = load();
    let (base, _dir, file) = temp_tree("presets");
    let key = r"HKCU\Software\Zcopier";
    let value = "copy\tnow\t\tC:\\Backup\tCopy to Backup & more|move\ttop\tskip\tD:\\Archive\tMove to Archive|bad line";
    reg(&["add", key, "/v", "Presets", "/t", "REG_MULTI_SZ", "/s", "|", "/d", value, "/f"]);
    let ext = extension(m, CLSID_CONTEXT_MENU);
    let (count, verbs) = unsafe {
        ext.Initialize(None, &data_object(&file), HKEY::default()).unwrap();
        let menu = CreatePopupMenu().unwrap();
        let cm: IContextMenu = ext.cast().unwrap();
        cm.QueryContextMenu(menu, 0, 100, 0x7fff, 0).unwrap();
        let sub = GetSubMenu(menu, 2);
        let count = GetMenuItemCount(sub);
        let verbs: Vec<String> = (0..9).map(|i| verb_of(&cm, i)).collect();
        let _ = DestroyMenu(menu);
        (count, verbs)
    };
    reg(&["delete", key, "/v", "Presets", "/f"]);
    let _ = std::fs::remove_dir_all(base);
    // heading + 2 presets + separator + 2 end + separator + 2 top + separator + manage
    assert_eq!(count, 11);
    assert_eq!(verbs[2], "zcopier.preset.0");
    assert_eq!(verbs[3], "zcopier.preset.1");
    assert_eq!(verbs[4], "zcopier.copyto.end");
    assert_eq!(verbs[8], "zcopier.presets");
}
