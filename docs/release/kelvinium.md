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

## Take in changes of the original Kelvin

The original gets hundreds of commits a day, so take them in every day or two, as one merge, before other work.

1. `scripts/sync-upstream.sh` shows the new commits and the files that would conflict. It changes nothing.
2. `scripts/sync-upstream.sh merge` starts the merge on `plan/upstream-sync`. Git records each resolution (`rerere`) and applies it again when the same conflict returns.
3. In a conflict, keep the structure and names of the original and put our behaviour into them. A test that the original deleted stays deleted unless it covers our code.
4. When the original brings a KiCad 11 feature that we already have, revert our commits of that feature first and take theirs. Keep our references from KiCad 11 (`crates/engine/tests/data/kicad11`) and our tests (`kicad11/rc1_tests.rs` and its neighbours): they check their code. Then put back only what they lack.
5. Check by hand: `counts()` in `crates/engine/src/usage.rs` stays `false`, so no copy of Kelvinium reports to the original's server; the update address and `PUBLIC_KEY` stay ours.
6. Run the engine tests and the five gates, merge into the plan branch, then push.

Merge, never rebase: a rebase brings every old conflict back once per commit. Put our code into files of its own (`crates/engine/src/kicad11`, `vendor/ecad-format`) and change files of the original in as few lines as possible.
