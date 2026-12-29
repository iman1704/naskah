use std::fs;
use std::path::Path;

use naskah::config::{Config, ConfigError, exclude_extensions};
use tempfile::tempdir;

fn write_config(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().expect("config parent")).expect("create config directory");
    fs::write(path, contents).expect("write config");
}

#[test]
fn creates_a_missing_config_with_defaults() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("config/naskah/naskah.toml");
    let cwd = temp.path().join("notes");

    let config = Config::load_from(&config_path, &cwd, None, None).expect("load config");

    assert_eq!(config.notes_dir, cwd);
    assert_eq!(config.editor, None);
    assert!(config.fetch_remote_images);
    assert!(config.wikilinks);
    assert_eq!(config.link_opener, None);
    assert!(!config.respect_gitignore);

    let contents = fs::read_to_string(&config_path).expect("read created config");
    assert!(contents.contains("notes_dir = \"\""));
    assert!(contents.contains("editor = \"\""));
    assert!(contents.contains("fetch_remote_images = true"));
    assert!(contents.contains("wikilinks = true"));
    assert!(contents.contains("link_opener = \"\""));
    assert!(contents.contains("theme = \"\""));
    assert!(contents.contains("respect_gitignore = false"));
}

#[test]
fn respects_gitignore_only_when_enabled() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    let cwd = temp.path().join("work");

    write_config(&config_path, "");
    let config = Config::load_from(&config_path, &cwd, None, None).expect("default config");
    assert!(!config.respect_gitignore);

    write_config(&config_path, "respect_gitignore = true\n");
    let config = Config::load_from(&config_path, &cwd, None, None).expect("enabled config");
    assert!(config.respect_gitignore);
}

#[test]
fn link_settings_have_defaults_and_accept_configured_values() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    let cwd = temp.path().join("work");

    write_config(&config_path, "");
    let config = Config::load_from(&config_path, &cwd, None, None).expect("load config");
    assert!(config.wikilinks);
    assert_eq!(config.link_opener, None);

    write_config(
        &config_path,
        "wikilinks = false\nlink_opener = \"  firefox --new-tab  \"\n",
    );
    let config = Config::load_from(&config_path, &cwd, None, None).expect("load config");
    assert!(!config.wikilinks);
    assert_eq!(config.link_opener.as_deref(), Some("firefox --new-tab"));
}

#[test]
fn remote_images_are_enabled_by_default_and_can_be_disabled() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    let cwd = temp.path().join("work");

    write_config(&config_path, "");
    let config = Config::load_from(&config_path, &cwd, None, None).expect("load config");
    assert!(config.fetch_remote_images);

    write_config(&config_path, "fetch_remote_images = false\n");
    let config = Config::load_from(&config_path, &cwd, None, None).expect("load config");
    assert!(!config.fetch_remote_images);
}

#[test]
fn resolves_empty_relative_and_home_notes_dirs() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    let cwd = temp.path().join("work");
    let home = temp.path().join("home");

    write_config(&config_path, "");
    assert_eq!(
        Config::load_from(&config_path, &cwd, Some(&home), None)
            .expect("load config")
            .notes_dir,
        cwd
    );

    write_config(&config_path, "notes_dir = \"notes\"\n");
    assert_eq!(
        Config::load_from(&config_path, &cwd, Some(&home), None)
            .expect("load config")
            .notes_dir,
        cwd.join("notes")
    );

    write_config(&config_path, "notes_dir = \"~/notes\"\n");
    assert_eq!(
        Config::load_from(&config_path, &cwd, Some(&home), None)
            .expect("load config")
            .notes_dir,
        home.join("notes")
    );
}

#[test]
fn ignores_unknown_keys_without_rewriting_the_file() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    let cwd = temp.path().join("work");
    let original = "notes_dir = \"notes\"\npager = \"less\"\nfuture = true\n";
    write_config(&config_path, original);

    let config = Config::load_from(&config_path, &cwd, None, None).expect("load config");

    assert_eq!(config.notes_dir, cwd.join("notes"));
    assert_eq!(
        fs::read_to_string(&config_path).expect("read config"),
        original
    );
}

