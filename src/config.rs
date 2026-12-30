//! Load Naskah's configuration file, install the example theme template, and
//! resolve the notes directory, editor command, remote-image switch, link
//! settings, and color theme.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::Error as _;
use thiserror::Error;
use toml_edit::{Array, DocumentMut, Item, Value};

use crate::browser::CodeExtensions;
use crate::ui::theme::{Theme, ThemeError};

const EXAMPLE_THEME: &str = include_str!("../themes/example/theme.toml");

const DEFAULT_CONTENT: &str = "\
# Naskah configuration.

# Directory to browse. Empty uses the current working directory.
notes_dir = \"\"

# External editor command. Empty falls back to $EDITOR.
editor = \"\"

# Fetch images referenced by http/https URLs. Local images still render.
fetch_remote_images = true

# Treat [[wikilinks]] as followable links.
wikilinks = true

# Command used to open external links. Empty uses the platform default
# (open on macOS, xdg-open elsewhere).
link_opener = \"\"

# Theme name. Loads themes/<name>/theme.toml next to this file. Empty or
# \"default\" uses the built-in palette.
theme = \"\"

# Hide files and folders matched by .gitignore files under notes_dir.
respect_gitignore = false

# File extensions shown in the browser's FILES section. Empty lists markdown
# notes only. Leading dots are optional and extensions are case-insensitive;
# \"*\" shows every non-markdown file.
code_extensions = []

# Extensions hidden from FILES even when code_extensions allows them. The
# denylist takes precedence over the allowlist (including \"*\"); \"*\" here
# hides every code file. Same syntax as code_extensions. Markdown notes are
# never affected.
code_extensions_exclude = []

# Show line numbers in the standalone code viewer (not the Markdown reader).
code_line_numbers = true
";

/// Raw TOML values. Unknown keys are ignored.
#[derive(Debug, Deserialize)]
#[serde(default)]
struct RawConfig {
    notes_dir: String,
    editor: String,
    #[serde(default = "default_true")]
    fetch_remote_images: bool,
    #[serde(default = "default_true")]
    wikilinks: bool,
    link_opener: String,
    theme: String,
    respect_gitignore: bool,
    code_extensions: Vec<String>,
    code_extensions_exclude: Vec<String>,
    #[serde(default = "default_true")]
    code_line_numbers: bool,
}

impl Default for RawConfig {
    fn default() -> Self {
        Self {
            notes_dir: String::new(),
            editor: String::new(),
            fetch_remote_images: true,
            wikilinks: true,
            link_opener: String::new(),
            theme: String::new(),
            respect_gitignore: false,
            code_extensions: Vec::new(),
            code_extensions_exclude: Vec::new(),
            code_line_numbers: true,
        }
    }
}

fn default_true() -> bool {
    true
}

/// Resolved settings used by the rest of Naskah.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Path this configuration was loaded from.
    pub config_path: PathBuf,
    /// Absolute directory that holds the notes.
    pub notes_dir: PathBuf,
    /// Editor command from the config or `$EDITOR`; `None` when neither is set.
    pub editor: Option<String>,
    /// Whether images referenced by `http`/`https` URLs may be fetched.
    pub fetch_remote_images: bool,
    /// Whether `[[wikilinks]]` are indexed and followed as links.
    pub wikilinks: bool,
    /// Configured command for opening external links; `None` means the
    /// platform default (`open` on macOS, `xdg-open` elsewhere).
    pub link_opener: Option<String>,
    /// Active color theme, loaded once from `themes/<name>/theme.toml`.
    pub theme: Theme,
    /// Whether entries matched by `.gitignore` files are hidden.
    pub respect_gitignore: bool,
    /// Non-markdown file extensions shown in `FILES`, minus the
    /// `code_extensions_exclude` denylist (which takes precedence); an empty
    /// allowlist means markdown-only browsing.
    pub code_extensions: CodeExtensions,
    /// Whether the standalone code viewer shows line numbers; the Markdown
    /// reader is unaffected.
    pub code_line_numbers: bool,
}

