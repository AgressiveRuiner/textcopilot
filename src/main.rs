#![windows_subsystem = "windows"]

use std::process::ExitCode;

use textcopilot::{
    app,
    autostart::{self, State, TASK_NAME},
    config::{Config, Paths},
    log,
};
use windows::{
    Win32::{
        System::Console::{ATTACH_PARENT_PROCESS, AttachConsole},
        UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
    },
    core::{HSTRING, w},
};

const HELP: &str = "\
TextCopilot: правка текста и перевод EN → RU/RO по горячей клавише

  textcopilot.exe                      запустить в трее
  textcopilot.exe --install-autostart  запускать при входе в Windows
  textcopilot.exe --remove-autostart   убрать автозапуск
  textcopilot.exe --status             показать состояние";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        [] => return start(),
        ["--install-autostart"] => console(|| {
            autostart::install().map_err(|e| e.to_string())?;
            println!("Автозапуск включён, задача «{TASK_NAME}»");
            Ok(())
        }),
        ["--remove-autostart"] => console(|| {
            autostart::remove().map_err(|e| e.to_string())?;
            println!("Автозапуск выключен");
            Ok(())
        }),
        ["--status"] => console(status),
        ["--help" | "-h"] => console(|| {
            println!("{HELP}");
            Ok(())
        }),
        _ => console(|| Err(format!("Неизвестные параметры\n\n{HELP}"))),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// У программы нет своей консоли: печатаем в ту, из которой её запустили.
fn console(command: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
    println!();
    command()
}

fn status() -> Result<(), String> {
    let paths = Paths::resolve().map_err(|e| e.to_string())?;
    println!("Программа:  {}", if app::is_running() { "запущена" } else { "не запущена" });
    let autostart = match autostart::state().map_err(|e| e.to_string())? {
        State::Enabled => "включён".to_owned(),
        State::Disabled => "задача выключена в Планировщике".to_owned(),
        State::OtherExecutable(path) => format!("задача запускает другой файл: {path}"),
        State::Missing => "выключен".to_owned(),
    };
    println!("Автозапуск: {autostart}");
    println!("Профиль:    {}", paths.profile.display());
    println!("Конфиг:     {}", paths.config.display());
    if paths.config.exists() {
        Config::load(&paths.config).map_err(|e| e.to_string())?;
        println!("            без ошибок");
    } else {
        println!("            появится при первом запуске");
    }
    Ok(())
}

fn start() -> ExitCode {
    // В журнал идёт только место паники: её текст может содержать пользовательские данные.
    std::panic::set_hook(Box::new(|info| {
        if let Some(place) = info.location() {
            log::event(&format!("внутренняя ошибка: {}:{}", place.file(), place.line()));
        }
    }));
    match Paths::resolve().map_err(|e| e.to_string()).and_then(app::run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            unsafe {
                MessageBoxW(None, &HSTRING::from(e.as_str()), w!("TextCopilot"), MB_OK | MB_ICONERROR);
            }
            ExitCode::FAILURE
        }
    }
}
