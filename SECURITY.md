# Security Policy

**English** · [Русский](SECURITY.ru.md)

## Supported versions

Vesper is a pre-1.0 project. Security fixes are made on `main` and included in the next release.

| Version | Supported |
| --- | --- |
| `main` / latest release | ✅ |
| Older releases | ❌ |

## Reporting a vulnerability

**Please do not report security vulnerabilities through public GitHub issues, discussions or pull requests.**

Use GitHub's private vulnerability reporting:

1. Open the repository's **Security** tab and click **Report a vulnerability** (or open <https://github.com/gravity-ds/vesper/security/advisories/new>).
2. Describe the issue: affected version/commit, platform (Windows, macOS, Linux, Android, Android TV), a clear description of the impact and step-by-step reproduction.
3. Attach logs or screenshots only after removing tokens, passwords, server URLs and other personal data.

> If private reporting is not yet enabled on the repository, contact the maintainers through the e-mail listed in the repository profile with the subject `Vesper security` and ask for a private channel before sharing details.

Please include, when possible:

- the exact commit hash or release version;
- the Jellyfin server version and how Vesper connects to it;
- a minimal proof of concept (for example, a modified response from the server, a malicious `.torrent`/HTML page or a crafted remote command);
- what an attacker could achieve.

## What to expect

- We aim to acknowledge a report within **72 hours**.
- We will confirm the issue, discuss severity and plan a fix, and keep you updated on progress.
- With your permission, we will credit you in the published security advisory.
- Please give us a reasonable window to ship a fix before public disclosure.

## Scope

**In scope** — vulnerabilities in Vesper's own code:

- the Tauri shell and Android app (Kotlin/Media3 plugin, Deep Links, intent handling);
- the Rust crates (`vesper-*`): Jellyfin client, playback orchestration, cache, remote and relay, SyncPlay, qBittorrent/RuTracker clients;
- the Vue frontend: IPC boundaries, token or secret exposure to the WebView, remote control authorization, XSS in rendered metadata/subtitles, and unsafe HTML injection;
- the extended remote relay (`vesper-relay`) and command handling from untrusted peers;
- the release/dev tooling shipped in this repository, including accidental leakage of secrets into logs or artifacts.

**Out of scope** — issues in third-party software (report them upstream): Jellyfin Server, mpv/libmpv and FFmpeg, Media3/ExoPlayer, qBittorrent, RuTracker.org, Tauri/WebView2/WebKitGTK, or the user's own server/network misconfiguration.

## Security notes

- Jellyfin tokens, qBittorrent credentials and RuTracker passwords are kept in the Rust process and stored in the OS keychain (`keyring`). They are never sent to the WebView; artwork is proxied through the custom `vesperimg` protocol.
- Debug builds store secrets in `<app-data>/secrets.json` with `0600` permissions (to avoid keychain prompts during development). Do not share this file; release builds use the OS keychain by default.
- The MCP automation bridge is a development-only Cargo feature (`mcp-bridge`) and listens on `127.0.0.1`; it is not compiled into normal or release builds.
- The optional `vesper-relay` verifies Jellyfin credentials (`/Users/Me`) before accepting remote peers.
- Vesper contains no telemetry or analytics. Network traffic goes only to the servers you configure (Jellyfin, qBittorrent), RuTracker.org when you use the trackers page, and an optional relay you run yourself.
- When reporting a bug that includes logs, remove `Authorization` headers, `api_key` query parameters, tokens and server URLs first.
