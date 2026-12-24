//! Окна и очередь событий. Оконная процедура только складывает события в очередь:
//! так Windows не может войти в наш код повторно посреди обработки.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::Ordering::Relaxed;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

pub struct Ev {
    pub hwnd: HWND,
    pub msg: u32,
    pub w: usize,
    pub l: isize,
    pub ctrl: bool,
    pub shift: bool,
}

thread_local! {
    static QUEUE: RefCell<VecDeque<Ev>> = const { RefCell::new(VecDeque::new()) };
    static CURSOR: Cell<HCURSOR> = Cell::new(HCURSOR::default());
    static TASKBAR: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
}

pub const WM_TRAY: u32 = WM_APP + 3;
/// Проводник перезапустился, иконку в трее надо вернуть.
pub const WM_TASKBAR: u32 = WM_APP + 4;

pub const MAIN: PCWSTR = w!("FnshotMain");
const POPUP: PCWSTR = w!("FnshotPopup");
pub const DIALOG: PCWSTR = w!("FnshotDialog");

pub fn next() -> Option<Ev> {
    QUEUE.with_borrow_mut(|q| q.pop_front())
}

pub fn set_cursor(id: PCWSTR) {
    unsafe {
        let c = LoadCursorW(None, id).unwrap_or_default();
        CURSOR.set(c);
        SetCursor(Some(c));
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let push = |msg| {
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        let e = Ev { hwnd, msg, w: wp.0, l: lp.0, ctrl: down(VK_CONTROL), shift: down(VK_SHIFT) };
        QUEUE.with_borrow_mut(|q| q.push_back(e));
    };
    match msg {
        WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
            unsafe { SetCursor(Some(CURSOR.get())) };
            return LRESULT(1);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONUP | WM_MOUSEWHEEL
        | WM_KEYDOWN | WM_CHAR | WM_CLOSE => {
            push(msg);
            return LRESULT(0);
        }
        WM_APP..=0xBFFF => {
            push(msg);
            return LRESULT(0);
        }
        _ if msg == TASKBAR.with(|m| *m) => unsafe {
            // Это сообщение приходит в обход очереди, поэтому пересылаем его себе.
            let _ = PostMessageW(Some(hwnd), WM_TASKBAR, WPARAM(0), LPARAM(0));
        },
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// Окно выбора клавиши: его можно таскать за любое место, а в фокусе оно слушает клавиши.
unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ACTIVATE => crate::hook::LEARNING.store(wp.0 & 0xFFFF != 0, Relaxed),
        WM_DESTROY => crate::hook::LEARNING.store(false, Relaxed),
        _ => {}
    }
    unsafe { proc(hwnd, msg, wp, lp) }
}

pub fn register() -> Result<()> {
    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None)?.into();
        for (name, f, style) in [
            (MAIN, proc as unsafe extern "system" fn(_, _, _, _) -> _, WNDCLASS_STYLES(0)),
            (POPUP, proc, CS_DBLCLKS),
            (DIALOG, dialog, WNDCLASS_STYLES(0)),
        ] {
            let class = WNDCLASSW {
                style,
                lpfnWndProc: Some(f),
                hInstance: hinst,
                hIcon: LoadIconW(Some(hinst), PCWSTR(1 as _)).unwrap_or_default(),
                lpszClassName: name,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(windows::core::Error::from_thread());
            }
        }
        Ok(())
    }
}

/// Скрытое окно, которое принимает сообщения трея и хука.
pub fn main_window() -> Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        CreateWindowExW(WS_EX_TOOLWINDOW, MAIN, w!("Fnshot"), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst.into()), None)
    }
}

/// Прозрачное окно без рамки; закрывается вместе со значением.
pub struct Win(pub HWND);

impl Win {
    pub fn new(ex: WINDOW_EX_STYLE, x: i32, y: i32, w: i32, h: i32) -> Result<Self> {
        Self::class(POPUP, ex, x, y, w, h)
    }

    pub fn class(class: PCWSTR, ex: WINDOW_EX_STYLE, x: i32, y: i32, w: i32, h: i32) -> Result<Self> {
        unsafe {
            let hinst = GetModuleHandleW(None)?;
            let ex = ex | WS_EX_NOREDIRECTIONBITMAP;
            CreateWindowExW(ex, class, w!("Fnshot"), WS_POPUP, x, y, w, h, None, None, Some(hinst.into()), None).map(Win)
        }
    }

    pub fn show(&self, activate: bool) {
        unsafe {
            let _ = ShowWindow(self.0, if activate { SW_SHOW } else { SW_SHOWNOACTIVATE });
        }
        if activate {
            self.focus();
        }
    }

    /// Windows не даёт фоновым программам забирать фокус просто так,
    /// но разрешает тем, от кого пришёл последний ввод. Шлём пустое движение мыши.
    fn focus(&self) {
        unsafe {
            let nudge = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
            SendInput(&[nudge], size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(self.0);
            let front = GetForegroundWindow();
            if front != self.0 {
                let (me, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(front, None));
                let _ = AttachThreadInput(me, other, true);
                let _ = SetForegroundWindow(self.0);
                let _ = AttachThreadInput(me, other, false);
            }
            let _ = SetFocus(Some(self.0));
        }
    }

    /// Возвращает окно на самый верх, не забирая фокус.
    pub fn raise(&self) {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        let _ = unsafe { SetWindowPos(self.0, Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
    }

    pub fn capture(&self) {
        unsafe { SetCapture(self.0) };
    }

    pub fn release(&self) {
        let _ = unsafe { ReleaseCapture() };
    }
}

impl Drop for Win {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}