#[test]
fn prefers_the_configured_editor_then_the_environment() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    let cwd = temp.path().join("work");

    write_config(&config_path, "editor = \"code --wait\"\n");
    let config = Config::load_from(&config_path, &cwd, None, Some("vim")).expect("load config");
    assert_eq!(config.editor.as_deref(), Some("code --wait"));

    write_config(&config_path, "");
    let config = Config::load_from(&config_path, &cwd, None, Some("vim")).expect("load config");
    assert_eq!(config.editor.as_deref(), Some("vim"));
}

#[test]
fn reports_invalid_toml() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    write_config(&config_path, "notes_dir = [\n");

    let error = Config::load_from(&config_path, temp.path(), None, None).expect_err("invalid TOML");

    assert!(matches!(error, ConfigError::Parse { .. }));
}

#[test]
fn reports_missing_home_for_tilde_paths() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    write_config(&config_path, "notes_dir = \"~/notes\"\n");

    let error = Config::load_from(&config_path, temp.path(), None, None).expect_err("missing HOME");

    assert!(matches!(error, ConfigError::NoHome));
}

#[test]
fn loads_a_theme_relative_to_the_config_file() {
    use naskah::ui::theme::Theme;
    use ratatui::style::Color;

    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah/naskah.toml");
    let theme_path = temp.path().join("naskah/themes/ocean/theme.toml");
    fs::create_dir_all(theme_path.parent().expect("theme parent")).expect("create theme dir");
    fs::write(&theme_path, "[colors]\naccent = \"#112233\"\n").expect("write theme");
    write_config(&config_path, "theme = \"ocean\"\n");

    let config = Config::load_from(&config_path, temp.path(), None, None).expect("load config");

    assert_eq!(config.theme.accent, Color::Rgb(0x11, 0x22, 0x33));
    assert_eq!(config.theme.date, Theme::default().date);
}

#[test]
fn an_empty_or_default_theme_uses_the_builtin_palette() {
    use naskah::ui::theme::Theme;

    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    let cwd = temp.path().join("work");

    for contents in ["", "theme = \"\"\n", "theme = \"default\"\n"] {
        write_config(&config_path, contents);
        let config = Config::load_from(&config_path, &cwd, None, None).expect("load config");
        assert_eq!(config.theme, Theme::default());
    }
}

#[test]
fn reports_theme_errors_as_config_errors() {
    use naskah::ui::theme::ThemeError;

    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    let cwd = temp.path().join("work");

    write_config(&config_path, "theme = \"missing\"\n");
    let error = Config::load_from(&config_path, &cwd, None, None).expect_err("missing theme");
    assert!(matches!(error, ConfigError::Theme(ThemeError::Read { .. })));
    assert!(error.to_string().contains("themes/missing/theme.toml"));

    write_config(&config_path, "theme = \"../escape\"\n");
    let error = Config::load_from(&config_path, &cwd, None, None).expect_err("bad theme name");
    assert!(matches!(
        error,
        ConfigError::Theme(ThemeError::InvalidName { .. })
    ));
}

#[test]
fn code_extensions_default_to_markdown_only_and_can_be_configured() {
    use naskah::browser::CodeExtensions;
    use std::ffi::OsStr;

    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    let cwd = temp.path().join("work");

    let config = Config::load_from(&config_path, &cwd, None, None).expect("first load");
    assert_eq!(config.code_extensions, CodeExtensions::markdown_only());
    assert!(config.code_extensions.is_markdown_only());
    let contents = fs::read_to_string(&config_path).expect("read config");
    assert!(contents.contains("code_extensions = []"));
    assert!(contents.contains("code_extensions_exclude = []"));

    write_config(
        &config_path,
        "code_extensions = [\"py\", \".RS\", \"toml\"]\n",
    );
    let config = Config::load_from(&config_path, &cwd, None, None).expect("load config");
    assert!(!config.code_extensions.is_markdown_only());
    assert!(config.code_extensions.allows(OsStr::new("main.py")));
    assert!(config.code_extensions.allows(OsStr::new("MAIN.PY")));
    assert!(config.code_extensions.allows(OsStr::new("lib.rs")));
    assert!(config.code_extensions.allows(OsStr::new("config.toml")));
    assert!(!config.code_extensions.allows(OsStr::new("notes.md")));
    assert!(!config.code_extensions.allows(OsStr::new("image.png")));

    write_config(&config_path, "code_extensions = [\"*\"]\n");
    let config = Config::load_from(&config_path, &cwd, None, None).expect("load config");
    assert!(config.code_extensions.allows(OsStr::new("image.png")));
    assert!(!config.code_extensions.allows(OsStr::new("notes.md")));

    // The denylist takes precedence over the allowlist, "*" included.
    write_config(
        &config_path,
        "code_extensions = [\"*\", \"py\"]\ncode_extensions_exclude = [\".PY\", \"png\"]\n",
    );
    let config = Config::load_from(&config_path, &cwd, None, None).expect("load config");
    assert!(!config.code_extensions.allows(OsStr::new("main.py")));
    assert!(!config.code_extensions.allows(OsStr::new("image.png")));
    assert!(config.code_extensions.allows(OsStr::new("lib.rs")));
    assert!(!config.code_extensions.allows(OsStr::new("notes.md")));
}

