<div align="center">

# TextCopilot

**Правка текста и перевод с английского на русский и румынский в любом приложении Windows 11, по одной горячей клавише**

![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
![Rust 1.95+](https://img.shields.io/badge/Rust-1.95%2B-B7410E)
[![Лицензия MIT](https://img.shields.io/badge/%D0%9B%D0%B8%D1%86%D0%B5%D0%BD%D0%B7%D0%B8%D1%8F-MIT-green)](LICENSE)

<img src="docs/translate.png" width="640" alt="Выделенный английский текст и окно с переводами на русский и румынский">

</div>

Живёт в трее. Сам исправляет слова, набранные не в той раскладке: «ghbdtn» превращается в «привет». Чтобы
исправить или перевести текст, выделите его и нажмите `Ctrl+Shift+Y`:

| Язык текста | Что произойдёт |
|---|---|
| английский | окно у курсора: «Вставить RU», «Вставить RO», «Копировать оба» |
| русский, румынский | текст сразу заменится исправленным, либо сначала покажется сравнение |
| любой другой | ничего не изменится |

- **Только два языка перевода.** Третий язык отсекают конфиг, схема ответа и проверка самих переводов.
- **Учится вашему стилю.** Запоминает правки, откаты, сленг и пунктуацию в локальном профиле.
- **Не пишет вслепую.** Если выделение изменилось, пока модель отвечала, текст не перезаписывается.
- **Бережёт буфер обмена.** Прежнее содержимое возвращается после каждой операции.
- **Не хранит тексты.** В журнале только язык, длина и время.

<p align="center"><img src="docs/preview.png" width="462" alt="Превью правок: удалённое зачёркнуто красным, добавленное зелёное"></p>

**Содержание:** [Клавиши](#клавиши) · [Раскладка](#раскладка-при-наборе) · [Сборка](#сборка) · [Доступ к API](#доступ-к-api) · [Автозапуск](#автозапуск) ·
[Профиль стиля](#профиль-стиля) · [Приватность](#приватность) · [Ограничения](#ограничения)

> Скриншоты сняты в Wine, в Windows 11 шрифты и рамки выглядят иначе.

## Клавиши

| Клавиша | Действие |
|---|---|
| `Ctrl+Shift+Y` | исправить или перевести выделенное |
| `Ctrl+Alt+Backspace` | отменить исправление раскладки или последнюю вставку и запомнить отказ |
| `Ctrl+Alt+Enter` | запомнить ваш вариант: исправьте вставленный текст, выделите его и нажмите |
| `Ctrl+1`, `Ctrl+2`, `Ctrl+3`, `Esc` | кнопки открытого окна |

Клавиши меняются в `config.toml`. `Ctrl+Alt+Space` не стоит по умолчанию, потому что её часто занимают другие программы.

## Раскладка при наборе

Слово исправляется после пробела, Enter или короткой паузы, и раскладка переключается сама. Работает в обе стороны:
«ghbdtn» → «привет», «руддщ» → «hello». Модель и ключ API для этого не нужны: слова сверяются со словарём проверки
орфографии, который встроен в Windows.

- Слово меняется, только если в набранном виде его нет в словаре, а в другой раскладке есть. Поэтому имена, сленг и
  названия, которых словарь не знает, остаются как есть.
- Сразу после исправления `Ctrl+Alt+Backspace` вернёт слово и запомнит его в `layout_exceptions` профиля стиля.
- Слова с цифрами, адреса, пути и короткие аббревиатуры не трогаются.
- Не работает в полях паролей, в приложениях из `excluded_processes`, в полноэкранных играх и в окнах администратора.
- Выключатель: «Исправлять раскладку при наборе» в меню трея или `layout` в разделе `[typing]` файла `config.toml`.

## Сборка

Готовый `textcopilot.exe` приложен к каждой успешной
[автоматической сборке](https://github.com/AgressiveRuiner/textcopilot/actions/workflows/ci.yml), скачать его можно после входа в GitHub. Чтобы собрать самому, нужны [Rust](https://rustup.rs) 1.95 или новее и «Средства сборки C++» из Visual Studio Build Tools.
CMake, NASM и OpenSSL не нужны.

```powershell
git clone https://github.com/AgressiveRuiner/textcopilot
cd textcopilot
cargo test
cargo build --release

$dir = "$env:LOCALAPPDATA\Programs\TextCopilot"
New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item target\release\textcopilot.exe $dir
```

## Доступ к API

Программа использует Claude API. Проще всего войти через браузер:

```powershell
ant auth login   # или задайте ANTHROPIC_API_KEY
```

Программа `ant` для Windows: <https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart>.
Вариант с ключом, без записи ключа в историю PowerShell:

```powershell
$key = Read-Host "Ключ Anthropic API"
[Environment]::SetEnvironmentVariable("ANTHROPIC_API_KEY", $key, "User")
Remove-Variable key
```

После этого перезапустите TextCopilot. Модель задаёт `engine.model`. По умолчанию это `claude-opus-5-6`: она требует
хранения данных на стороне API до 30 дней. `claude-haiku-5-5` быстрее и дешевле, но слабее в стилистике.

## Автозапуск

Из меню в трее или командами:

```powershell
$exe = "$env:LOCALAPPDATA\Programs\TextCopilot\textcopilot.exe"
Start-Process $exe -ArgumentList "--install-autostart" -Wait -NoNewWindow
Start-Process $exe -ArgumentList "--status"            -Wait -NoNewWindow
Start-Process $exe -ArgumentList "--remove-autostart"  -Wait -NoNewWindow
```

`Start-Process -Wait` нужен, потому что PowerShell не ждёт программы без консоли.

То же вручную, без прав администратора:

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

Start-ScheduledTask      -TaskName "TextCopilot"                  # запустить сейчас
Get-ScheduledTask        -TaskName "TextCopilot"                  # проверить
Unregister-ScheduledTask -TaskName "TextCopilot" -Confirm:$false  # удалить
```

Команда `schtasks /Create /SC ONLOGON` без прав администратора не работает: она создаёт триггер для всех
пользователей. Поэтому `autostart.rs` регистрирует задачу из XML с триггером только для текущего пользователя.

## Почему третьего языка не будет

1. `targets` — это перечисление из двух значений. `"de"` в `config.toml` или `strict_two_languages = false` — ошибка.
2. Локальный детектор смотрит только на текст, не на раскладку и не на локаль.
3. Модель генерирует ответ по JSON-схеме с `additionalProperties: false`.
4. `engine::validate` заново проверяет ответ: лишнее, пропущенное или повторное поле — отказ. Затем проверяется язык
   самих переводов, чтобы третий язык не попал внутрь `en_to_ru` или `en_to_ro`.
5. После отказа делается одна повторная попытка. Если и она не прошла, ничего не вставляется.

Структура ответа гарантируется полностью. Язык внутри строки проверяется по алфавиту, словам и статистике, поэтому
одно короткое чужое слово, написанное обычной латиницей, проверка может не заметить.

## Профиль стиля

`%APPDATA%\TextCopilot\style_profile.json`, файл можно править руками:

| Поле | Смысл |
|---|---|
| `protected_terms` | белый список: останутся дословно, иначе ответ модели отклоняется |
| `forbidden_terms` | чёрный список: не появятся в результате |
| `abbreviations`, `slang` | сохраняются, не раскрываются и не «причёсываются» |
| `punctuation_rules` | правила обычными словами |
| `corrections`, `learned_punctuation`, `frequent_words` | заполняются сами |

Как программа учится:

- 45 секунд после вставки следит за полем через UI Automation. Ваша правка действует сразу.
- `Ctrl+Alt+Backspace` действует со второго раза: откат относится ко всему тексту, а не к одному слову.
- `Ctrl+Alt+Enter` нужен для приложений, которые не отдают текст через UI Automation.

Ссылки, почта, пути, флаги `--x`, `snake_case` и номера вида `ABC-123` защищены всегда.

## Приватность

- Выделенный текст и профиль стиля (до 40 частых слов и правил) отправляются в Claude API.
- На диск текст не пишется, пока `log_selected_text = false`. В журнале только события: язык, длина, время.
- В профиль попадают отдельные слова и пары замен. Отключается через `learn_frequent_words` и `auto_learn`.
- Временная вставка не попадает в журнал `Win+V`. Но копию выделенного кладёт в буфер само приложение, поэтому
  в `Win+V`, если он включён, исходный фрагмент появиться может.
- Чтобы исправлять раскладку, программа следит за нажатиями клавиш. В памяти хранится только текущее слово и короткие
  слова перед ним. Набранное не записывается на диск и никуда не отправляется. Сохраняется одно: слово, исправление
  которого вы отменили.
- Поля паролей и приложения из `excluded_processes` пропускаются.

## Ограничения

- В окнах, запущенных от администратора, Windows не даёт обычной программе нажимать `Ctrl+C`.
- Из прежнего буфера обмена не восстанавливаются объекты без данных в памяти, например вложения, скопированные из Outlook.
- Замена вставляет простой текст: форматирование внутри выделенного фрагмента теряется.
- `Ctrl+Alt+Backspace` нажимает `Ctrl+Z`. Если после вставки вы что-то дописали, сначала отменится это.
- `block_fullscreen` срабатывает на любое полноэкранное окно, включая видео и браузер по F11.
- Пока не проверены вживую: ответы настоящего Claude API (тесты шли с имитацией), обучение на правках через
  UI Automation, меню в трее мышью и автозапуск после реального входа в Windows. Исправление раскладки
  пробовали только в Блокноте, а его последний вариант, с паузами между нажатиями, в самой программе не проверен.

## Структура

```
Cargo.toml, build.rs      зависимости и манифест (DPI, запуск без администратора)
config.example.toml       конфигурация по умолчанию
src/main.rs               параметры командной строки
src/app.rs                цикл сообщений, рабочий поток, сценарий целиком
src/config.rs             config.toml и его проверка
src/lang_detect.rs        детектор en/ru/ro и проверка языка ответа
src/engine.rs             trait TextEngine, схема, валидатор, клиент Claude
src/style.rs              профиль стиля, обучение, сравнение правок
src/feedback.rs           наблюдение за правками после вставки
src/hotkey.rs, tray.rs    горячие клавиши, значок и меню
src/typing.rs             исправление раскладки при наборе
src/popup.rs              окно у курсора
src/clipboard.rs          копирование и вставка с восстановлением буфера
src/foreground.rs         активное окно, исключения, нажатие клавиш
src/autostart.rs          Планировщик заданий
src/log.rs                журнал без текста
```

## Лицензия

[MIT](LICENSE)
