# YarpNeuro Gateway Installer

Кроссплатформенный установщик с Rust-логикой и интерфейсом Tauri 2 для
подключения настольных приложений и CLI к шлюзу YarpNeuro. Он работает на
Windows, macOS и Linux и не устанавливает сами клиентские приложения.

## Возможности

- ChatGPT Desktop — настраивает локальные Work и Codex. Обычный Chat и облачный
  Work не переключаются на YarpNeuro. Совместимость локального Work с этим
  шлюзом нужно проверить в приложении.
- Claude Desktop — создаёт или обновляет локальный профиль YarpNeuro, сохраняя
  остальные профили и настройки.
- Codex CLI — настраивает провайдера Responses API через штатный app-server
  протокол Codex.
- Claude Code CLI — обновляет пользовательский `settings.json`, сохраняя
  остальные параметры.

ChatGPT Desktop и Codex CLI используют общие настройки Codex. Claude Desktop,
Claude Code и Codex получают отдельные файлы ключей в закрытом каталоге
`~/.yarpneuro-desktop` (на Windows — в профиле пользователя). На Unix доступ
ограничен правами файловой системы; на Windows выставляется ACL текущего
пользователя. Ключ не записывается в настройки провайдера и не выводится в
журнал.

Для Claude Desktop приложение создаёт локальный профиль и скрипт-помощник,
который выдаёт ключ в формате, ожидаемом клиентом. Claude Desktop должен быть
полностью закрыт. Автопереключение останавливается при нестандартном каталоге
данных или управлении через системную политику.

Для Codex требуется версия **0.167.0 или новее**. Для ChatGPT Desktop обычно
нужно один раз открыть приложение, чтобы оно подготовило компонент Codex.
Установщик ищет этот компонент автоматически; при необходимости можно задать
путь через `YARPNEURO_CODEX_EXECUTABLE`. Для CLI доступна переменная
`YARPNEURO_CODEX_CLI_EXECUTABLE`.

Перед настройкой полностью закройте выбранные приложения, включая значки в
системном трее. После успешной настройки откройте их снова и проверьте короткий
запрос в журнале шлюза. Установщик не отправляет тестовые запросы к YarpNeuro.

## Сборка и запуск

Нужен стабильный Rust с Cargo. Интерфейс — локальные HTML/CSS/JavaScript-файлы;
Node.js и frontend-сборщик не нужны. Для режима разработки с автоматической
перезагрузкой установите Tauri CLI версии 2:

```sh
cargo install tauri-cli --version "^2" --locked
cargo tauri dev
```

Сборка бинарника:

```sh
cargo run
cargo build --release
```

На Linux для WebView потребуются GTK и WebKitGTK 4.1 development packages. На
Windows нужны Microsoft C++ Build Tools; приложения используют системный
WebView2. Windows 11 ARM и x64 собираются с MSVC targets:

```powershell
rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc
cargo tauri build --target x86_64-pc-windows-msvc
cargo tauri build --target aarch64-pc-windows-msvc
```

Для ARM64 установите также C++ ARM64 build tools из Visual Studio Installer.
Windows-релизы собирайте на Windows с MSVC; Linux MinGW/Zig cross-linker для них
не используется. Windows-приложение собирается с GUI subsystem и не открывает
консоль рядом с окном.

## Сборки в GitHub Actions

Workflow `.github/workflows/build.yml` запускается при push, создании pull
request и вручную через GitHub Actions. Он собирает Windows x64 и ARM64, macOS
x64 и ARM64, Linux x64 и ARM64. Windows-файлы публикуются как `.exe`, Unix-файлы
— как `.tar.gz`, сохраняющий право на запуск. Артефакты доступны на странице
запуска workflow в течение 30 дней. Для Linux по-прежнему требуются GTK и
WebKitGTK 4.1 на целевой системе.

## Шлюз и модели

- Codex: `https://neuro.tfcp.ru/v1`, Responses API.
- Claude: `https://neuro.tfcp.ru/anthropic`.
- Codex по умолчанию использует `openai/gpt-6.1-terra`. При наличии описания
  модели установщик добавляет YarpNeuro-варианты доступных моделей из текущего
  каталога Codex. При желании список можно задать через `YARPNEURO_MODELS`, а
  модель по умолчанию — через `YARPNEURO_MODEL`.
- Claude Code по умолчанию использует Opus; Sonnet и Haiku доступны в настройках
  модели клиента.

Установка навыка `yarpneuro-imagegen` отключает встроенную генерацию изображений
Codex для локального Codex и ChatGPT Desktop. Навык YarpNeuro предназначен для
создания новых изображений; встроенное редактирование изображений при этом тоже
отключается.
