# Security & Code Signing Policy

## Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

### Roles & Responsibilities
- **Committers & Reviewers:** Project maintainers listed in the repository's GitHub team / CODEOWNERS.
- **Approvers:** Only designated repository maintainers may approve SignPath Foundation signing requests for official tagged releases built exclusively by GitHub Actions (`.github/workflows/release.yml`) from the protected `main` branch.

### Build & Integrity Guarantees
- Release binaries (`GhastLauncher.exe`) are built reproducibly via GitHub Actions on `windows-latest` with `cargo build --release --locked`.
- All downloads performed by the launcher strictly require `HTTPS` (`https://`), prevent ZIP path-traversal via `enclosed_name()`, and verify executable `SHA-256` checksums before launching.

## Privacy Policy

GhastMC Launcher does not collect, track, or sell personal data or telemetry.
- Local preferences (chosen Minecraft username, render distance, resolution, launch behavior) are stored solely on the user's machine under `%LOCALAPPDATA%\GhastClient\launcher_config.json`.
- Network requests are limited to:
  1. `https://api.ghastmc.com/api/launcher/manifest` — checking for client updates, announcements, and expected `SHA-256` checksums.
  2. Official HTTPS download URL specified in the manifest — downloading client updates when requested by the user.
  3. Minecraft Server List Ping (TCP 25565) to `play.ghastmc.com` — displaying live online player count and latency.

## Reporting a Vulnerability

If you discover a security vulnerability in GhastMC Launcher, please open a private security advisory on GitHub or contact the GhastMC administration via [ghastmc.com](https://ghastmc.com).
