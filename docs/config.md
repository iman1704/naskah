# `config`

Source: `src/config.rs`

## Purpose

Loads Naskah's TOML configuration and resolves the settings the app needs at startup: the notes directory, the external editor command, whether remote images may be fetched, link settings, `.gitignore` filtering, code file visibility, the code viewer's line-number gutter, and the color theme.

## What it handles

- Debug builds (`cfg!(debug_assertions)`) prefer the project-local config at `<project>/.naskah/naskah.toml`, resolved from `CARGO_MANIFEST_DIR` so it works regardless of the current directory. If the file is missing it is created with commented defaults like the standard config, and the example theme is installed under `.naskah/themes/example/theme.toml`. This keeps development from touching the real config. Release builds ignore the dev path.
- Otherwise uses `$XDG_CONFIG_HOME/naskah/naskah.toml` when `XDG_CONFIG_HOME` is set to an absolute path, otherwise `$HOME/.config/naskah/naskah.toml`. Relative XDG values are ignored.
- Creates the config file and any missing parent directories with commented defaults on first run.
- Writes the bundled example theme to `themes/example/theme.toml` beside the config file on every config load, creating any missing directories. The file is overwritten if it already exists, so an install or upgrade always gets the template that matches the installed version. It is reference material only: copy it to `themes/<name>/theme.toml` before editing, then select that name with `theme = "<name>"`.
- Parses TOML with serde. Missing keys use defaults, and unknown keys (including the legacy `pager`) are ignored.
- Never rewrites an existing config file at load; the only rewrite is the in-app ignore action, which appends to `code_extensions_exclude` in place (see `exclude_extensions` below).
- Resolves `notes_dir`: empty means the current working directory, a leading `~` or `~/` expands to `$HOME`, and relative paths are joined to the current working directory so the result is absolute.
- Resolves `editor`: the trimmed config value wins, then a non-empty `$EDITOR`, otherwise `None`.
- Reads `fetch_remote_images` (default `true`). When false, the app disables `http`/`https` image fetching; local images still render.
- Reads `wikilinks` (default `true`) and `link_opener` (default empty). A non-empty `link_opener` is trimmed and stored as the configured external-link command; an empty value becomes `None`, meaning use the platform default (`open` on macOS, `xdg-open` elsewhere). The app uses `wikilinks` for indexing and rendering; the binary splits and runs `link_opener` (via `editor::split`, never a shell) when an external link is followed.
- Reads `respect_gitignore` (default `false`). When true, the binary and `App` pass the toggle to browser listings, background folder scans, and the search snapshot so entries matched by `.gitignore` files under `notes_dir` are hidden consistently. Existing behavior keeps ignored files visible unless the key is enabled.
- Reads `code_extensions` (default empty). The allowlist controls which non-markdown files appear in the browser's `FILES` section (or `NOTES` when no code files are visible): entries are case-insensitive, an optional leading dot is accepted, empty/absent means markdown-only, and `"*"` allows every visible non-markdown file. Markdown files are always notes regardless of the list. The parsed value is `crate::browser::CodeExtensions`; the binary passes it to `browser::list_with` and stores it on `App`, which also carries the same filter to the background search scan so allowed code files are searchable by filename.
- Reads `code_extensions_exclude` (default empty). The denylist uses the same syntax and takes precedence over the allowlist, including `"*"`: an excluded extension is hidden even when allowed, and `"*"` there hides every code file. It only subtracts — with an empty allowlist the browser stays markdown-only. Markdown notes are never affected.
- Reads `code_line_numbers` (default `true`). It controls only the standalone code viewer's line-number gutter, not the Markdown reader. Omitting it leaves existing files untouched and resolves to `true`; newly created config files include `code_line_numbers = true` with a comment.
- Reads `theme` (default empty). An omitted, empty, or `"default"` value selects the built-in `Theme` without reading a file. Any other value resolves to `themes/<name>/theme.toml` beside the config file and is loaded with `Theme::load`; names containing a path separator or `.`/`..` are rejected. The file's `[colors]` table holds UI colors, `[reader]` holds markdown body colors, and the optional `[syntax]` table holds code-block syntax colors. Theme file, TOML, and color errors surface as `ConfigError::Theme(ThemeError)`, whose message names the file.
- Returns typed `ConfigError` values for unreadable, unwritable, or invalid config files, for theme-loading failures, and for missing HOME when `~` expansion is needed.

## What it does not handle

- No CLI overrides for config values.
- No check that `notes_dir` exists or is a directory. Listing returns its own error.
- No parsing or splitting of the editor or link-opener commands. Editor splitting belongs to `src/editor.rs`; the binary reuses it for the link opener.
- No hot reload of the config file or theme while the app runs.

## Dependencies

