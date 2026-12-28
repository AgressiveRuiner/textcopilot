<div align="center">

# TextCopilot

[Русский](README.md) · **English** · [Română](README.ro.md)

**Text correction and translation from English into Russian and Romanian in any Windows 11 app, with one hotkey**

![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
![Rust 1.95+](https://img.shields.io/badge/Rust-1.95%2B-B7410E)
[![MIT license](https://img.shields.io/badge/License-MIT-green)](LICENSE)

<img src="docs/translate.png" width="460" alt="A dark window with Russian and Romanian translations">

</div>

It lives in the tray. It fixes words typed in the wrong keyboard layout by itself: “ghbdtn” becomes “привет”. To
correct or translate text, select it and press `Ctrl+Shift+Y`:

| Language of the text | What happens |
|---|---|
| English | a window at the cursor: “Insert RU”, “Insert RO”, “Copy both” |
| Russian, Romanian | the text is replaced with the corrected version at once, or a comparison is shown first |
| any other | nothing changes |

- **Only two target languages.** A third one is ruled out by the config, the answer schema and a check of the translations themselves.
- **Learns your style.** Remembers edits, undos, slang and punctuation in a local profile.
- **Never writes blindly.** If the selection changed while the model was answering, the text is not overwritten.
- **Respects the clipboard.** Its previous contents come back after every operation.
- **Does not keep texts.** The log has only the language, length and time.

<p align="center"><img src="docs/preview.png" width="460" alt="Preview of corrections: removed text is struck through in red, added text is green"></p>

**Contents:** [Language](#language) · [Hotkeys](#hotkeys) · [Layout](#layout-while-typing) · [Building](#building) · [API access](#api-access) · [Autostart](#autostart) ·
[Style profile](#style-profile) · [Privacy](#privacy) · [Limitations](#limitations)

> The screenshots were taken in Wine with the Russian interface; fonts and borders look different in Windows 11.

## Language

Windows, menus and messages are in English, Russian or Romanian. By default the program follows the language of Windows; for any other language it uses English. To choose one yourself, set `language = "en"` (or `"ru"`, `"ro"`) in `config.toml`.

This setting does not affect translation: English is always translated into Russian and Romanian only.

## Look

The colours come from the [“Clay” theme](https://github.com/AgressiveRuiner/winrust-clay): a dark grey background and a terracotta accent. When Windows apps are set to light, the window is light too.

## Hotkeys

| Keys | Action |
|---|---|
| `Ctrl+Shift+Y` | correct or translate the selection |
| `Ctrl+Alt+Backspace` | undo the layout fix or the last insertion and remember the rejection |
| `Ctrl+Alt+Enter` | remember your version: edit the inserted text, select it and press |
| `Ctrl+1`, `Ctrl+2`, `Ctrl+3`, `Esc` | buttons of the open window |

The hotkeys can be changed in `config.toml`. `Ctrl+Alt+Space` is not the default because other programs often use it.

## Layout while typing

A word is fixed after a space, Enter or a short pause, and the layout switches by itself. It works both ways:
“ghbdtn” → “привет”, “руддщ” → “hello”. Neither the model nor an API key is needed: words are checked against the
spelling dictionary built into Windows.

- A word changes only if it is not in the dictionary as typed but is there in the other layout. So names, slang and
  titles the dictionary does not know stay as they are.
- Right after a fix, `Ctrl+Alt+Backspace` brings the word back and remembers it in `layout_exceptions` of the style profile.
- Words with digits, addresses, paths and short abbreviations are left alone.
- It does not work in password fields, in apps from `excluded_processes`, in full-screen games and in administrator windows.
- To turn it off: “Fix the keyboard layout while typing” in the tray menu or `layout` in the `[typing]` section of `config.toml`.

## Building

A ready `textcopilot.exe` is attached to every successful
[automatic build](https://github.com/AgressiveRuiner/textcopilot/actions/workflows/ci.yml); you can download it after signing in to GitHub. To build it yourself you need [Rust](https://rustup.rs) 1.95 or newer and the C++ build tools from Visual Studio Build Tools.
CMake, NASM and OpenSSL are not needed.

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

The `ant` program for Windows: <https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart>.
The option with a key, without leaving it in the PowerShell history:

```powershell
$key = Read-Host "Anthropic API key"
[Environment]::SetEnvironmentVariable("ANTHROPIC_API_KEY", $key, "User")
Remove-Variable key
```

Then restart TextCopilot. The model is set by `engine.model`. The default is `claude-opus-5-6`: it requires
data to be kept on the API side for up to 30 days. `claude-haiku-5-5` is faster and cheaper but weaker in style.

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
Unregister-ScheduledTask -TaskName "TextCopilot" -Confirm:$false  # delete
```

`schtasks /Create /SC ONLOGON` does not work without administrator rights: it creates a trigger for all
users. That is why `autostart.rs` registers the task from XML with a trigger for the current user only.

## Why there will be no third language

1. `targets` is an enumeration of two values. `"de"` in `config.toml`, or `strict_two_languages = false`, is an error.
2. The local detector looks only at the text, not at the keyboard layout or locale.
3. The model answers according to a JSON schema with `additionalProperties: false`.
4. `engine::validate` checks the answer again: an extra, missing or repeated field means rejection. Then the language
   of the translations is checked so that a third language cannot get inside `en_to_ru` or `en_to_ro`.
5. After a rejection there is one retry. If it fails too, nothing is inserted.

The structure of the answer is fully guaranteed. The language inside a string is checked by alphabet, words and
statistics, so a single short foreign word in plain Latin letters may go unnoticed.

## Style profile

`%APPDATA%\TextCopilot\style_profile.json`, you can edit the file by hand:

| Field | Meaning |
|---|---|
| `protected_terms` | allow list: kept word for word, otherwise the model’s answer is rejected |
| `forbidden_terms` | block list: will not appear in the result |
| `abbreviations`, `slang` | kept as they are, not expanded or polished |
| `punctuation_rules` | rules in plain words |
| `corrections`, `learned_punctuation`, `frequent_words` | filled in automatically |

How the program learns:

- For 45 seconds after an insertion it watches the field through UI Automation. Your edit takes effect at once.
- `Ctrl+Alt+Backspace` takes effect the second time: an undo refers to the whole text, not to one word.
- `Ctrl+Alt+Enter` is for apps that do not expose their text through UI Automation.

Links, email addresses, paths, `--x` flags, `snake_case` and numbers like `ABC-123` are always protected.

## Privacy

- The selected text and the style profile (up to 40 frequent words and rules) are sent to the Claude API.
- Text is not written to disk while `log_selected_text = false`. The log has only events: language, length, time.
- The profile gets single words and pairs of replacements. Turn this off with `learn_frequent_words` and `auto_learn`.
- The temporary insertion does not get into the `Win+V` history. But the copy of the selection is put on the clipboard
  by the app itself, so the original fragment may appear in `Win+V` if it is on.
- To fix the layout, the program watches key presses. Only the current word and the short words before it are kept in
  memory. What you type is not written to disk or sent anywhere. One thing is saved: a word whose fix you undid.
- Password fields and apps from `excluded_processes` are skipped.

## Limitations

- In windows run as administrator, Windows does not let an ordinary program press `Ctrl+C`.
- Objects without data in memory, such as attachments copied from Outlook, are not restored to the clipboard.
- A replacement inserts plain text: formatting inside the selected fragment is lost.
- `Ctrl+Alt+Backspace` presses `Ctrl+Z`. If you typed something after the insertion, that is undone first.
- `block_fullscreen` reacts to any full-screen window, including video and a browser in F11 mode.
- Not yet checked live: answers of the real Claude API (tests used an imitation), learning from edits through
  UI Automation, the tray menu with a mouse and autostart after a real Windows sign-in. The layout fix
  works in Notepad; other programs are not checked yet.

## License

[MIT](LICENSE)
