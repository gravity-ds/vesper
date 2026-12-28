# Vesper

[English](README.md) · **Русский**

[![CI](https://github.com/gravity-ds/vesper/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/gravity-ds/vesper/actions/workflows/ci.yml)
[![License: GPL-3.0-only](https://img.shields.io/badge/license-GPL--3.0--only-blue.svg)](LICENSE)
[![Tauri 2](https://img.shields.io/badge/Tauri-2.x-24C8DB?logo=tauri&logoColor=white)](https://tauri.app)
[![Rust](https://img.shields.io/badge/Rust-stable-orange?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Vue 3](https://img.shields.io/badge/Vue-3-42b883?logo=vuedotjs&logoColor=white)](https://vuejs.org)
[![Platforms](https://img.shields.io/badge/platforms-Windows_%7C_macOS_%7C_Linux_%7C_Android%2010%2B_%7C_Android_TV%209%2B-9cf)](#платформы-и-движки-воспроизведения)

**Vesper** — современный клиент **Jellyfin** для **Windows, macOS, Linux, Android 10+ смартфонов/планшетов и Android TV 9+**.
Вся предметная логика живёт в ядре на Rust, декодированием занимаются нативные плееры, а интерфейс рисует оболочка на Vue 3.
Приложение рассчитано на быстрое управление — от касания пальцем на телефоне до D-pad, геймпада или пульта на большом экране.

> Интерфейс приложения сейчас на **русском языке**; английская локализация запланирована. Документация репозитория ведётся на английском и русском языках.

## Скриншоты

<p align="center">
  <img src="docs/screenshots/big-picture-home.webp" alt="Главная Vesper в Big Picture: полноэкранный hero-фон, кнопка «Продолжить» и док постеров" width="100%">
</p>

**Big Picture** (Windows, macOS, Linux и Android TV 9+) — единая консольная оболочка для пульта, геймпада, клавиатуры и мыши.

| Каталог | Страница тайтла |
| --- | --- |
| ![Карусель каталога Big Picture с раскрытой карточкой постера](docs/screenshots/big-picture-catalog.webp) | ![Страница тайтла Big Picture с hero-фоном и эпизодами](docs/screenshots/big-picture-item.webp) |

![Нативное воспроизведение видео с оверлеем управления Vesper](docs/screenshots/big-picture-video-player.webp)

*Нативное воспроизведение на десктопе (libmpv) — полупрозрачный плеер Vesper поверх кадра: прогресс, ±10 с, озвучка и субтитры, масштаб, скорость, таймер сна и очередь.*

**Смартфоны и планшеты на Android 10+**

<p align="center">
  <img src="docs/screenshots/mobile-home.webp" alt="Главная Vesper на смартфоне" width="270">
  <img src="docs/screenshots/mobile-item.webp" alt="Страница сериала Vesper на Android" width="270">
  <img src="docs/screenshots/mobile-audio-player.webp" alt="Полноэкранный мобильный аудиоплеер Vesper" width="270">
</p>

## Ключевые возможности

- **Нативное воспроизведение на всех платформах.** Встроенный **libmpv** на macOS и Windows (аппаратное декодирование, без внешнего плеера), **Media3/ExoPlayer** на Android с foreground-сервисом и MediaSession и внешний `mpv` через JSON IPC как fallback для Linux.
- **Оболочка Big Picture** для десктопа и ТВ: единый 10-футовый консольный интерфейс под управление D-pad, геймпадом, клавиатурой или мышью — пространственная навигация, жёлтые фокус-плашки, панель подсказок, **Quick Access**, экранная клавиатура для пультов и таймер сна, регулировка громкости геймпадом.
- **Музыка без пауз.** На Android следующий элемент очереди разрешается в Rust и добавляется в нативный плейлист Media3, пока играет текущий трек: ExoPlayer заранее буферизует его и переключает без перезагрузки потока; воспроизведение продолжается в фоне через foreground-сервис.
- **Полноэкранный мобильный аудиоплеер.** Прогресс с буферизацией, обложка с размытым фоном, транспорт, режимы повтора, ±10 с, mute, превью следующего трека и шторка очереди; мини-плеер остаётся на всех страницах.
- **Быстрая и удобная медиатека.** Главная с hero-фоном и доком постеров, каталог в виде карусели или сетки, поиск, страницы сериалов/сезонов/эпизодов, альбомов/треков, «Похожие», избранное, бейджи качества (4K / Full HD / 720p / SD), метки таймлайна (заставка, титры, повтор, превью, реклама) и кэш состояния страниц.
- **Не только просмотр.** Передача воспроизведения на другое устройство, пульт через штатный Jellyfin Remote Control, группы SyncPlay, **qBittorrent**-загрузки, поиск и отслеживание серий на **RuTracker.org** и дисковый LRU-кэш, отдающий обложки через отдельный протокол без токена.
- **Проверено на реальных устройствах.** Android TV 9 (WebView Chromium 66) поддерживается через отдельный CSS-пайплайн совместимости; секреты не попадают в WebView; воспроизведение и интерфейс проверялись на физическом Android-устройстве и эмуляторах Android TV.

## Платформы и движки воспроизведения

| Платформа | Статус | Движок видео/аудио | Примечания |
| --- | --- | --- | --- |
| **Windows 10/11** | Поддерживается | Встроенный **libmpv** (встраивание по `wid`, `gpu-next` / D3D11, zero-copy `d3d11va`) | Прозрачный WebView2-оверлей рисует HTML/CSS-плеер поверх нативного видео |
| **macOS** | Поддерживается | Встроенный **libmpv** через render API (`CAOpenGLLayer`) | libmpv и dylibs собираются в бандл при сборке; отдельно ставить mpv пользователю не нужно |
| **Linux** | Fallback-сборка | Внешний процесс `mpv` через JSON IPC | Требуется системный mpv |
| **Android-смартфоны и планшеты** | Поддерживается (Android 10+) | **Media3 / ExoPlayer 1.5.1**, MediaSession, foreground-сервис воспроизведения | Сенсорный интерфейс, полноэкранный мобильный аудиоплеер, фоновое аудио, gapless-предзагрузка плейлиста |
| **Android TV 9+** | Поддерживается (Android 9+) | **Media3 / ExoPlayer** + оболочка Big Picture | Пункт в Leanback-лаунчере, навигация D-pad/пульт/геймпад, CSS с совместимостью с Chromium 66 |

Релизные сборки Android разделены: **Android TV** собирается с `minSdk 28` (Android 9+), **мобильная** версия — с `minSdk 29` (Android 10+); оба APK универсальные (`arm64-v8a` + `armeabi-v7a`). Локальные debug-сборки по умолчанию используют `minSdk 28`, переключается переменной `VESPER_MIN_SDK`. Target/compile SDK — **37**.

## Возможности

### Воспроизведение

- Нативный видеооверлей с автоскрытием управления: пауза/воспроизведение, полоса прогресса с буферизацией и метками глав, пропуск заставки/титров/повтора/превью/рекламы, ±10 с и ускорение перемотки при удержании — и на полосе перемотки, и на поверхности видео.
- Выбор озвучки и субтитров, скорость воспроизведения, масштаб видео (заполнить/вписать), полноэкранный режим, таймер сна.
- **Ночной режим (выравнивание громкости)** для видео на десктопе и Android: пресеты «Комфорт» и «Ночной» сглаживают перепады между тихой речью и громким экшеном/музыкой. На десктопе используется mpv/libavfilter `dynaudnorm` + lookahead-лимитер; на Android — собственный Media3 `AudioProcessor` (компрессор пиков → K-взвешенный leveler по BS.1770 → лимитер), который в выключенном состоянии работает как точный bypass. Переключается в «Настройки → Звук» и кнопкой в панели плеера; музыка не обрабатывается.
- Очередь с режимами повтора (выкл. / вся очередь / один трек) и автопереходом к следующему эпизоду; метки таймлайна формируются из медиа-сегментов и глав Jellyfin.
- Передача воспроизведения (hand-off): подготовка и продолжение на другом клиенте Vesper с индикатором прогресса.
- На Android: нативный плейлист Media3 с предзагрузкой следующего трека для бесшовных музыкальных переходов, настроенный `LoadControl` (минимум 25 с / максимум 120 с буфера, пороги 1,5 с / 3 с) и сетевой wake mode для стабильного фонового воспроизведения.
- В Big Picture громкость в видеоплеере — это **только кнопка mute** (без ползунка, на котором застревает D-pad); громкость меняется лепестками/триггерами геймпада или `↑`/`↓` на поверхности видео, с HUD громкости.

### Big Picture (ТВ и консольный режим на десктопе)

- Пространственная навигация по фокусу для D-pad, геймпада, клавиатуры и мыши; запоминание фокуса на страницу; плавные переходы; адаптивное масштабирование `--bp-zoom` от ТВ-канваса 960×540 до 4K-мониторов.
- Главная: полноэкранный фон и описание, «Смотреть/Продолжить» с заливкой прогресса, избранное, нижний док постеров с раскрывающейся панелью информации; автопрокрутка hero отключается, пока пользователь управляет пультом.
- Каталоги: горизонтальная карусель крупных постеров с раскрывающейся панелью информации и одноэтапным центрированием по итоговой раскладке — либо плотная сетка; выбранный вид запоминается.
- Quick Access (`F1` / Start) с управлением текущим воспроизведением, громкостью, таймером сна и быстрыми разделами; экранная русская клавиатура с рабочей раскладкой и возвратом фокуса.
- Геймпад: A/Enter — подтвердить, B/Back — назад, X — избранное, Y — в очередь, Start — Quick Access; **LB/RB, LT/RT и дополнительные лепестки меняют громкость шагом 5 %** с автоповтором при удержании и HUD.
- Обратная связь: звуки интерфейса и вибрация, пульс в углу вместо перекрывающих тостов, индикаторы буферизации на кнопках.

### Мобильные устройства и Android TV

- Сенсорная раскладка с учётом safe-area и нижних панелей.
- Полноэкранный аудиоплеер открывается по нажатию на мини-плеер: обложка, размытый фон, прогресс с буферизацией, повтор/предыдущий/играть/следующий/стоп, ±10 с, mute, превью следующего трека и очередь.
- Аппаратная кнопка «Назад» / `Escape` закрывает плеер и шторку очереди; воспроизведение продолжается в foreground-сервисе.
- Совместимость с Android TV 9: `scripts/legacyCss.ts` генерирует fallback для Chromium 66 (`clamp`, `min/max`, `env`, `inset`, `:has/:is/:where`, `:focus-visible`), текстовые поля помечаются `readonly`, чтобы системная IME не перехватывала D-pad, а ввод обеспечивает встроенная экранная клавиатура.

### Медиатека, поиск и пульт

- Вход в Jellyfin для нескольких серверов, быстрое обнаружение и переключение серверов.
- Подборки Главной (продолжить просмотр, следующие серии, новинки), библиотеки, поиск, страницы фильмов/сериалов/альбомов, сезоны и эпизоды, похожие тайтлы, избранное и отметки о просмотре.
- Кэш данных страниц для мгновенного возврата назад; дисковый LRU-кэш для изображений, метаданных и медиа-блобов (обложки отдаются через протокол `vesperimg://` — токен Jellyfin не попадает в WebView).
- Пульт: Jellyfin Sessions API + WebSocket (`Playstate`, `GeneralCommand`, `Play`) и опциональный собственный `vesper-relay` (axum WebSocket relay) для расширенных команд вроде скорости воспроизведения и абсолютного состояния полноэкранного режима.
- SyncPlay: управление группами, таймлайн команд (`When + PositionTicks`), коррекция дрейфа с подстройкой скорости и порогом перемотки 400 мс, отчёты ping/ready/buffer.
- Загрузки через qBittorrent WebUI API v2 (добавление magnet/торрентов, категории, пауза/возобновление, удаление) и поиск по RuTracker.org: разбор названий релизов, фильтр качества, `.torrent` в qBittorrent в один клик, отслеживание серий с фоновыми проверками и автозагрузкой новых эпизодов.
- Секреты (токены Jellyfin, доступы qBittorrent/RuTracker) хранятся в системном хранилище ключей (`keyring`), с резервным JSON-файлом `0600` только в отладочных сборках.

## Архитектура

```
┌──────────────────────────── оболочка Tauri 2 ─────────────────────────┐
│  Vue 3 + TypeScript + Pinia + Vue Router + SCSS (только UI)           │
│        ▲ типизированные IPC-команды / события (src/lib/api.ts)         │
│  Rust workspace (предметная логика, единственный источник истины)     │
│   ├─ vesper-core          ошибки, идентификатор устройства, URL        │
│   ├─ vesper-jellyfin      REST + WebSocket, сессии, SyncPlay           │
│   ├─ vesper-playback      очередь, PlayerEngine, libmpv и mpv IPC      │
│   ├─ vesper-syncplay      таймлайн SyncPlay и коррекция дрейфа         │
│   ├─ vesper-remote        расширенный протокол пульта                  │
│   ├─ vesper-relay         axum WebSocket relay для пульта              │
│   ├─ vesper-cache         дисковый LRU-кэш (обложки, метаданные)       │
│   ├─ vesper-qbittorrent   клиент qBittorrent WebUI API v2              │
│   └─ vesper-rutracker     модели RuTracker, парсер поиска, трекинг     │
└────────────────────────────────────────────────────────────────────────┘
```

Фронтенд никогда не обращается к Jellyfin, qBittorrent или RuTracker напрямую и не имеет доступа к токенам. Rust предоставляет крупные команды и типизированные снимки состояния; нативные движки воспроизведения реализуют трейт `PlayerEngine` (libmpv на десктопе, Media3 через Kotlin-плагин на Android).

Архитектурные решения описаны в [`docs/adr/`](docs/adr).

## Структура репозитория

```
src/                       Vue 3 + TypeScript + Pinia UI
  components/              PlayerBar, VideoPlayerOverlay, MobileAudioPlayer, CatalogRail,
                           BigPictureHud, QuickAccess, OnScreenKeyboard, QueuePanel, …
  views/                   Home, Library, Item, Search, Remote, Downloads, Trackers, Settings
  stores/                  player, session, ui, remote, syncplay, handoff, таймер сна
  lib/                     слой api, движок фокуса Big Picture (tvNav.ts), форматирование, кэш
  styles/                  SCSS-токены; _bigpicture.scss для консольной оболочки
src-tauri/                 оболочка Tauri: команды, события, сервис плеера, Jellyfin-пульт,
                           hand-off, мост Media3, RuTracker, кастомный протокол изображений
  gen/android/             Android-проект Tauri (Gradle, Kotlin-плагин Media3, манифест)
  resources/mpv/README.md  описание раскладки встроенного mpv (бинарники в git не хранятся)
crates/                    крейты Rust workspace (см. «Архитектура»)
scripts/                   bundle-mpv.mjs, legacyCss.ts (CSS-фолбэки для Chromium 66)
docs/adr/                  архитектурные решения (ADR)
docs/design/               концепт дизайна интерфейса
.github/                   CI, release-workflow, формы issue, шаблон PR, Dependabot
```

## Начало работы

Готовые сборки публикуются на странице [Releases](https://github.com/gravity-ds/vesper/releases):

| Платформа | Файл |
| --- | --- |
| Windows 10/11 x64 | `Vesper-<версия>-windows-x64-setup.exe` (NSIS) и `.msi` |
| macOS (Apple Silicon) | `Vesper-<версия>-macos-arm64.dmg` |
| macOS (Intel / Rosetta) | `Vesper-<версия>-macos-x64.dmg` |
| Linux x64 | `Vesper-<версия>-linux-x64.AppImage` и `.deb` |
| Android TV 9+ | `Vesper-<версия>-android-tv.apk` — minSdk 28, `arm64-v8a` + `armeabi-v7a` |
| Android 10+ смартфоны/планшеты | `Vesper-<версия>-android-mobile.apk` — minSdk 29, `arm64-v8a` + `armeabi-v7a` |

К каждому релизу прилагаются контрольные суммы `SHA256SUMS.txt`. Десктопные сборки не подписаны сертификатами Apple/Microsoft (на macOS откройте через правый клик → «Открыть», на Windows подтвердите SmartScreen). Релизы собираются в [`.github/workflows/release.yml`](.github/workflows/release.yml) по тегу `v*`.

- **Windows 10/11** — WebView2 Runtime (уже есть в актуальных сборках Windows).
- **macOS** — нативные сборки для Apple Silicon (arm64) и Intel (x86_64); libmpv и библиотеки поставляются внутри приложения.
- **Linux** — WebKitGTK 4.1 и системные библиотеки `mpv` (`sudo apt install mpv` или пакет вашего дистрибутива; бинарник mpv входит в AppImage); Linux остаётся fallback-сборкой.
- **Android TV 9+** — установите `Vesper-<версия>-android-tv.apk`; пункт в Leanback-лаунчере включён.
- **Android 10+** — устанавливайте `Vesper-<версия>-android-mobile.apk` на смартфоны и планшеты.

Также понадобится доступный сервер **Jellyfin** и учётная запись на нём.

## Разработка

### Требования

- [Rust](https://rustup.rs) (stable, edition 2021)
- [Node.js](https://nodejs.org) 22+ и **pnpm 10**
- [Системные зависимости Tauri 2](https://tauri.app/start/prerequisites/) для вашей ОС (WebKitGTK на Linux, Xcode command line tools на macOS, WebView2 на Windows)
- `mpv`, доступный во время сборки, чтобы встроить его в приложение (macOS Apple Silicon: `brew install mpv`; Intel macOS: готовые x86_64 `mpv` + `libmpv` через `VESPER_MPV_PATH` / `VESPER_LIBMPV_PATH`; Linux: пакет дистрибутива)

### Установка и основные команды

```bash
pnpm install
pnpm prepare:mpv      # собрать mpv / libmpv в src-tauri/resources/mpv (каталог в .gitignore)
pnpm tauri dev        # десктопное приложение в режиме разработки
```

| Команда | Назначение |
| --- | --- |
| `pnpm dev` | Только dev-сервер Vite (работа над UI без Tauri API) |
| `pnpm tauri dev` | Десктопное приложение в режиме разработки |
| `pnpm dev:mcp` | Dev-приложение с включённым мостом автоматизации MCP (см. ниже) |
| `pnpm typecheck` | `vue-tsc --noEmit` |
| `pnpm test` | Юнит-тесты Vitest |
| `pnpm build` | Проверка типов + продакшен-сборка фронтенда |
| `cargo test --workspace` | Тесты Rust workspace |
| `cargo clippy --workspace --all-targets` | Линтер Rust |

### Сборка mpv на Windows

Для Windows нужны `mpv.exe` и `libmpv-2.dll` из подходящего архива `mpv-dev-x86_64-*.7z`. Положите их рядом друг с другом (или укажите `VESPER_LIBMPV_PATH` на `libmpv-2.dll`) и выполните:

```powershell
$env:VESPER_LIBMPV_PATH = "C:\path\to\libmpv-2.dll"
pnpm prepare:mpv --from C:\path\to\mpv.exe
```

### Сборка для Android

Требуются: Android SDK с платформой 37, NDK **29.0.13846066**, JDK 17+ (подходит JBR из Android Studio) и цели Rust `aarch64-linux-android` + `i686-linux-android` (или `x86_64-linux-android` для эмуляторов). Android-проект Tauri находится в `src-tauri/gen/android` (пересоздать: `pnpm tauri android init`).

```bash
pnpm tauri android dev
pnpm tauri android build --debug --apk --target aarch64 i686 --ci
# → src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk

# Релизные сборки: по умолчанию ТВ (minSdk 28); для mobile — minSdk 29.
VESPER_MIN_SDK=29 pnpm tauri android build --apk --target aarch64 armv7 --ci
# → src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk
```

Подпись Android-релизов читается из `src-tauri/gen/android/keystore.properties` (`keyAlias`, `password`, `storeFile`; файл в `.gitignore`). Без него релизная сборка остаётся неподписанной. В CI файл создаётся из секретов репозитория `ANDROID_KEY_BASE64`, `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD`, а при их отсутствии используется публичный CI-ключ `src-tauri/gen/android/vesper-ci.keystore`, чтобы каждый GitHub-релиз устанавливался и обновлялся поверх предыдущего.

### Расширенный relay для пульта

```bash
cargo run -p vesper-relay -- --port 8787
```

### Тестирование через Tauri MCP

В репозитории есть dev-only мост MCP (`tauri-plugin-mcp-bridge`) для автоматизации UI и IPC:

```bash
pnpm dev:mcp   # tauri dev -c src-tauri/tauri.mcp.conf.json -- --features mcp-bridge
```

- Мост слушает `127.0.0.1` и сканирует порты начиная с **9323** (чтобы не пересекаться с другими Tauri-приложениями на 9223). Выбранный порт пишется в лог: `WebSocket server listening on: 127.0.0.1:93xx`.
- Подключение через CLI `tauri-mcp`: например, `tauri-mcp driver-session start --port 9323`, затем `webview-screenshot`, `webview-execute-js`, `ipc-execute-command`.
- Мост компилируется только с Cargo-фичей `mcp-bridge` (плюс debug assertions) и не попадает в обычные и релизные сборки. `tauri.mcp.conf.json` включает его вместе с capability `mcp-bridge-capability`.

### Секреты в отладочных сборках

Debug-сборки хранят токены в `<app-data>/secrets.json` (права `0600`) вместо системного хранилища, чтобы пересборки не упирались в запрос keychain; `VESPER_USE_KEYRING=1` заставляет использовать keychain и в debug. Release-сборки по умолчанию используют системное хранилище.

## Документация

- [Архитектурные решения (ADR)](docs/adr)
- [Руководство для контрибьюторов](CONTRIBUTING.ru.md) · [in English](CONTRIBUTING.md)
- [Политика безопасности](SECURITY.ru.md) · [in English](SECURITY.md)
- [Кодекс поведения](CODE_OF_CONDUCT.ru.md) · [in English](CODE_OF_CONDUCT.md)
- [История изменений](CHANGELOG.md)
- [Концепт дизайна интерфейса](docs/design/vesper-concept.html)
- [Чек-лист публикации на GitHub](docs/GITHUB_PUBLISH.md)

## Лицензия и правовая информация

Проект распространяется по лицензии **GNU General Public License v3.0 only** (`GPL-3.0-only`). Полный текст — в [LICENSE](LICENSE).

Vesper — независимый проект, не связанный с Jellyfin, qBittorrent, RuTracker.org, mpv и другими упомянутыми сторонними проектами, не одобренный и не спонсируемый ими. Все товарные знаки принадлежат их владельцам.
