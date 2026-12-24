# AGENTS.md

Follow [CLAUDE.md](CLAUDE.md) for architecture, build commands, Immich API rules, docs, and code style.

## Pre-Commit Quality Checklist (Codacy & SonarCloud)

Do:
- Run `cargo fmt --all -- --check` and `cargo clippy --locked --offline --all-targets --all-features -- -D warnings`.
- Run `flatpak-venv/bin/lizard -C 15 -L 50 -w <changed-files>` so every function stays at `CCN <= 15` (aim for `<= 10`) and `NLOC <= 50` (aim for `<= 45`).
- Run `cargo test --locked --offline` and, when touching `.desktop` or strings, `desktop-file-validate` and `scripts/i18n.sh check`.
- Extract shared helpers on the second copy (e.g. `dialogs::list_dialog`, `admin::tab_scroller`, `admin::editor_dialog`, `lightbox::stack::strip_thumb_button`, `ImmichApiClient::download_bytes`).
- Wrap CSS `transition` and motion `transform` rules inside `@media (prefers-reduced-motion: no-preference)` and add explicit resets under `@media (prefers-reduced-motion: reduce)`.
- Group related GTK widgets into small structs (`ControlsParts`, `BulkParts`, `TransferParts`) so constructors stay under 50 NLOC.
- Place `AdwActionRow` only inside a `GtkListBox` or `PreferencesGroup::add`, never a `GtkBox`.
- Keep new files modular and well under 500 NLOC.

Do NOT:
- Do not rely on `cargo clippy` alone for complexity or length (clippy misses `?` branches, `match` arms, and Codacy's 50-NLOC limit).
- Do not add `#[allow]` or `#[expect]` suppressions (only pre-existing exception: `dead_code` on `move_to_trash` in `src/library/album_sync.rs`).
- Do not run `cargo clippy --fix` (it emits `gtk4::`, which fails because the crate is renamed `gtk`).
- Do not leave bare CSS `transition:`/`transform:` animations outside `prefers-reduced-motion: no-preference`, even if a global `*` reset exists later.
- Do not duplicate `ToolbarView` + `HeaderBar` + `ScrolledWindow` dialog/tab boilerplate or HTTP download boilerplate across modules.
- Do not add emojis to `README.md` or logging code.
- Do not add unnecessary wildcard imports in new test modules.
