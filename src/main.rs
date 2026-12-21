// show-desktop-tray — 常驻任务栏托盘的"显示桌面"按钮
// 左键单击托盘图标：切换 显示桌面 / 恢复窗口（与 Win+D、系统"显示桌面"等效，可恢复）
// 右键菜单：切换、开机自启开关、退出
#![windows_subsystem = "windows"]

use std::cell::Cell;
use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, POINT, RECT, WPARAM};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, LineTo, MoveToEx, SelectObject, FillRect,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, ICONINFO};
use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, RRF_RT_REG_SZ, REG_SZ,
};
use windows_sys::Win32::Graphics::Gdi::{GetDC, ReleaseDC};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    FindWindowW, GetCursorPos, GetMessageW, GetSystemMetrics, LoadCursorW, MessageBoxW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SendMessageW, SetForegroundWindow,
    TrackPopupMenu, TranslateMessage, HMENU, MSG, SW_SHOWNORMAL, WNDCLASSW,
};

// ── 常量 ────────────────────────────────────────────────
const WM_TRAYICON: u32 = 0x8000 + 1; // WM_APP+1，托盘回调
const ID_TRAY: u32 = 1;
const IDM_TOGGLE: usize = 2001;
const IDM_AUTORUN: usize = 2002;
const IDM_EXIT: usize = 2003;
const WM_COMMAND: u32 = 0x0111;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONUP: u32 = 0x0205;
const MF_STRING: u32 = 0x0;
const MF_SEPARATOR: u32 = 0x800;
const MF_CHECKED: u32 = 0x8;
const TPM_RIGHTBUTTON: u32 = 0x2;
const SW_HIDE_WINDOW: i32 = 0; // ShellExecuteW 的 nShow 用 SW_SHOWNORMAL
const AUTORUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const AUTORUN_NAME: &str = "ShowDesktopTray";
const CLASS_NAME: &str = "ShowDesktopTrayWnd";
const SHOW_DESKTOP_VERB: &str = "shell:::{3080F90D-D7AD-11D9-BD98-0000947B0257}";

thread_local! {
    static TRAY_ADDED: Cell<bool> = const { Cell::new(false) };
}

// ── UTF-16 工具 ─────────────────────────────────────────
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

// ── 自身路径 ────────────────────────────────────────────
fn self_exe_path() -> String {
    unsafe {
        let mut buf = vec![0u16; 1024];
        let n = GetModuleFileNameW(std::ptr::null_mut(), buf.as_mut_ptr(), 1024);
        buf.truncate(n as usize);
        from_wide(&buf)
    }
}

// ── 开机自启（HKCU\...\Run，无需管理员）─────────────────
fn autorun_enabled() -> bool {
    unsafe {
        let mut buf = [0u16; 1024];
        let mut size: u32 = (buf.len() * 2) as u32;
        let key_name = to_wide(AUTORUN_KEY);
        let val_name = to_wide(AUTORUN_NAME);
        let st = RegGetValueW(
            HKEY_CURRENT_USER,
            key_name.as_ptr(),
            val_name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut size,
        );
        if st != 0 {
            return false;
        }
        let cur = from_wide(&buf).replace('/', "\\");
        cur.eq_ignore_ascii_case(&self_exe_path())
    }
}

fn set_autorun(enable: bool) {
    unsafe {
        let key_name = to_wide(AUTORUN_KEY);
        let val_name = to_wide(AUTORUN_NAME);
        if enable {
            let mut hk: HKEY = std::ptr::null_mut();
            if RegCreateKeyW(
                HKEY_CURRENT_USER,
                key_name.as_ptr(),
                &mut hk,
            ) == 0
            {
                let exe: Vec<u16> = self_exe_path().encode_utf16().chain(std::iter::once(0)).collect();
                RegSetValueExW(
                    hk,
                    val_name.as_ptr(),
                    0,
                    REG_SZ,
                    exe.as_ptr() as *const _,
                    (exe.len() * 2) as u32,
                );
                RegCloseKey(hk);
            }
        } else {
            let mut hk: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, key_name.as_ptr(), 0, KEY_WRITE, &mut hk) == 0 {
                RegDeleteValueW(hk, val_name.as_ptr());
                RegCloseKey(hk);
            }
        }
    }
}

// ── 托盘图标 ────────────────────────────────────────────
unsafe fn add_tray_icon(hwnd: HWND, hicon: windows_sys::Win32::UI::WindowsAndMessaging::HICON) {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = ID_TRAY;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAYICON;
    nid.hIcon = hicon;
    let tip: Vec<u16> = "显示桌面：点一下收起窗口，再点恢复".encode_utf16().collect();
    let n = tip.len().min(nid.szTip.len() - 1);
    nid.szTip[..n].copy_from_slice(&tip[..n]);
    Shell_NotifyIconW(NIM_ADD, &nid);
    TRAY_ADDED.with(|f| f.set(true));
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = ID_TRAY;
    Shell_NotifyIconW(NIM_DELETE, &nid);
    TRAY_ADDED.with(|f| f.set(false));
}

