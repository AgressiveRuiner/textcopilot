//! Активное окно, проверка исключений и имитация Ctrl+C / Ctrl+V.

use std::{
    mem::size_of,
    path::Path,
    thread::sleep,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM},
        System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
                MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN,
                VK_SHIFT,
            },
            Shell::{QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState},
            WindowsAndMessaging::{
                EnumChildWindows, GetForegroundWindow, GetWindowThreadProcessId, IsWindow, SetForegroundWindow,
            },
        },
    },
    core::{BOOL, PWSTR},
};

pub const KEY_C: VIRTUAL_KEY = VIRTUAL_KEY(0x43);
pub const KEY_V: VIRTUAL_KEY = VIRTUAL_KEY(0x56);
pub const KEY_Z: VIRTUAL_KEY = VIRTUAL_KEY(0x5A);

/// Окно, из которого взят текст.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    window: isize,
    pub pid: u32,
    /// Имя файла процесса. `None`, если Windows его не сообщила.
    pub exe: Option<String>,
}

impl Target {
    pub fn current() -> Option<Self> {
        let window = unsafe { GetForegroundWindow() };
        if window.is_invalid() {
            return None;
        }
        let mut pid = pid_of(window);
        let mut exe = exe_name(pid);
        // Приложения из Store живут внутри чужого окна-рамки.
        if exe.as_deref().is_some_and(|e| e.eq_ignore_ascii_case("ApplicationFrameHost.exe"))
            && let Some(inner) = hosted_pid(window, pid)
        {
            pid = inner;
            exe = exe_name(pid);
        }
        Some(Self { window: window.0 as isize, pid, exe })
    }

    #[cfg(test)]
    pub fn none() -> Self {
        Self { window: 0, pid: 0, exe: None }
    }

    fn hwnd(&self) -> HWND {
        HWND(self.window as *mut _)
    }

    pub fn is_foreground(&self) -> bool {
        unsafe { GetForegroundWindow() == self.hwnd() }
    }

    /// Возвращает фокус окну. `false`, если окно закрыто или Windows не отдала фокус.
    pub fn activate(&self) -> bool {
        if self.is_foreground() {
            return true;
        }
        unsafe {
            if !IsWindow(Some(self.hwnd())).as_bool() {
                return false;
            }
            let _ = SetForegroundWindow(self.hwnd());
        }
        wait_until(Duration::from_millis(500), || self.is_foreground())
    }
}

fn pid_of(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

fn exe_name(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        result.ok()?;
        let path = String::from_utf16_lossy(&buffer[..len as usize]);
        Some(Path::new(&path).file_name()?.to_string_lossy().into_owned())
    }
}

fn hosted_pid(frame: HWND, frame_pid: u32) -> Option<u32> {
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        let search = unsafe { &mut *(data.0 as *mut (u32, Option<u32>)) };
        let pid = pid_of(window);
        if pid != search.0 {
            search.1 = Some(pid);
            return false.into();
        }
        true.into()
    }
    let mut search = (frame_pid, None);
    unsafe {
        let _ = EnumChildWindows(Some(frame), Some(visit), LPARAM(&raw mut search as isize));
    }
    search.1
}

/// Открыта ли игра, презентация или другое полноэкранное приложение.
pub fn is_fullscreen_app() -> bool {
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN)
}

/// Ждёт, пока пользователь отпустит модификаторы: иначе вместо Ctrl+C получится Ctrl+Shift+C.
pub fn wait_for_modifiers() -> bool {
    let up = || {
        [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].iter().all(|k| unsafe { GetAsyncKeyState(k.0.into()) } >= 0)
    };
    wait_until(Duration::from_secs(2), up)
}

/// Нажимает Ctrl+`key`. Коды виртуальных клавиш не зависят от раскладки.
pub fn press_ctrl(key: VIRTUAL_KEY) -> bool {
    let input = |vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: unsafe { MapVirtualKeyW(vk.0.into(), MAPVK_VK_TO_VSC) } as u16,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let down = KEYBD_EVENT_FLAGS(0);
    let inputs =
        [input(VK_CONTROL, down), input(key, down), input(key, KEYEVENTF_KEYUP), input(VK_CONTROL, KEYEVENTF_KEYUP)];
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) as usize == inputs.len() }
}

pub fn wait_until(limit: Duration, ready: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if ready() {
            return true;
        }
        if start.elapsed() >= limit {
            return false;
        }
        sleep(Duration::from_millis(10));
    }
}