/// Return the config path used by [`Config::load`].
///
/// Debug builds prefer the project-local config; release builds use
/// `XDG_CONFIG_HOME` or `HOME`.
pub fn config_path() -> Result<PathBuf, ConfigError> {
    let xdg_config_home = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty());

    match dev_config_path() {
        Some(path) => Ok(path),
        None => config_path_from(xdg_config_home.as_deref(), home.as_deref()),
    }
}

impl Config {
    /// Load the standard config file, creating it with defaults on first run.
    ///
    /// Debug builds prefer the project-local config at
    /// `<project>/.naskah/naskah.toml` (created on first run), so development
    /// never touches the real config under `~/.config`. Release builds always
    /// use the standard config path.
    pub fn load() -> Result<Self, ConfigError> {
        let path = config_path()?;
        let cwd = env::current_dir().map_err(ConfigError::CurrentDir)?;
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty());
        let editor_env = env::var("EDITOR").ok();

        Self::load_from(&path, &cwd, home.as_deref(), editor_env.as_deref())
    }

    /// Load from an explicit path and resolution inputs.
    ///
    /// This is the testable form of [`Config::load`]: `path` is the config
    /// file, `cwd` resolves relative and empty `notes_dir` values, `home`
    /// expands a leading `~`, and `editor_env` stands in for `$EDITOR`.
    pub fn load_from(
        path: &Path,
        cwd: &Path,
        home: Option<&Path>,
        editor_env: Option<&str>,
    ) -> Result<Self, ConfigError> {
        let RawConfig {
            notes_dir,
            editor,
            fetch_remote_images,
            wikilinks,
            link_opener,
            theme,
            respect_gitignore,
            code_extensions,
            code_extensions_exclude,
            code_line_numbers,
        } = read_or_create(path)?;

        let config_dir = path.parent().unwrap_or_else(|| Path::new("."));
        install_example_theme(config_dir)?;

        let editor = {
            let configured = editor.trim();
            let from_env = editor_env.unwrap_or_default().trim();
            if !configured.is_empty() {
                Some(configured.to_owned())
            } else if !from_env.is_empty() {
                Some(from_env.to_owned())
            } else {
                None
            }
        };
        let link_opener = {
            let configured = link_opener.trim();
            (!configured.is_empty()).then(|| configured.to_owned())
        };

        Ok(Self {
            config_path: path.to_path_buf(),
            notes_dir: resolve_notes_dir(notes_dir.trim(), cwd, home)?,
            editor,
            fetch_remote_images,
            wikilinks,
            link_opener,
            theme: Theme::load(config_dir, &theme)?,
            respect_gitignore,
            code_extensions: CodeExtensions::parse_with_exclusions(
                code_extensions,
                code_extensions_exclude,
            ),
            code_line_numbers,
        })
    }
}

/// Add extensions to `code_extensions_exclude`, preserving the existing TOML
/// formatting and comments. The config file must already exist and be valid.
///
/// New values are trimmed, stripped of leading dots, lowercased, and
/// deduplicated. Existing values are left untouched and compared using the
/// same normalization. If every value is already present, the file is not
/// rewritten.
pub fn exclude_extensions(path: &Path, extensions: &[String]) -> Result<(), ConfigError> {
    let contents = fs::read_to_string(path).map_err(|source| ConfigError::Read {
        path: path.to_path_buf(),
        source,
    })?;

    // Validate both TOML syntax and the typed config before editing. In
    // particular, this guarantees that an existing exclusion key is an array
    // of strings, so a non-array cannot be silently replaced.
    parse(path, &contents)?;
    let mut document = contents
        .parse::<DocumentMut>()
        .map_err(|error| ConfigError::Parse {
            path: path.to_path_buf(),
            source: toml::de::Error::custom(error.to_string()),
        })?;

    let extensions: BTreeSet<String> = extensions
        .iter()
        .filter_map(|extension| normalise_extension(extension))
        .collect();

    if let Some(item) = document.get_mut("code_extensions_exclude") {
        let array = item.as_array_mut().ok_or_else(|| ConfigError::Parse {
            path: path.to_path_buf(),
            source: toml::de::Error::custom("code_extensions_exclude must be an array"),
        })?;
        let existing: BTreeSet<String> = array
            .iter()
            .filter_map(Value::as_str)
            .filter_map(normalise_extension)
            .collect();
        let mut changed = false;
        for extension in extensions {
            if !existing.contains(&extension) {
                array.push(extension);
                changed = true;
            }
        }
        if !changed {
            return Ok(());
        }
    } else {
        let mut array = Array::new();
        for extension in extensions {
            array.push(extension);
        }
        document.insert("code_extensions_exclude", Item::Value(Value::Array(array)));
    }

    fs::write(path, document.to_string()).map_err(|source| ConfigError::Write {
        path: path.to_path_buf(),
        source,
    })
}

