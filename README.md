<div align="center">

# TextCopilot

**Text correction and EN → RU / RO translation in any Windows 11 app, with a single hotkey**

[![CI](https://github.com/AgressiveRuiner/textcopilot/actions/workflows/ci.yml/badge.svg)](https://github.com/AgressiveRuiner/textcopilot/actions/workflows/ci.yml)
![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
![Rust 1.95+](https://img.shields.io/badge/Rust-1.95%2B-B7410E)
[![MIT](https://img.shields.io/badge/License-MIT-green)](LICENSE)

<img src="docs/translate.png" width="640" alt="Selected English text and a popup with Russian and Romanian translations">

</div>

TextCopilot lives in the tray. Select some text and press `Ctrl+Shift+Y`:

| Text language | What happens |
|---|---|
| English | a popup at the cursor: insert RU, insert RO or copy both |
| Russian, Romanian | the text is replaced with a corrected version right away, or a diff is shown first |
| anything else | nothing changes |

- **Only two target languages.** The config, the response schema and a check of the translations themselves rule out a third.
- **Learns your style.** Remembers your edits, undos, slang and punctuation in a local profile.
- **Never writes blindly.** If the selection changed while the model was responding, the text is not overwritten.
- **Respects your clipboard.** The previous contents are restored after every operation.
- **Does not store your texts.** The log contains only language, length and time.

<p align="center"><img src="docs/preview.png" width="462" alt="Edit preview: removed text struck through in red, added text in green"></p>

**Contents:** [Hotkeys](#hotkeys) · [Building](#building) · [API access](#api-access) · [Autostart](#autostart) ·
[Style profile](#style-profile) · [Privacy](#privacy) · [Limitations](#limitations)

> The program interface is in Russian. The screenshots were taken in Wine; fonts and window frames look different on Windows 11.

## Hotkeys

| Keys | Action |
|---|---|
| `Ctrl+Shift+Y` | correct or translate the selection |
| `Ctrl+Alt+Backspace` | undo the last insertion and remember the rejection |
| `Ctrl+Alt+Enter` | remember your version: edit the inserted text, select it and press |
| `Ctrl+1`, `Ctrl+2`, `Ctrl+3`, `Esc` | buttons of the open popup |

Hotkeys can be changed in `config.toml`. `Ctrl+Alt+Space` is not a default because other programs often use it.

## Building

A ready-made `textcopilot.exe` is attached to every successful
[CI](https://github.com/AgressiveRuiner/textcopilot/actions/workflows/ci.yml) run as an artifact. To build it yourself, you need [Rust](https://rustup.rs) 1.95 or newer and the C++ build tools from Visual Studio Build Tools.
CMake, NASM and OpenSSL are not required.

```powershell
git clone https://github.com/AgressiveRuiner/textcopilot
cd textcopilot
cargo test
cargo build --release

$dir = "$env:LOCALAPPDATA\Programs\TextCopilot"
New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item target\release\textcopilot.exe $dir
```

## API access

The program uses the Claude API. The easiest way is to sign in through the browser:

```powershell
ant auth login   # or set ANTHROPIC_API_KEY
```

The `ant` CLI for Windows: <https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart>.
To use a key without leaving it in the PowerShell history:

```powershell
$key = Read-Host "Anthropic API key"
[Environment]::SetEnvironmentVariable("ANTHROPIC_API_KEY", $key, "User")
Remove-Variable key
```

Restart TextCopilot afterwards. The model is set by `engine.model`. The default is `claude-opus-5-6`, which requires
data retention of up to 30 days on the API side. `claude-haiku-5-5` is faster and cheaper but weaker on style.

## Autostart

From the tray menu or with commands:

```powershell
$exe = "$env:LOCALAPPDATA\Programs\TextCopilot\textcopilot.exe"
Start-Process $exe -ArgumentList "--install-autostart" -Wait -NoNewWindow
Start-Process $exe -ArgumentList "--status"            -Wait -NoNewWindow
Start-Process $exe -ArgumentList "--remove-autostart"  -Wait -NoNewWindow
```

`Start-Process -Wait` is needed because PowerShell does not wait for programs without a console.

The same by hand, without administrator rights:

```powershell
$exe  = "$env:LOCALAPPDATA\Programs\TextCopilot\textcopilot.exe"
$user = "$env:USERDOMAIN\$env:USERNAME"
Register-ScheduledTask -TaskName "TextCopilot" -Force `
  -Action    (New-ScheduledTaskAction -Execute $exe) `
  -Trigger   (New-ScheduledTaskTrigger -AtLogOn -User $user) `
  -Principal (New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited) `
  -Settings  (New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
               -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew `
               -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1))

Start-ScheduledTask      -TaskName "TextCopilot"                  # start now
Get-ScheduledTask        -TaskName "TextCopilot"                  # check
Unregister-ScheduledTask -TaskName "TextCopilot" -Confirm:$false  # remove
```

`schtasks /Create /SC ONLOGON` does not work without administrator rights, because it creates a trigger for all
users. That is why `autostart.rs` registers the task from XML with a trigger for the current user only.

## Why there will be no third language

1. `targets` is an enum with two values. `"de"` in `config.toml` or `strict_two_languages = false` is an error.
2. The local detector looks only at the text, not at the keyboard layout or locale.
3. The model generates its response against a JSON schema with `additionalProperties: false`.
4. `engine::validate` checks the response again: an extra, missing or duplicate field means rejection. It then checks
   the language of the translations themselves, so that a third language cannot slip into `en_to_ru` or `en_to_ro`.
5. After a rejection there is one retry. If that fails too, nothing is inserted.

The structure of the response is fully guaranteed. The language inside a string is checked by alphabet, words and
statistics, so a single short foreign word in plain Latin letters may go unnoticed.

## Style profile

`%APPDATA%\TextCopilot\style_profile.json`, which you can edit by hand:

| Field | Meaning |
|---|---|
| `protected_terms` | whitelist: kept verbatim, otherwise the model's response is rejected |
| `forbidden_terms` | blacklist: never appear in the result |
| `abbreviations`, `slang` | kept as they are, neither expanded nor "tidied up" |
| `punctuation_rules` | rules in plain words |
| `corrections`, `learned_punctuation`, `frequent_words` | filled in automatically |

How the program learns:

- It watches the field through UI Automation for 45 seconds after an insertion. Your edit takes effect immediately.
- `Ctrl+Alt+Backspace` takes effect from the second time: an undo applies to the whole text, not to a single word.
- `Ctrl+Alt+Enter` is for apps that do not expose their text through UI Automation.

Links, email addresses, paths, `--x` flags, `snake_case` and numbers like `ABC-123` are always protected.

## Privacy

- The selected text and the style profile (up to 40 frequent words, and rules) are sent to the Claude API.
- Text is not written to disk while `log_selected_text = false`. The log contains only events: language, length, time.
- The profile stores individual words and replacement pairs. Turn this off with `learn_frequent_words` and `auto_learn`.
- The temporary insertion does not appear in the `Win+V` history. The copy of the selection, however, is placed on the
  clipboard by the app itself, so the original fragment may appear in `Win+V` if it is enabled.
- Password fields and apps listed in `excluded_processes` are skipped.

## Limitations

- In windows running as administrator, Windows does not let a regular program press `Ctrl+C`.
- Clipboard objects without data in memory, such as attachments copied from Outlook, cannot be restored.
- Replacement inserts plain text: formatting inside the selected fragment is lost.
- `Ctrl+Alt+Backspace` presses `Ctrl+Z`. If you typed something after the insertion, that is undone first.
- `block_fullscreen` reacts to any fullscreen window, including video and a browser in F11 mode.
- Not yet tested live: responses from the real Claude API (tests used a mock), learning from edits through
  UI Automation, using the tray menu with a mouse, and autostart after a real Windows logon.

## Project layout

```
Cargo.toml, build.rs      dependencies and manifest (DPI, running without administrator rights)
config.example.toml       default configuration
src/main.rs               command-line options
src/app.rs                message loop, worker thread, the whole flow
src/config.rs             config.toml and its validation
src/lang_detect.rs        en/ru/ro detector and response language check
src/engine.rs             TextEngine trait, schema, validator, Claude client
src/style.rs              style profile, learning, diff
src/feedback.rs           watching for edits after an insertion
src/hotkey.rs, tray.rs    hotkeys, tray icon and menu
src/popup.rs              popup at the cursor
src/clipboard.rs          copy and paste with clipboard restore
src/foreground.rs         active window, exclusions, key presses
src/autostart.rs          Task Scheduler
src/log.rs                log without text
```

## License

[MIT](LICENSE)
