//! Показывает окно программы с готовым текстом: так сняты картинки для README.
//!
//! `cargo run --example popup -- translate|fix|error [секунды]`

use textcopilot::popup::{Content, Popup};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PostQuitMessage, SetTimer, TranslateMessage, WM_TIMER,
};

fn main() {
    let mut args = std::env::args().skip(1);
    let content = match args.next().as_deref() {
        Some("fix") => Content::Fix {
            original: "Превет, как дила? Я завтра преду к вам в офис.".into(),
            fixed: "Привет, как дела? Я завтра приду к вам в офис.".into(),
            note: String::new(),
        },
        Some("error") => Content::Message {
            text: "Нет ключа API. Откройте config.toml и добавьте его.".into(),
            error: true,
        },
        _ => Content::Translation {
            ru: "Пожалуйста, отправьте отчёт завтра, это важно.".into(),
            ro: "Vă rog să trimiteți raportul mâine, este important.".into(),
        },
    };
    let seconds = args.next().and_then(|s| s.parse().ok()).unwrap_or(10);
    let mut popup = Popup::new().expect("окно");
    popup.show(&content, 0).expect("показ");
    unsafe {
        // Таймер без окна: приходит прямо в очередь.
        let timer = SetTimer(None, 0, seconds * 1000, None);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if message.message == WM_TIMER && message.wParam.0 == timer {
                PostQuitMessage(0);
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
