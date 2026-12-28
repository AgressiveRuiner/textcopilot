//! Автозапуск через Планировщик заданий Windows, без прав администратора.
//!
//! `schtasks /SC ONLOGON` создаёт триггер «при входе любого пользователя», и обычному
//! пользователю в этом отказывают. Поэтому задача регистрируется из XML, где триггер и
//! владелец — текущий пользователь.

use std::{
    fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use thiserror::Error;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree},
        Globalization::{CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar},
        Security::{Authorization::ConvertSidToStringSidW, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser},
        System::Threading::{CREATE_NO_WINDOW, GetCurrentProcess, OpenProcessToken},
    },
    core::PWSTR,
};

use crate::i18n::tr;

pub const TASK_NAME: &str = "TextCopilot";

#[derive(Debug, Error)]
pub enum AutostartError {
    #[error("{text}: {0}", text = tr("не удалось запустить schtasks.exe", "could not run schtasks.exe", "schtasks.exe nu a putut fi pornit"))]
    Io(#[from] io::Error),
    #[error("{text}: {0}", text = tr("не удалось определить текущего пользователя", "could not determine the current user", "utilizatorul curent nu a putut fi identificat"))]
    User(#[from] windows::core::Error),
    #[error("schtasks.exe: {0}")]
    Rejected(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Enabled,
    /// Задача есть, но выключена в Планировщике.
    Disabled,
    /// Задача запускает другой файл, например после переноса программы.
    OtherExecutable(String),
    Missing,
}

pub fn install() -> Result<(), AutostartError> {
    let xml = task_xml(&current_user_sid()?, &std::env::current_exe()?);
    let file = std::env::temp_dir().join(format!("textcopilot-task-{}.xml", std::process::id()));
    // Планировщик ждёт UTF-16 LE с BOM.
    let bytes: Vec<u8> = std::iter::once(0xFEFF).chain(xml.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    fs::write(&file, bytes)?;
    let output = schtasks().args(["/Create", "/F", "/TN", TASK_NAME, "/XML"]).arg(&file).output();
    let _ = fs::remove_file(&file);
    succeed(&output?)
}

pub fn remove() -> Result<(), AutostartError> {
    if state()? == State::Missing {
        return Ok(());
    }
    succeed(&schtasks().args(["/Delete", "/F", "/TN", TASK_NAME]).output()?)
}

pub fn state() -> Result<State, AutostartError> {
    let output = schtasks().args(["/Query", "/XML", "/TN", TASK_NAME]).output()?;
    if !output.status.success() {
        return Ok(State::Missing);
    }
    Ok(parse_state(&decode(&output.stdout), &std::env::current_exe()?))
}

fn parse_state(xml: &str, exe: &Path) -> State {
    let command = element(xml, "Command").map(unescape).unwrap_or_default();
    let command = command.trim().trim_matches('"');
    if command.is_empty() {
        return State::Missing;
    }
    if command.to_lowercase() != exe.to_string_lossy().to_lowercase() {
        return State::OtherExecutable(command.to_owned());
    }
    // <Enabled> бывает и у триггера, и у всей задачи: выключить могли любой из них.
    if xml.replace(char::is_whitespace, "").contains("<Enabled>false</Enabled>") {
        State::Disabled
    } else {
        State::Enabled
    }
}

/// Что делает программа, одной строкой.
pub fn about() -> &'static str {
    tr(
        "TextCopilot: правка текста и перевод EN → RU/RO",
        "TextCopilot: text correction and EN → RU/RO translation",
        "TextCopilot: corectarea textului și traducere EN → RU/RO",
    )
}

fn task_xml(sid: &str, exe: &Path) -> String {
    let exe = escape(&exe.to_string_lossy());
    let description = about();
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>{description}</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{sid}</UserId>
      <Delay>PT5S</Delay>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{sid}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
    <RestartOnFailure>
      <Interval>PT1M</Interval>
      <Count>3</Count>
    </RestartOnFailure>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
    </Exec>
  </Actions>
</Task>
"#
    )
}

fn schtasks() -> Command {
    // Полный путь: рядом с программой не может оказаться чужой schtasks.exe.
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let mut command = Command::new(root.join(r"System32\schtasks.exe"));
    command.creation_flags(CREATE_NO_WINDOW.0);
    command
}

fn succeed(output: &Output) -> Result<(), AutostartError> {
    if output.status.success() {
        return Ok(());
    }
    let message = decode(&output.stderr).trim().to_owned();
    Err(AutostartError::Rejected(if message.is_empty() {
        format!("{} {:?}", tr("код", "exit code", "cod"), output.status.code())
    } else {
        message
    }))
}

/// schtasks пишет в канал в OEM-кодировке, а иногда в UTF-16.
fn decode(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.get(1) == Some(&0) {
        let units: Vec<u16> = bytes.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        return String::from_utf16_lossy(&units).trim_start_matches('\u{feff}').to_owned();
    }
    if bytes.is_empty() {
        return String::new();
    }
    let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    unsafe {
        let len = MultiByteToWideChar(CP_OEMCP, flags, bytes, None);
        let mut wide = vec![0u16; len.max(0) as usize];
        MultiByteToWideChar(CP_OEMCP, flags, bytes, Some(&mut wide));
        String::from_utf16_lossy(&wide)
    }
}

fn element<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let start = xml.find(&format!("<{name}>"))? + name.len() + 2;
    let end = xml[start..].find(&format!("</{name}>"))?;
    Some(&xml[start..start + end])
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn current_user_sid() -> windows::core::Result<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let mut len = 0;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
        // u64 вместо u8: буфер должен быть выровнен под TOKEN_USER.
        let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
        let read = GetTokenInformation(token, TokenUser, Some(buffer.as_mut_ptr().cast()), len, &mut len);
        let _ = CloseHandle(token);
        read?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
        let sid = text.to_string();
        LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(sid?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Программы & утилиты\textcopilot.exe";

    #[test]
    fn task_is_per_user_and_unprivileged() {
        let xml = task_xml("S-1-5-21-1", Path::new(EXE));
        assert_eq!(xml.matches("<UserId>S-1-5-21-1</UserId>").count(), 2);
        assert!(xml.contains("<LogonTrigger>"));
        assert!(xml.contains("<RunLevel>LeastPrivilege</RunLevel>"));
        assert!(xml.contains(r"C:\Программы &amp; утилиты\textcopilot.exe"));
    }

    #[test]
    fn state_is_read_back_from_xml() {
        let xml = task_xml("S-1-5-21-1", Path::new(EXE));
        assert_eq!(parse_state(&xml, Path::new(&EXE.to_uppercase())), State::Enabled);
        let off = xml.replace("<Enabled>true", "<Enabled>false");
        assert_eq!(parse_state(&off, Path::new(EXE)), State::Disabled);
        assert_eq!(parse_state(&xml, Path::new(r"D:\textcopilot.exe")), State::OtherExecutable(EXE.into()));
    }

    #[test]
    fn sid_of_the_current_user() {
        assert!(current_user_sid().unwrap().starts_with("S-1-5-"));
    }
}
