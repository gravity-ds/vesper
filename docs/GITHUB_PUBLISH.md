# Публикация Vesper на GitHub

Чек-лист для сопровождающих: как выложить репозиторий на GitHub так, чтобы он выглядел готовым проектом и не утащил в публичный доступ внутренние данные из истории приватного репозитория.

## Что уже подготовлено

- Двуязычная документация: `README.md` (EN) + `README.ru.md` (RU), `CONTRIBUTING`, `SECURITY`, `CODE_OF_CONDUCT` — каждая на двух языках, `CHANGELOG.md`.
- GitHub-обвязка: `.github/workflows/ci.yml` (Rust: тесты, проверка оболочки, clippy; Web: typecheck, тесты, сборка), `.github/workflows/release.yml` (сборка и публикация релизов Windows / macOS / Linux / Android TV 9+ / Android 10+ по тегу `v*`), Dependabot (npm / cargo / actions), формы Issue на английском и русском, шаблон PR, `config.yml`.
- Гигиена репозитория: `.gitattributes` (LF, бинарники, `gradlew`), `.editorconfig`, расширенный `.gitignore`, метаданные в `Cargo.toml` / `package.json`.
- Приватные адреса и имена из кода/тестов/дизайн-макета заменены на `jellyfin.example.com`, `alex`, `test-user`.
- Внутренние рабочие журналы (`docs/STATUS.md`, `docs/NIGHT_SHIFT_PLAN.md`) **вынесены из публичного дерева** в локальную игнорируемую папку `.dev/internal-docs/`. Не добавляйте их в публичный репозиторий.
- Везде, где нужен адрес репозитория, стоит плейсхолдер **`OWNER/vesper`** (в `README*`, `CONTRIBUTING*`, `SECURITY*`, `CODE_OF_CONDUCT*`, `CHANGELOG.md`, `Cargo.toml`, `package.json`, `docs/GITHUB_PUBLISH.md`, `.github/ISSUE_TEMPLATE/config.yml`). Скрипт ниже заменяет его везде, кроме этого документа и самого скрипта.

## Шаг 1. Подставить свой GitHub-аккаунт и имя репозитория

```bash
node scripts/set-github-repo.mjs <owner>/<repo>
# пример: node scripts/set-github-repo.mjs your-account/vesper
```

Скрипт заменит `OWNER/vesper` во всех отслеживаемых текстовых файлах. Проверьте, что плейсхолдеров не осталось:

```bash
git grep -n "OWNER/vesper" -- . ":!docs/GITHUB_PUBLISH.md" ":!scripts/set-github-repo.mjs"
```

(В самом скрипте и этом документе упоминание плейсхолдера допустимо.)

## Шаг 2. Выбрать способ публикации (важно: история)

Текущий репозиторий ведёт историю от приватного сервера, и в **старых коммитах** могут оставаться внутренние адреса, имена и рабочие журналы, даже если в текущем дереве они уже почищены. Для публичного GitHub-репозитория надёжнее опубликовать **чистую историю** одним стартовым коммитом (или переписать историю `git filter-repo`, если она нужна):

```bash
# Приватный origin остаётся как есть.
# Создаём отдельную публичную ветку с чистым коммитом:
git checkout --orphan public
git add -A
git status                  # убедиться: .dev/ и внутренние журналы не попали
git commit -m "chore: initial public release v0.1.0"

# Создайте на GitHub пустой репозиторий <owner>/<repo> (без README/.gitignore/license)
git remote add github https://github.com/<owner>/<repo>.git
git push github public:main
```

Если нужна полная история — используйте `git filter-repo --invert-paths --path docs/STATUS.md --path docs/NIGHT_SHIFT_PLAN.md` и дополнительно проверьте grep'ом старые адреса/имена перед пушем.

## Шаг 3. Настроить репозиторий на GitHub

### About

**Description (EN):**

> Modern Jellyfin client for Windows, macOS, Linux, Android and Android TV — Rust core, native playback (libmpv / Media3), Big Picture console shell, SyncPlay, remote control, qBittorrent & RuTracker.

**Description (RU):**

> Современный клиент Jellyfin для Windows, macOS, Linux, Android и Android TV — ядро на Rust, нативное воспроизведение (libmpv / Media3), оболочка Big Picture, SyncPlay, пульт, qBittorrent и RuTracker.

**Topics:**

`jellyfin`, `jellyfin-client`, `tauri`, `rust`, `vue`, `typescript`, `android`, `android-tv`, `media3`, `exoplayer`, `libmpv`, `mpv`, `syncplay`, `qbittorrent`, `rutracker`, `desktop-app`, `windows`, `macos`, `linux`, `media-player`, `music-player`

Website можно оставить пустым. Releases/ Packages включаются по мере надобности.

### Security

