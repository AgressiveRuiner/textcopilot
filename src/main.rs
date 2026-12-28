#![windows_subsystem = "windows"]

use std::process::ExitCode;

use textcopilot::{
    app,
    autostart::{self, State, TASK_NAME},
    config::{Config, Paths},
    i18n::{self, tr},
    log, trf,
};
use windows::{
    Win32::{
        System::Console::{ATTACH_PARENT_PROCESS, AttachConsole},
        UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
    },
    core::{HSTRING, w},
};

fn help() -> String {
    let options = tr(
        "
  textcopilot.exe                      запустить в трее
  textcopilot.exe --install-autostart  запускать при входе в Windows
  textcopilot.exe --remove-autostart   убрать автозапуск
  textcopilot.exe --status             показать состояние",
        "
  textcopilot.exe                      start in the tray
  textcopilot.exe --install-autostart  start when you sign in to Windows
  textcopilot.exe --remove-autostart   turn autostart off
  textcopilot.exe --status             show the current state",
        "
  textcopilot.exe                      pornește în zona de notificare
  textcopilot.exe --install-autostart  pornește la conectarea în Windows
  textcopilot.exe --remove-autostart   dezactivează pornirea automată
  textcopilot.exe --status             afișează starea",
    );
    format!("{}\n{options}", autostart::about())
}

fn main() -> ExitCode {
    // При ошибке в config.toml остаётся язык Windows.
    i18n::set(i18n::Setting::Auto);
    if let Some(config) = Paths::resolve().ok().and_then(|p| Config::load(&p.config).ok()) {
        i18n::set(config.language);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        [] => return start(),
        ["--install-autostart"] => console(|| {
            autostart::install().map_err(|e| e.to_string())?;
            println!(
                "{}",
                trf!(
                    "Автозапуск включён, задача «{TASK_NAME}»",
                    "Autostart is on, task “{TASK_NAME}”",
                    "Pornirea automată este activată, sarcina „{TASK_NAME}”"
                )
            );
            Ok(())
        }),
        ["--remove-autostart"] => console(|| {
            autostart::remove().map_err(|e| e.to_string())?;
            println!("{}", tr("Автозапуск выключен", "Autostart is off", "Pornirea automată este dezactivată"));
            Ok(())
        }),
        ["--status"] => console(status),
        ["--help" | "-h"] => console(|| {
            println!("{}", help());
            Ok(())
        }),
        _ => console(|| {
            Err(format!("{}\n\n{}", tr("Неизвестные параметры", "Unknown arguments", "Parametri necunoscuți"), help()))
        }),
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
    let running = if app::is_running() {
        tr("запущена", "running", "pornit")
    } else {
        tr("не запущена", "not running", "oprit")
    };
    let line = |ru, en, ro, value: &str| println!("{:<18}{value}", tr(ru, en, ro));
    line("Программа:", "Program:", "Program:", running);
    let autostart = match autostart::state().map_err(|e| e.to_string())? {
        State::Enabled => tr("включён", "on", "activată").to_owned(),
        State::Disabled => tr(
            "задача выключена в Планировщике",
            "the task is disabled in Task Scheduler",
            "sarcina este dezactivată în Task Scheduler",
        )
        .to_owned(),
        State::OtherExecutable(path) => trf!(
            "задача запускает другой файл: {path}",
            "the task starts another file: {path}",
            "sarcina pornește alt fișier: {path}"
        ),
        State::Missing => tr("выключен", "off", "dezactivată").to_owned(),
    };
    line("Автозапуск:", "Autostart:", "Pornire automată:", &autostart);
    line("Профиль:", "Profile:", "Profil:", &paths.profile.display().to_string());
    line("Конфиг:", "Config:", "Configurație:", &paths.config.display().to_string());
    if paths.config.exists() {
        Config::load(&paths.config).map_err(|e| e.to_string())?;
        line("", "", "", tr("без ошибок", "no errors", "fără erori"));
    } else {
        line(
            "",
            "",
            "",
            tr("появится при первом запуске", "will be created on first start", "va fi creată la prima pornire"),
        );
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