// ── 核心动作：切换桌面 ──────────────────────────────────
// 首选：ShellExecute 官方 shell 动词 {3080F90D-…}（即系统"显示桌面"命令，可切换可恢复）
// 兜底：向 Progman 发送 WM_COMMAND 419（Explorer 内部的 ToggleDesktop 命令）
fn toggle_desktop() {
    unsafe {
        let verb = to_wide(SHOW_DESKTOP_VERB);
        let res = ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            verb.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
        if (res as usize) <= 32 {
            // 兜底路径
            let progman = to_wide("Progman");
            let hwnd = FindWindowW(progman.as_ptr(), std::ptr::null());
            if !hwnd.is_null() {
                SendMessageW(hwnd, WM_COMMAND, 419 as WPARAM, 0 as LPARAM);
            }
        }
    }
}

// ── 绘制托盘图标（深蓝底 + 白色"桌面"横线）─────────────
unsafe fn create_tray_icon() -> windows_sys::Win32::UI::WindowsAndMessaging::HICON {
    let size = GetSystemMetrics(49).max(16); // SM_CXSMICON
    let hdc = GetDC(std::ptr::null_mut());
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, size, size);
    let old = SelectObject(mem, bmp);

    // 背景填充深蓝 RGB(32,80,160) → COLORREF 0x00BBGGRR = 0xA05020
    let bg = CreateSolidBrush(0xA05020);
    let rc = RECT { left: 0, top: 0, right: size, bottom: size };
    FillRect(mem, &rc, bg);
    DeleteObject(bg);

    // 白色横线表示桌面
    let pen = CreatePen(0, (size / 8).max(1), 0x00FFFFFF);
    let old_pen = SelectObject(mem, pen);
    MoveToEx(mem, size / 5, size * 3 / 4, std::ptr::null_mut());
    LineTo(mem, size * 4 / 5, size * 3 / 4);
    SelectObject(mem, old_pen);
    DeleteObject(pen);

    SelectObject(mem, old);
    DeleteDC(mem);
    ReleaseDC(std::ptr::null_mut(), hdc);

    let mask = CreateBitmap(size, size, 1, 1, std::ptr::null());
    let info = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask,
        hbmColor: bmp,
    };
    let hicon = CreateIconIndirect(&info);
    DeleteObject(mask);
    DeleteObject(bmp);
    hicon
}

// ── 右键菜单 ────────────────────────────────────────────
unsafe fn show_context_menu(hwnd: HWND) {
    let menu: HMENU = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, IDM_TOGGLE, to_wide("切换显示桌面").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    let flags = if autorun_enabled() { MF_STRING | MF_CHECKED } else { MF_STRING };
    AppendMenuW(menu, flags, IDM_AUTORUN, to_wide("开机自启").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    AppendMenuW(menu, MF_STRING, IDM_EXIT, to_wide("退出").as_ptr());

    let mut pt = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd); // 必须前置，否则菜单点不中
    TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, std::ptr::null());
    post_message_w_null(hwnd);
    DestroyMenu(menu);
}

unsafe fn post_message_w_null(hwnd: HWND) {
    // 发 WM_NULL 让菜单正确关闭
    windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(hwnd, 0x0000, 0, 0);
}

// ── 窗口过程 ────────────────────────────────────────────
unsafe extern "system" fn wndproc(
    hwnd: HWND,
    umsg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    match umsg {
        WM_TRAYICON => {
            let ev = (lparam & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP {
                toggle_desktop();
            } else if ev == WM_RBUTTONUP {
                show_context_menu(hwnd);
            }
            0
        }
        WM_COMMAND => {
            match (wparam & 0xFFFF) as usize {
                IDM_TOGGLE => toggle_desktop(),
                IDM_AUTORUN => {
                    let en = autorun_enabled();
                    set_autorun(!en);
                    let text = if !en { "已开启开机自启。" } else { "已关闭开机自启。" };
                    let t: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
                    let cap: Vec<u16> = "开机自启".encode_utf16().chain(std::iter::once(0)).collect();
                    MessageBoxW(hwnd, t.as_ptr(), cap.as_ptr(), 0x40);
                }
                IDM_EXIT => {
                    remove_tray_icon(hwnd);
                    PostQuitMessage(0);
                }
                _ => {}
            }
            0
        }
        _ => DefWindowProcW(hwnd, umsg, wparam, lparam),
    }
}

// ── 主入口 ──────────────────────────────────────────────
fn main() {
    unsafe {
        // 单实例保护
        let mutex_name = to_wide("Global\\ShowDesktopTray_SingleInstance");
        let _mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if GetLastError() == 183 {
            return; // 已在运行
        }

        let hinst = GetModuleHandleW(std::ptr::null());
        let wm_taskbarcreated = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());

        let class_name = to_wide(CLASS_NAME);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = hinst;
        wc.hCursor = LoadCursorW(std::ptr::null_mut(), 32512 as _); // IDC_ARROW
        wc.lpszClassName = class_name.as_ptr();
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            to_wide("ShowDesktopTray").as_ptr(),
            0,
            0, 0, 0, 0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );

        let hicon = create_tray_icon();
        add_tray_icon(hwnd, hicon);

        // 若已有自启项但路径过期则修正
        if autorun_enabled() {
            set_autorun(true);
        }

        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
            if m.message == wm_taskbarcreated {
                // explorer 重启后重建托盘图标
                remove_tray_icon(m.hwnd);
                add_tray_icon(m.hwnd, hicon);
                continue;
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

// 引用 SW_SHOWNORMAL 常量（避免未使用告警路径）
#[allow(dead_code)]
const _SW: i32 = SW_SHOWNORMAL;
const _: i32 = SW_HIDE_WINDOW;