fn normalise_extension(value: &str) -> Option<String> {
    let value = value.trim().trim_start_matches('.').to_ascii_lowercase();
    (!value.is_empty()).then_some(value)
}

/// Errors from loading and resolving Naskah's configuration.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("could not determine the config directory; set HOME or XDG_CONFIG_HOME")]
    NoConfigDir,

    #[error("could not determine the current directory: {0}")]
    CurrentDir(#[source] io::Error),

    #[error("could not read the config file {}: {source}", .path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("could not create the config directory {}: {source}", .path.display())]
    CreateDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("could not write the config file {}: {source}", .path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error(
        "could not create the example theme directory {}: {source}",
        .path.display()
    )]
    CreateExampleThemeDir {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("could not write the example theme file {}: {source}", .path.display())]
    WriteExampleTheme {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("could not parse the config file {}: {source}", .path.display())]
    Parse {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },

    #[error("could not expand `~` because HOME is not set")]
    NoHome,

    #[error(transparent)]
    Theme(#[from] ThemeError),
}

/// Project-local config path used by debug builds.
///
/// Returns `None` in release builds so they never read or write it.
fn dev_config_path() -> Option<PathBuf> {
    cfg!(debug_assertions).then(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(".naskah")
            .join("naskah.toml")
    })
}