- **Settings → Security**: включить **Private vulnerability reporting** (нужно для `SECURITY.md`), **Dependabot alerts**, **Dependabot security updates**, **Secret scanning** и **Push protection**.
- **Settings → Code security**: убедиться, что Dependabot включён (конфиг уже лежит в `.github/dependabot.yml`).

### Actions и защита ветки

- **Settings → Actions → General**: разрешить GitHub Actions; по умолчанию права `contents: read` уже заданы в workflow.
- Первый пуш в `main` запустит CI (jobs `Rust (tests, shell check, clippy)` и `Web (typecheck, tests, build)`).
- Рекомендуется **Ruleset / Branch protection** для `main`: требовать Pull Request, требовать успешные проверки CI, запретить force-push.
- **Labels**: шаблоны Issue ссылаются на `bug` и `enhancement` — они уже есть в GitHub по умолчанию. При желании добавьте `documentation`, `good first issue`, `question`.

### Releases

Релиз запускается тегом `v*`:

```bash
git tag -a v0.1.0 -m "Vesper 0.1.0"
git push github v0.1.0
```

Workflow `Release` соберёт и приложит к GitHub Release:

- **Windows x64** — `Vesper-<ver>-windows-x64-setup.exe` (NSIS) и `.msi`; mpv и libmpv подтягиваются из `zhongfly/mpv-winbuild`.
- **macOS (Apple Silicon arm64)** — `Vesper-<ver>-macos-arm64.dmg` и **macOS (Intel x86_64)** — `Vesper-<ver>-macos-x64.dmg`; `mpv` (официальная сборка mpv-player) и `libmpv` (media-kit) соответствующих архитектур встраиваются в бандл. Обе архитектуры собираются на Intel-пуле GitHub-раннеров: arm64-сборка кросс-компилируется с arm64 mpv/libmpv, поэтому не зависит от недоступных по capacity Apple Silicon раннеров. Для локальной сборки на Apple Silicon подойдёт `brew install mpv && pnpm prepare:mpv`, для кросс-сборки — `VESPER_TARGET_ARCH=arm64 VESPER_MPV_PATH=... VESPER_LIBMPV_PATH=... pnpm prepare:mpv && pnpm tauri build --target aarch64-apple-darwin`.
- **Linux x64** — `Vesper-<ver>-linux-x64.AppImage` и `.deb`.
- **Android TV 9+** — `Vesper-<ver>-android-tv.apk` (`minSdk 28`, `arm64-v8a` + `armeabi-v7a`).
- **Android 10+ (смартфоны/планшеты)** — `Vesper-<ver>-android-mobile.apk` (`minSdk 29`, те же ABI).
- `SHA256SUMS.txt` со всеми контрольными суммами.

**Подпись Android.** По умолчанию workflow подписывает APK публичным CI-ключом `src-tauri/gen/android/vesper-ci.keystore` (alias `androiddebugkey`, пароль `android`). Он даёт стабильную подпись между релизами и совпадает с debug-сборками. Для приватного production-ключа добавьте в **Settings → Secrets and variables → Actions** секреты `ANDROID_KEY_BASE64` (base64 от `.jks`), `ANDROID_KEY_ALIAS`, `ANDROID_KEY_PASSWORD` — workflow сам создаст `keystore.properties`. Файлы `keystore.properties`, `key.properties`, `local.properties` уже в `.gitignore` у `gen/android`. Desktop-сборки не подписаны сертификатами Apple/Microsoft: на macOS открывайте через правый клик → «Открыть», на Windows подтверждайте SmartScreen.

### Прочее

- Проверьте, что GitHub определил лицензию **GPL-3.0** (из `LICENSE`).
- При желании добавьте Social preview (1280×640) в **Settings → General → Social preview**.
- Включите **Discussions**, если нужны вопросы/идеи вне Issue.
- Проверьте вкладку **Insights → Community Standards**: README, LICENSE, CONTRIBUTING, CODE_OF_CONDUCT, SECURITY и шаблоны должны отобразиться как заполненные.

## Что не публиковать

- `.dev/` (локальные сборки, логи, бэкапы, `internal-docs/STATUS.md` и `NIGHT_SHIFT_PLAN.md`) — в `.gitignore`.
- `src-tauri/resources/mpv/*` (бинарники mpv/libmpv собираются `pnpm prepare:mpv`) — в `.gitignore`.
- `src-tauri/gen/android/local.properties`, `key.properties`, `keystore.properties`, папки `build/` — игнорируются `gen/android/.gitignore`.
- Токены, `secrets.json`, пароли, приватные адреса серверов и устройств.

## Проверка после публикации

Пройдитесь поиском по репозиторию: не должно остаться приватных доменов и IP-адресов, личных имён и логинов, локальных путей (`/Users/`, `C:\Users`), токенов и временных файлов. Также убедитесь, что в списке файлов на GitHub нет `docs/STATUS.md`, `docs/NIGHT_SHIFT_PLAN.md` и `.dev/`.
