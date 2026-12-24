//! Иконка в трее и её меню.
use crate::config;
use crate::gfx::{pcw, wide};
use crate::lang::tr;
use crate::win::WM_TRAY;
use windows::Win32::Foundation::{HINSTANCE, HWND, POINT};
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCSTR, PCWSTR, w};

#[derive(Clone, Copy, PartialEq)]
pub enum Cmd {
    Snap = 1,
    Bind,
    Folder,
    Autostart,
    Quit,
}

fn data(hwnd: HWND, key: &str) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        ..Default::default()
    };
    fill(&mut d.szTip, &format!("Fnshot: {key}"));
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let (w, h) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        if let Ok(i) = LoadImageW(Some(hinst), PCWSTR(1 as _), IMAGE_ICON, w, h, LR_SHARED) {
            d.hIcon = HICON(i.0);
        }
    }
    d
}

fn fill(to: &mut [u16], s: &str) {
    let max = to.len() - 1;
    for (a, b) in to[..max].iter_mut().zip(s.encode_utf16()) {
        *a = b;
    }
}

pub fn add(hwnd: HWND, key: &str) {
    let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &data(hwnd, key)) };
}

pub fn rename(hwnd: HWND, key: &str) {
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data(hwnd, key)) };
}

pub fn remove(hwnd: HWND) {
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data(hwnd, "")) };
}

/// Системное сообщение об ошибке: работает, даже если сломалась графика.
pub fn complain(hwnd: HWND, text: &str) {
    let mut d = data(hwnd, "");
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_ERROR;
    fill(&mut d.szInfoTitle, "Fnshot");
    fill(&mut d.szInfo, text);
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
}

/// Просит Windows красить меню под тему системы. Функция без имени, поэтому берём её
/// по номеру; если её нет, меню просто останется светлым.
pub fn follow_theme() {
    unsafe {
        if let Ok(lib) = LoadLibraryW(w!("uxtheme.dll"))
            && let Some(f) = GetProcAddress(lib, PCSTR(135 as _))
        {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set_mode(1);
        }
    }
}

pub fn menu(hwnd: HWND, key: &str) -> Option<Cmd> {
    unsafe {
        let m = CreatePopupMenu().ok()?;
        let add = |cmd: Cmd, text: &str, flags| {
            let t = wide(text);
            let _ = AppendMenuW(m, MF_STRING | flags, cmd as usize, pcw(&t));
        };
        let line = || {
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        };
        add(Cmd::Snap, &format!("{}\t{key}", tr("Сделать снимок", "Take screenshot")), MF_ENABLED);
        add(Cmd::Bind, tr("Сменить клавишу…", "Change key…"), MF_ENABLED);
        add(Cmd::Folder, tr("Папка со снимками", "Screenshots folder"), MF_ENABLED);
        line();
        let on = if config::autostart() { MF_CHECKED } else { MF_UNCHECKED };
        add(Cmd::Autostart, tr("Запускать вместе с Windows", "Start with Windows"), on);
        line();
        add(Cmd::Quit, tr("Выход", "Quit"), MF_ENABLED);
        let _ = SetMenuDefaultItem(m, Cmd::Snap as u32, 0);

        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Без этого меню не закроется по клику мимо.
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, hwnd, None).0;
        let _ = DestroyMenu(m);
        [Cmd::Snap, Cmd::Bind, Cmd::Folder, Cmd::Autostart, Cmd::Quit]
            .into_iter()
            .find(|c| *c as i32 == id)
    }
}
