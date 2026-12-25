# Releasing Kelvinium

GitHub Actions builds, tests, packages and signs a release when a version tag is pushed (`.github/workflows/release.yml`).

1. Set the new version in `Cargo.toml`, run `cargo check` so that `Cargo.lock` follows, and commit both.
2. `git tag v<version> && git push origin v<version>`. The tag must match `Cargo.toml`.
3. When every job is green, open the draft on the Releases page, read the notes and publish it. Installed copies are offered the update after that.

A version with a suffix, such as `0.3.0-rc.1`, becomes a pre-release, which installed copies are not offered.

## Set up once

- Enable workflows on the Actions tab of the fork.
- Add the repository secret `KELVIN_UPDATE_SIGNING_KEY` (64 hexadecimal characters). Its public half is `PUBLIC_KEY` in `crates/engine/src/update/trust.rs`. Keep a copy: without it, installed copies refuse every later update.

## Limits

- No macOS package: it needs an Apple Developer ID, and the updater accepts only the team that is compiled in.
- The Windows package has no Authenticode signature, so SmartScreen may warn.