/// Build the standard config path from XDG and home values.
///
/// Relative `XDG_CONFIG_HOME` values are ignored, as the XDG spec requires an
/// absolute path.
fn config_path_from(
    xdg_config_home: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, ConfigError> {
    let base = xdg_config_home
        .filter(|path| path.is_absolute())
        .map(Path::to_path_buf)
        .or_else(|| home.map(|home| home.join(".config")))
        .ok_or(ConfigError::NoConfigDir)?;
    Ok(base.join("naskah").join("naskah.toml"))
}

fn read_or_create(path: &Path) -> Result<RawConfig, ConfigError> {
    match fs::read_to_string(path) {
        Ok(contents) => parse(path, &contents),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            create_default_file(path)?;
            parse(path, DEFAULT_CONTENT)
        }
        Err(source) => Err(ConfigError::Read {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn create_default_file(path: &Path) -> Result<(), ConfigError> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|source| ConfigError::CreateDir {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    fs::write(path, DEFAULT_CONTENT).map_err(|source| ConfigError::Write {
        path: path.to_path_buf(),
        source,
    })
}

/// Write the bundled theme template to `<config_dir>/themes/example/theme.toml`.
///
/// The example is reference material, so it is refreshed on every config load
/// to stay in step with the installed Naskah version. Any existing file at
/// that path is replaced.
fn install_example_theme(config_dir: &Path) -> Result<(), ConfigError> {
    let directory = config_dir.join("themes").join("example");
    fs::create_dir_all(&directory).map_err(|source| ConfigError::CreateExampleThemeDir {
        path: directory.clone(),
        source,
    })?;

    let path = directory.join("theme.toml");
    fs::write(&path, EXAMPLE_THEME)
        .map_err(|source| ConfigError::WriteExampleTheme { path, source })
}

fn parse(path: &Path, contents: &str) -> Result<RawConfig, ConfigError> {
    toml::from_str(contents).map_err(|source| ConfigError::Parse {
        path: path.to_path_buf(),
        source,
    })
}

fn resolve_notes_dir(value: &str, cwd: &Path, home: Option<&Path>) -> Result<PathBuf, ConfigError> {
    if value.is_empty() {
        return Ok(cwd.to_path_buf());
    }

    let path = expand_home(value, home)?;
    Ok(if path.is_absolute() {
        path
    } else {
        cwd.join(path)
    })
}

fn expand_home(value: &str, home: Option<&Path>) -> Result<PathBuf, ConfigError> {
    if value == "~" {
        return home.map(Path::to_path_buf).ok_or(ConfigError::NoHome);
    }

    if let Some(rest) = value.strip_prefix("~/") {
        return Ok(home.ok_or(ConfigError::NoHome)?.join(rest));
    }

    Ok(PathBuf::from(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xdg_config_home_takes_precedence() {
        let path = config_path_from(Some(Path::new("/xdg")), Some(Path::new("/home")))
            .expect("config path");

        assert_eq!(path, PathBuf::from("/xdg/naskah/naskah.toml"));
    }

    #[test]
    fn home_is_used_when_xdg_is_unset_or_relative() {
        let expected = PathBuf::from("/home/.config/naskah/naskah.toml");

        assert_eq!(
            config_path_from(None, Some(Path::new("/home"))).expect("config path"),
            expected
        );
        assert_eq!(
            config_path_from(Some(Path::new("relative")), Some(Path::new("/home")))
                .expect("config path"),
            expected
        );
    }

    #[test]
    fn dev_config_is_only_used_in_debug_builds() {
        let expected = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(".naskah")
            .join("naskah.toml");
        assert_eq!(
            dev_config_path(),
            cfg!(debug_assertions).then_some(expected)
        );
    }

    #[test]
    fn missing_config_directory_is_an_error() {
        assert!(matches!(
            config_path_from(None, None),
            Err(ConfigError::NoConfigDir)
        ));
    }

    #[test]
    fn installs_and_refreshes_the_example_theme() {
        let temp = tempfile::tempdir().expect("temp dir");
        let config_path = temp.path().join("naskah/naskah.toml");
        let cwd = temp.path().join("notes");
        let theme_path = temp.path().join("naskah/themes/example/theme.toml");

        Config::load_from(&config_path, &cwd, None, None).expect("first load");
        assert_eq!(
            fs::read_to_string(&theme_path).expect("read installed example theme"),
            include_str!("../themes/example/theme.toml")
        );

        fs::write(&theme_path, "stale example").expect("replace example theme");
        Config::load_from(&config_path, &cwd, None, None).expect("second load");
        assert_eq!(
            fs::read_to_string(&theme_path).expect("read refreshed example theme"),
            include_str!("../themes/example/theme.toml")
        );
    }

    #[test]
    fn omitted_code_line_numbers_defaults_to_true_without_rewriting() {
        let temp = tempfile::tempdir().expect("temp dir");
        let config_path = temp.path().join("naskah/naskah.toml");
        fs::create_dir_all(config_path.parent().expect("config parent"))
            .expect("create config dir");
        fs::write(&config_path, "# existing config\n").expect("write existing config");

        let config = Config::load_from(&config_path, temp.path(), None, None).expect("load config");
        assert!(config.code_line_numbers);
        assert_eq!(
            fs::read_to_string(&config_path).expect("read config"),
            "# existing config\n"
        );
    }

    #[test]
    fn code_line_numbers_parses_explicit_true_and_false() {
        let temp = tempfile::tempdir().expect("temp dir");
        let config_path = temp.path().join("naskah/naskah.toml");
        fs::create_dir_all(config_path.parent().expect("config parent"))
            .expect("create config dir");

        for (value, expected) in [("true", true), ("false", false)] {
            fs::write(&config_path, format!("code_line_numbers = {value}\n"))
                .expect("write config");
            let config =
                Config::load_from(&config_path, temp.path(), None, None).expect("load config");
            assert_eq!(config.code_line_numbers, expected);
        }
    }

    #[test]
    fn default_content_enables_code_line_numbers() {
        assert!(DEFAULT_CONTENT.contains("code_line_numbers = true"));
        let raw = parse(Path::new("naskah.toml"), DEFAULT_CONTENT).expect("parse default content");
        assert!(raw.code_line_numbers);
    }
}