- `std::env` — read `XDG_CONFIG_HOME`, `HOME`, `EDITOR`, and the current directory.
- `std::fs` / `std::io` — read and create the config file.
- `std::path` — build and resolve paths.
- `serde` — deserialize the TOML values.
- `toml` — parse the config file.
- `toml_edit` — append to `code_extensions_exclude` while preserving comments, formatting, and unrelated keys.
- `crate::browser` — `CodeExtensions` for the parsed code-file visibility allowlist and denylist.
- `respect_gitignore` — raw boolean stored on `Config` for browser/folder-scan/search filtering.
- `crate::ui::theme` — the `Theme` value and `ThemeError` raised while loading the theme file.
- `thiserror` — typed errors.

## Public API

```rust
pub struct Config {
    pub config_path: PathBuf,
    pub notes_dir: PathBuf,
    pub editor: Option<String>,
    pub fetch_remote_images: bool,
    pub wikilinks: bool,
    pub link_opener: Option<String>,
    pub code_extensions: CodeExtensions,
    pub code_line_numbers: bool,
    pub respect_gitignore: bool,
    pub theme: Theme,
}

impl Config {
    pub fn load() -> Result<Config, ConfigError>;
    pub fn load_from(
        path: &Path,
        cwd: &Path,
        home: Option<&Path>,
        editor_env: Option<&str>,
    ) -> Result<Config, ConfigError>;
}

pub fn config_path() -> Result<PathBuf, ConfigError>;
pub fn exclude_extensions(path: &Path, extensions: &[String]) -> Result<(), ConfigError>;
```

pub enum ConfigError {
    NoConfigDir,
    CurrentDir(std::io::Error),
    Read { path: PathBuf, source: std::io::Error },
    CreateDir { path: PathBuf, source: std::io::Error },
    Write { path: PathBuf, source: std::io::Error },
    CreateExampleThemeDir { path: PathBuf, source: std::io::Error },
    WriteExampleTheme { path: PathBuf, source: std::io::Error },
    Parse { path: PathBuf, source: toml::de::Error },
    NoHome,
    Theme(ThemeError),
}
```

- `Config.config_path` is the file the config was loaded from; `config_path()` returns the same path `load()` uses (dev-local path in debug builds, otherwise `XDG_CONFIG_HOME`/`HOME`-based), without reading the file.
- `exclude_extensions(path, extensions)` appends normalized extensions (trimmed, leading dots stripped, lowercased, deduplicated against existing entries case-insensitively) to `code_extensions_exclude` in the existing file at `path`, preserving comments, formatting, and unrelated keys via `toml_edit`. The file must already exist and parse as a valid config; a missing file (`ConfigError::Read`), invalid TOML or a non-array exclusion key (`ConfigError::Parse`), or a write failure (`ConfigError::Write`) leaves the file untouched. When every extension is already present the file is not rewritten.
- `Config.notes_dir` is always absolute.
- `Config.editor` is `None` when neither the config file nor `$EDITOR` sets an editor.
- `Config.fetch_remote_images` defaults to `true` when the key is absent.
- `Config.wikilinks` defaults to `true`; `Config.link_opener` is the trimmed command string or `None` when empty.
- `Config.respect_gitignore` defaults to `false`; new config files include `respect_gitignore = false` with a comment.
- `Config.code_extensions` is `CodeExtensions::markdown_only()` when the keys are absent or empty, otherwise the normalized allowlist minus the `code_extensions_exclude` denylist (`code_extensions = ["py", "rs"]` or `["*"]`). Loading never rewrites an existing config file; new config files include both keys as `[]` with comments. The only runtime rewrite is `exclude_extensions`, called by the binary for the in-app ignore action (`i`).
- `Config.code_line_numbers` defaults to `true` when absent and applies only to the standalone code viewer's gutter, never the Markdown reader. New config files include `code_line_numbers = true` with a comment.
- `Config.theme` is resolved at load time: `Theme::default()` unless `theme` names a valid theme file. An invalid name is `ThemeError::InvalidName`; a missing file, invalid TOML, or invalid color is reported with the theme file path.
- `load()` reads the process environment. In debug builds it selects the project-local `.naskah/naskah.toml` instead of the standard path; release builds use the standard path. `load_from()` takes the config path and resolution inputs explicitly, which keeps filesystem tests independent of global environment variables.
- `load_from()` also installs or refreshes `themes/example/theme.toml` relative to the config file. Failure to create that directory or write the template returns `CreateExampleThemeDir` or `WriteExampleTheme`.

## Example

```rust
let config = Config::load()?;
let entries = browser::list_filtered(
    &config.notes_dir,
    &config.notes_dir,
    &config.code_extensions,
    config.respect_gitignore,
)?;
let mut app = App::new(config.notes_dir, entries);
app.code_extensions = config.code_extensions;
app.respect_gitignore = config.respect_gitignore;
app.theme = config.theme;
```

```toml
# In naskah.toml; affects only the standalone code viewer.
code_line_numbers = true
```
