<div align="center">

# TextCopilot

[Русский](README.md) · [English](README.en.md) · **Română**

**Corectarea textului și traducere din engleză în rusă și română în orice aplicație Windows 11, cu o singură combinație de taste**

![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
![Rust 1.95+](https://img.shields.io/badge/Rust-1.95%2B-B7410E)
[![Licență MIT](https://img.shields.io/badge/Licen%C8%9B%C4%83-MIT-green)](LICENSE)

<img src="docs/translate.png" width="460" alt="O fereastră întunecată cu traducerile în rusă și română">

</div>

Stă în zona de notificare. Corectează singur cuvintele tastate în aranjamentul greșit: „ghbdtn” devine „привет”. Ca să
corectați sau să traduceți un text, selectați-l și apăsați `Ctrl+Shift+Y`:

| Limba textului | Ce se întâmplă |
|---|---|
| engleză | o fereastră lângă cursor: „Inserează RU”, „Inserează RO”, „Copiază ambele” |
| rusă, română | textul este înlocuit imediat cu varianta corectată sau se arată întâi o comparație |
| oricare alta | nu se schimbă nimic |

- **Doar două limbi de traducere.** A treia limbă este exclusă de configurație, de schema răspunsului și de verificarea traducerilor.
- **Învață stilul dvs.** Reține corecturile, anulările, jargonul și punctuația într-un profil local.
- **Nu scrie orbește.** Dacă selecția s-a schimbat cât timp modelul răspundea, textul nu este suprascris.
- **Protejează clipboardul.** Conținutul anterior revine după fiecare operație.
- **Nu păstrează textele.** Jurnalul conține doar limba, lungimea și ora.

<p align="center"><img src="docs/preview.png" width="460" alt="Previzualizarea corecturilor: textul șters este tăiat cu roșu, cel adăugat este verde"></p>

**Cuprins:** [Limba](#limba) · [Taste](#taste) · [Aranjament](#aranjamentul-la-tastare) · [Compilare](#compilare) · [Acces la API](#acces-la-api) · [Pornire automată](#pornire-automată) ·
[Profilul de stil](#profilul-de-stil) · [Confidențialitate](#confidențialitate) · [Limitări](#limitări)

> Capturile sunt făcute în Wine, cu interfața în rusă; în Windows 11 fonturile și chenarele arată altfel.

## Limba

Ferestrele, meniurile și mesajele sunt în română, rusă sau engleză. Implicit programul folosește limba Windows, iar pentru orice altă limbă folosește engleza. Ca să alegeți singur, scrieți `language = "ro"` (sau `"ru"`, `"en"`) în `config.toml`.

Setarea nu influențează traducerea: din engleză se traduce întotdeauna doar în rusă și română.

## Aspect

Culorile provin din tema [„Clay”](https://github.com/AgressiveRuiner/winrust-clay): fundal gri închis și accent teracotă. Dacă aplicațiile Windows sunt setate pe modul luminos, și fereastra este luminoasă.

## Taste

| Taste | Acțiune |
|---|---|
| `Ctrl+Shift+Y` | corectează sau traduce selecția |
| `Ctrl+Alt+Backspace` | anulează corectarea aranjamentului sau ultima inserare și reține refuzul |
| `Ctrl+Alt+Enter` | reține varianta dvs.: corectați textul inserat, selectați-l și apăsați |
| `Ctrl+1`, `Ctrl+2`, `Ctrl+3`, `Esc` | butoanele ferestrei deschise |

Tastele se schimbă în `config.toml`. `Ctrl+Alt+Space` nu este implicită, deoarece este folosită des de alte programe.

## Aranjamentul la tastare

Cuvântul este corectat după spațiu, Enter sau o pauză scurtă, iar aranjamentul se schimbă singur. Funcționează în ambele
sensuri: „ghbdtn” → „привет”, „руддщ” → „hello”. Nu sunt necesare modelul și cheia API: cuvintele sunt verificate în
dicționarul ortografic încorporat în Windows.

- Un cuvânt se schimbă doar dacă nu există în dicționar așa cum a fost tastat, dar există în celălalt aranjament. De aceea
  numele, jargonul și denumirile necunoscute dicționarului rămân neschimbate.
- Imediat după corectare, `Ctrl+Alt+Backspace` readuce cuvântul și îl reține în `layout_exceptions` din profilul de stil.
- Cuvintele cu cifre, adresele, căile și abrevierile scurte nu sunt atinse.
- Nu funcționează în câmpurile de parolă, în aplicațiile din `excluded_processes`, în jocurile pe tot ecranul și în
  ferestrele de administrator.
- Dezactivare: „Corectează aranjamentul tastaturii la tastare” în meniul din zona de notificare sau `layout` în secțiunea
  `[typing]` din `config.toml`.

## Compilare

`textcopilot.exe` este atașat la fiecare
[compilare automată](https://github.com/AgressiveRuiner/textcopilot/actions/workflows/ci.yml) reușită și poate fi descărcat după conectarea la GitHub. Pentru a compila singur aveți nevoie de [Rust](https://rustup.rs) 1.95 sau mai nou și de instrumentele C++ din Visual Studio Build Tools.
CMake, NASM și OpenSSL nu sunt necesare.

```powershell
git clone https://github.com/AgressiveRuiner/textcopilot
cd textcopilot
cargo test
cargo build --release

$dir = "$env:LOCALAPPDATA\Programs\TextCopilot"
New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item target\release\textcopilot.exe $dir
```

## Acces la API

Programul folosește Claude API. Cel mai simplu este să vă conectați prin browser:

```powershell
ant auth login   # sau setați ANTHROPIC_API_KEY
```

Programul `ant` pentru Windows: <https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart>.
Varianta cu cheie, fără ca aceasta să rămână în istoricul PowerShell:

```powershell
$key = Read-Host "Cheia Anthropic API"
[Environment]::SetEnvironmentVariable("ANTHROPIC_API_KEY", $key, "User")
Remove-Variable key
```

Apoi reporniți TextCopilot. Modelul se alege în `engine.model`. Implicit este `claude-opus-5-6`: acesta cere
păstrarea datelor pe partea API până la 30 de zile. `claude-haiku-5-5` este mai rapid și mai ieftin, dar mai slab la stil.

## Pornire automată

Din meniul din zona de notificare sau prin comenzi:

```powershell
$exe = "$env:LOCALAPPDATA\Programs\TextCopilot\textcopilot.exe"
Start-Process $exe -ArgumentList "--install-autostart" -Wait -NoNewWindow
Start-Process $exe -ArgumentList "--status"            -Wait -NoNewWindow
Start-Process $exe -ArgumentList "--remove-autostart"  -Wait -NoNewWindow
```

`Start-Process -Wait` este necesar deoarece PowerShell nu așteaptă programele fără consolă.

Același lucru manual, fără drepturi de administrator:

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

Start-ScheduledTask      -TaskName "TextCopilot"                  # pornește acum
Get-ScheduledTask        -TaskName "TextCopilot"                  # verifică
Unregister-ScheduledTask -TaskName "TextCopilot" -Confirm:$false  # șterge
```

Comanda `schtasks /Create /SC ONLOGON` nu funcționează fără drepturi de administrator: creează un declanșator pentru
toți utilizatorii. De aceea `autostart.rs` înregistrează sarcina din XML, doar pentru utilizatorul curent.

## De ce nu va exista a treia limbă

1. `targets` este o enumerare cu două valori. `"de"` în `config.toml` sau `strict_two_languages = false` este o eroare.
2. Detectorul local se uită doar la text, nu la tastatură sau la setările regionale.
3. Modelul răspunde după o schemă JSON cu `additionalProperties: false`.
4. `engine::validate` verifică din nou răspunsul: un câmp în plus, lipsă sau repetat înseamnă respingere. Apoi se verifică
   limba traducerilor, ca a treia limbă să nu ajungă în `en_to_ru` sau `en_to_ro`.
5. După o respingere se face o singură reîncercare. Dacă nici ea nu reușește, nu se inserează nimic.

Structura răspunsului este garantată complet. Limba din interiorul unui șir se verifică după alfabet, cuvinte și
statistică, așa că un singur cuvânt străin scurt, scris cu litere latine obișnuite, poate trece neobservat.

## Profilul de stil

`%APPDATA%\TextCopilot\style_profile.json`, fișierul poate fi editat manual:

| Câmp | Sens |
|---|---|
| `protected_terms` | lista albă: rămân neschimbate, altfel răspunsul modelului este respins |
| `forbidden_terms` | lista neagră: nu vor apărea în rezultat |
| `abbreviations`, `slang` | se păstrează, nu se dezvoltă și nu se „cizelează” |
| `punctuation_rules` | reguli scrise în cuvinte obișnuite |
| `corrections`, `learned_punctuation`, `frequent_words` | se completează singure |

Cum învață programul:

- Timp de 45 de secunde după inserare urmărește câmpul prin UI Automation. Corectura dvs. are efect imediat.
- `Ctrl+Alt+Backspace` are efect de la a doua folosire: anularea se referă la tot textul, nu la un singur cuvânt.
- `Ctrl+Alt+Enter` este pentru aplicațiile care nu oferă textul prin UI Automation.

Linkurile, adresele de e-mail, căile, opțiunile `--x`, `snake_case` și numerele de tip `ABC-123` sunt protejate întotdeauna.

## Confidențialitate

- Textul selectat și profilul de stil (până la 40 de cuvinte frecvente și reguli) se trimit la Claude API.
- Textul nu se scrie pe disc cât timp `log_selected_text = false`. Jurnalul conține doar evenimente: limbă, lungime, oră.
- În profil ajung cuvinte separate și perechi de înlocuiri. Se dezactivează cu `learn_frequent_words` și `auto_learn`.
- Inserarea temporară nu ajunge în istoricul `Win+V`. Dar copia selecției este pusă în clipboard de aplicația însăși, deci
  fragmentul inițial poate apărea în `Win+V`, dacă acesta este activat.
- Pentru a corecta aranjamentul, programul urmărește apăsările de taste. În memorie se păstrează doar cuvântul curent și
  cuvintele scurte dinaintea lui. Ce tastați nu se scrie pe disc și nu se trimite nicăieri. Se salvează un singur lucru:
  cuvântul a cărui corectare ați anulat-o.
- Câmpurile de parolă și aplicațiile din `excluded_processes` sunt ignorate.

## Limitări

- În ferestrele pornite ca administrator, Windows nu permite unui program obișnuit să apese `Ctrl+C`.
- Obiectele fără date în memorie, de exemplu atașamentele copiate din Outlook, nu se restabilesc în clipboard.
- Înlocuirea inserează text simplu: formatarea din interiorul fragmentului selectat se pierde.
- `Ctrl+Alt+Backspace` apasă `Ctrl+Z`. Dacă ați scris ceva după inserare, se anulează întâi acel text.
- `block_fullscreen` reacționează la orice fereastră pe tot ecranul, inclusiv video și browser în modul F11.
- Încă neverificate în practică: răspunsurile Claude API real (testele au folosit o imitație), învățarea din corecturi prin
  UI Automation, meniul din zona de notificare cu mouse-ul și pornirea automată după o conectare reală în Windows. Corectarea
  aranjamentului a fost verificată în Notepad, în alte programe încă nu.

## Licență

[MIT](LICENSE)