#[test]
fn exclude_extensions_preserves_comments_other_keys_and_existing_entries() {
    use std::ffi::OsStr;

    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    let cwd = temp.path().join("work");
    write_config(
        &config_path,
        "# keep me\ncode_extensions = [\"*\"]\n\n# hidden types\ncode_extensions_exclude = [\"png\"] # trailing\neditor = \"vim\" # editor comment\n",
    );

    exclude_extensions(&config_path, &["rs".to_owned()]).expect("exclude rs");

    let contents = fs::read_to_string(&config_path).expect("read config");
    assert!(contents.contains("# keep me"), "{contents}");
    assert!(contents.contains("# hidden types"), "{contents}");
    assert!(contents.contains("# trailing"), "{contents}");
    assert!(
        contents.contains("editor = \"vim\" # editor comment"),
        "{contents}"
    );
    assert!(contents.contains("\"png\""), "{contents}");
    assert!(contents.contains("\"rs\""), "{contents}");

    let config = Config::load_from(&config_path, &cwd, None, None).expect("reload config");
    assert_eq!(config.editor.as_deref(), Some("vim"));
    assert!(!config.code_extensions.allows(OsStr::new("main.rs")));
    assert!(!config.code_extensions.allows(OsStr::new("image.png")));
    assert!(config.code_extensions.allows(OsStr::new("main.py")));
}

#[test]
fn exclude_extensions_creates_the_key_when_missing() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    write_config(&config_path, "editor = \"vim\"\n# only editor\n");

    exclude_extensions(&config_path, &["rs".to_owned()]).expect("exclude rs");

    let contents = fs::read_to_string(&config_path).expect("read config");
    assert!(contents.contains("# only editor"), "{contents}");
    assert!(contents.contains("code_extensions_exclude"), "{contents}");
    assert!(contents.contains("\"rs\""), "{contents}");
}

#[test]
fn exclude_extensions_errors_without_creating_a_missing_file() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("missing/naskah.toml");

    let error = exclude_extensions(&config_path, &["rs".to_owned()]).expect_err("missing file");

    assert!(matches!(error, ConfigError::Read { .. }), "{error}");
    assert!(!config_path.exists());
}

#[test]
fn exclude_extensions_deduplicates_case_insensitively() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    write_config(&config_path, "code_extensions_exclude = []\n");

    exclude_extensions(
        &config_path,
        &["RS".to_owned(), ".rs".to_owned(), " rs ".to_owned()],
    )
    .expect("exclude rs");

    let contents = fs::read_to_string(&config_path).expect("read config");
    assert_eq!(
        contents.to_ascii_lowercase().matches("\"rs\"").count(),
        1,
        "{contents}"
    );

    // Idempotent: a second identical call adds nothing.
    exclude_extensions(&config_path, &["rs".to_owned()]).expect("exclude rs again");
    let after = fs::read_to_string(&config_path).expect("read config again");
    assert_eq!(
        after.to_ascii_lowercase().matches("\"rs\"").count(),
        1,
        "{after}"
    );
}

#[test]
fn exclude_extensions_rejects_invalid_toml_without_touching_the_file() {
    let temp = tempdir().expect("temp dir");
    let config_path = temp.path().join("naskah.toml");
    let original = "code_extensions_exclude = [\n";
    write_config(&config_path, original);

    let error = exclude_extensions(&config_path, &["rs".to_owned()]).expect_err("invalid TOML");

    assert!(matches!(error, ConfigError::Parse { .. }), "{error}");
    assert_eq!(
        fs::read_to_string(&config_path).expect("read config"),
        original
    );
}
