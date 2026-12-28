//! Semantic color theme for the TUI and the markdown reader.
//!
//! The built-in default is the Tokyo Night // WOPR - WarGames Edition palette.
//! A `theme.toml` may override any subset of the tokens under `[colors]`, the
//! optional `background` and `foreground` frame colors, the reader markdown
//! colors under `[reader]`, and code-block syntax colors under `[syntax]`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anstyle::{AnsiColor, Color as AnstyleColor, RgbColor, Style as AnstyleStyle};
use pulldown_cmark_mdcat::Theme as MdcatTheme;
use ratatui::style::{Color, Modifier, Style};
use serde::Deserialize;
use syntect::highlighting::{
    Color as SyntectColor, StyleModifier, Theme as SyntectTheme, ThemeItem, ThemeSettings,
};
use thiserror::Error;

/// Every color token used by the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    /// Cursor rail and interactive accents (Terminal Cyan / Markdown headings).
    pub accent: Color,
    /// Folder titles (Terminal Blue).
    pub folder: Color,
    /// Relative dates and muted metadata (Comments).
    pub date: Color,
    /// Group labels such as `FOLDERS` (Comments).
    pub section: Color,
    /// Header summary text, dimmed (Comments).
    pub summary: Color,
    /// Breadcrumb path, bright final segment (Editor Foreground).
    pub breadcrumb: Color,
    /// Breadcrumb parent directories, dimmed (Comments).
    pub breadcrumb_dim: Color,
    /// Operation status text (Terminal Green).
    pub status: Color,
    /// Error text (Terminal Red).
    pub error: Color,
    /// Empty-state text (Markdown Text).
    pub empty: Color,
    /// Empty-state key hints (Markdown links).
    pub empty_key: Color,
    /// Help bar and overlay descriptions (Markdown Text).
    pub help_text: Color,
    /// Help key hints (Terminal Cyan).
    pub help_key: Color,
    /// Help overlay border and title (Comments).
    pub help_border: Color,
    /// Cursor row background (Terminal Black navy tint, softer than grey).
    pub cursor_bg: Color,
    /// Cursor row foreground (Terminal White).
    pub cursor_fg: Color,
    /// Selected (but not cursor) row background (Editor Background night).
    pub multi_bg: Color,
    /// Folder titles on the cursor or a selected row (Terminal Cyan).
    pub selected_folder: Color,
    /// Selection and clipboard gutter markers (Terminal Green).
    pub marker: Color,
    /// Visual-mode and confirmation hints (Terminal Yellow).
    pub warning: Color,
    /// Dim prompt placeholder text (Comments).
    pub placeholder: Color,
    /// Whole-frame background; `None` keeps the terminal default.
    pub background: Option<Color>,
    /// Base text color; `None` keeps the terminal default.
    pub foreground: Option<Color>,
    /// Colors for the rendered markdown body.
    pub reader: ReaderTheme,
    /// Code-block syntax colors; `None` keeps mdcat's default highlighting.
    pub syntax: Option<SyntaxTheme>,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            accent: Color::Rgb(0x5a, 0xc8, 0xff),
            folder: Color::Rgb(0x3d, 0xa9, 0xff),
            date: Color::Rgb(0x3a, 0x4a, 0x6d),
            section: Color::Rgb(0x3a, 0x4a, 0x6d),
            summary: Color::Rgb(0x3a, 0x4a, 0x6d),
            breadcrumb: Color::Rgb(0xa8, 0xb6, 0xd4),
            breadcrumb_dim: Color::Rgb(0x3a, 0x4a, 0x6d),
            status: Color::Rgb(0x5c, 0xff, 0xc6),
            error: Color::Rgb(0xff, 0x5c, 0x6c),
            empty: Color::Rgb(0x8a, 0x9a, 0xbf),
            empty_key: Color::Rgb(0x5c, 0xff, 0xc6),
            help_text: Color::Rgb(0x8a, 0x9a, 0xbf),
            help_key: Color::Rgb(0x5a, 0xc8, 0xff),
            help_border: Color::Rgb(0x3a, 0x4a, 0x6d),
            cursor_bg: Color::Rgb(0x1e, 0x27, 0x42),
            cursor_fg: Color::Rgb(0xd6, 0xe2, 0xff),
            multi_bg: Color::Rgb(0x0a, 0x0f, 0x1e),
            selected_folder: Color::Rgb(0x5a, 0xc8, 0xff),
            marker: Color::Rgb(0x5c, 0xff, 0xc6),
            warning: Color::Rgb(0xff, 0xcc, 0x66),
            placeholder: Color::Rgb(0x3a, 0x4a, 0x6d),
            background: None,
            foreground: None,
            reader: ReaderTheme::default(),
            syntax: None,
        }
    }
}

/// Colors for the markdown body rendered by the reader.
///
/// The defaults reproduce mdcat's built-in dark theme. They are ANSI colors,
/// so the terminal palette controls them until a theme file overrides them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderTheme {
    /// HTML blocks.
    pub html_block: Color,
    /// Inline HTML.
    pub inline_html: Color,
    /// Inline code and code without syntax highlighting.
    pub code: Color,
    /// Links.
    pub link: Color,
    /// Image links.
    pub image_link: Color,
    /// Horizontal rules.
    pub rule: Color,
    /// Block-quote borders.
    pub quote_border: Color,
    /// H1 text.
    pub h1: Color,
    /// H1 background band.
    pub h1_background: Color,
    /// H2 text.
    pub h2: Color,
    /// H3 text.
    pub h3: Color,
    /// H4 text.
    pub h4: Color,
    /// H5 text.
    pub h5: Color,
    /// H6 text.
    pub h6: Color,
    /// Footnote references and definitions.
    pub footnote: Color,
    /// Math expressions.
    pub math: Color,
    /// Mermaid text fallback.
    pub mermaid: Color,
    /// `[!NOTE]` alerts.
    pub alert_note: Color,
    /// `[!TIP]` alerts.
    pub alert_tip: Color,
    /// `[!IMPORTANT]` alerts.
    pub alert_important: Color,
    /// `[!WARNING]` alerts.
    pub alert_warning: Color,
    /// `[!CAUTION]` alerts.
    pub alert_caution: Color,
}

impl Default for ReaderTheme {
    fn default() -> Self {
        Self {
            html_block: Color::Green,
            inline_html: Color::Green,
            code: Color::Yellow,
            link: Color::Blue,
            image_link: Color::Magenta,
            rule: Color::Green,
            quote_border: Color::Cyan,
            h1: Color::White,
            h1_background: Color::LightBlue,
            h2: Color::Blue,
            h3: Color::Cyan,
            h4: Color::Green,
            h5: Color::Yellow,
            h6: Color::Magenta,
            footnote: Color::Cyan,
            math: Color::Yellow,
            mermaid: Color::Yellow,
            alert_note: Color::LightBlue,
            alert_tip: Color::LightGreen,
            alert_important: Color::LightMagenta,
            alert_warning: Color::LightYellow,
            alert_caution: Color::LightRed,
        }
    }
}

/// Colors for syntax highlighting inside fenced code blocks.
///
/// The defaults are the Solarized palette mdcat already uses. Turning syntax
/// theming on means at least one `[syntax]` token is set in the theme file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxTheme {
    /// Unmatched code text.
    pub text: Color,
    /// Comments and documentation.
    pub comment: Color,
    /// Keywords and storage classes.
    pub keyword: Color,
    /// String literals.
    pub string: Color,
    /// Numeric literals.
    pub number: Color,
    /// Function and method names.
    pub function: Color,
    /// Type and class names.
    pub type_name: Color,
    /// Variables and parameters.
    pub variable: Color,
    /// Constants and escapes.
    pub constant: Color,
    /// Operators.
    pub operator: Color,
    /// Markup tag names.
    pub tag: Color,
    /// HTML and markup attribute names.
    pub attribute: Color,
}

impl Default for SyntaxTheme {
    fn default() -> Self {
        Self {
            text: Color::Rgb(0x83, 0x94, 0x96),
            comment: Color::Rgb(0x58, 0x6e, 0x75),
            keyword: Color::Rgb(0x85, 0x99, 0x00),
            string: Color::Rgb(0x2a, 0xa1, 0x98),
            number: Color::Rgb(0x6c, 0x71, 0xc4),
            function: Color::Rgb(0xb5, 0x89, 0x00),
            type_name: Color::Rgb(0x26, 0x8b, 0xd2),
            variable: Color::Rgb(0x26, 0x8b, 0xd2),
            constant: Color::Rgb(0xcb, 0x4b, 0x16),
            operator: Color::Rgb(0x65, 0x7b, 0x83),
            tag: Color::Rgb(0x26, 0x8b, 0xd2),
            attribute: Color::Rgb(0xb5, 0x89, 0x00),
        }
    }
}

/// The prebuilt mdcat theme pair the reader renderer consumes.
#[derive(Debug, Clone)]
pub struct ReaderRenderTheme {
    /// Markdown structure colors.
    pub mdcat: MdcatTheme,
    /// Code-block syntax colors; `None` keeps mdcat's default highlighter.
    pub syntax: Option<SyntectTheme>,
    /// Ratatui style for link labels and footer reference rows.
    pub link_style: Style,
}

impl Theme {
    /// Style for the whole frame: only the optional frame colors are set.
    pub fn base(&self) -> Style {
        let mut style = Style::default();
        if let Some(foreground) = self.foreground {
            style = style.fg(foreground);
        }
        if let Some(background) = self.background {
            style = style.bg(background);
        }
        style
    }

    pub fn brand(&self) -> Style {
        Style::default()
            .fg(self.accent)
            .add_modifier(Modifier::BOLD)
    }

    pub fn breadcrumb(&self) -> Style {
        Style::default().fg(self.breadcrumb)
    }

    pub fn breadcrumb_dim(&self) -> Style {
        Style::default().fg(self.breadcrumb_dim)
    }

    pub fn summary(&self) -> Style {
        Style::default().fg(self.summary)
    }

    pub fn section(&self) -> Style {
        Style::default()
            .fg(self.section)
            .add_modifier(Modifier::BOLD)
    }

    pub fn rail(&self) -> Style {
        Style::default()
            .fg(self.accent)
            .add_modifier(Modifier::BOLD)
    }

    pub fn marker(&self) -> Style {
        Style::default()
            .fg(self.marker)
            .add_modifier(Modifier::BOLD)
    }

    pub fn multi_row(&self) -> Style {
        Style::default()
            .bg(self.multi_bg)
            .add_modifier(Modifier::BOLD)
    }

    pub fn warning(&self) -> Style {
        Style::default()
            .fg(self.warning)
            .add_modifier(Modifier::BOLD)
    }

    pub fn placeholder(&self) -> Style {
        Style::default().fg(self.placeholder)
    }

    pub fn prompt_cursor(&self) -> Style {
        Style::default().add_modifier(Modifier::REVERSED)
    }

    pub fn cursor_row(&self) -> Style {
        Style::default()
            .fg(self.cursor_fg)
            .bg(self.cursor_bg)
            .add_modifier(Modifier::BOLD)
    }

    pub fn selected_folder(&self) -> Style {
        Style::default().fg(self.selected_folder)
    }

    pub fn date(&self) -> Style {
        Style::default().fg(self.date)
    }

    pub fn status(&self) -> Style {
        Style::default().fg(self.status)
    }

    pub fn error(&self) -> Style {
        Style::default().fg(self.error)
    }

    pub fn empty(&self) -> Style {
        Style::default().fg(self.empty)
    }

    pub fn empty_key(&self) -> Style {
        Style::default()
            .fg(self.empty_key)
            .add_modifier(Modifier::BOLD)
    }

    pub fn help_text(&self) -> Style {
        Style::default().fg(self.help_text)
    }

    pub fn help_key(&self) -> Style {
        Style::default().fg(self.help_key)
    }

    pub fn help_border(&self) -> Style {
        Style::default().fg(self.help_border)
    }

    pub fn help_title(&self) -> Style {
        Style::default()
            .fg(self.help_key)
            .add_modifier(Modifier::BOLD)
    }

    /// Load the theme named `name` from `<config_dir>/themes/<name>/theme.toml`.
    ///
    /// An empty name or `"default"` selects the built-in theme without reading
    /// a file. A name containing a path separator or `.`/`..` is rejected.
    pub fn load(config_dir: &Path, name: &str) -> Result<Self, ThemeError> {
        let name = name.trim();
        if name.is_empty() || name == "default" {
            return Ok(Self::default());
        }
        if name == "." || name == ".." || name.contains('/') || name.contains('\\') {
            return Err(ThemeError::InvalidName {
                name: name.to_owned(),
            });
        }

        load_file(&config_dir.join("themes").join(name).join("theme.toml"))
    }
}

impl Theme {
    /// Build the mdcat markdown theme and optional syntax theme for the reader.
    ///
    /// With the built-in reader and syntax defaults this produces
    /// [`pulldown_cmark_mdcat::Theme::dark`] and no syntax theme, so the
    /// default reader rendering is unchanged.
    pub fn reader_render_theme(&self) -> ReaderRenderTheme {
        let reader = &self.reader;
        let mut mdcat = MdcatTheme::dark();
        mdcat.is_dark = self.background.is_none_or(is_dark_background);
        mdcat.html_block_style = reader_fg(reader.html_block);
        mdcat.inline_html_style = reader_fg(reader.inline_html);
        mdcat.code_style = reader_fg(reader.code);
        mdcat.link_style = reader_fg(reader.link);
        mdcat.image_link_style = reader_fg(reader.image_link);
        mdcat.rule_color = anstyle_color(reader.rule);
        mdcat.quote_border_style = reader_fg(reader.quote_border);
        mdcat.h2_style = reader_fg_bold(reader.h2);
        mdcat.h3_style = reader_fg_bold(reader.h3);
        mdcat.h4_style = reader_fg_bold(reader.h4);
        mdcat.h5_style = reader_fg_bold(reader.h5);
        mdcat.h6_style = reader_fg_bold(reader.h6);
        mdcat.footnote_style = reader_fg(reader.footnote);
        mdcat.math_style = reader_fg(reader.math);
        mdcat.mermaid_style = reader_fg(reader.mermaid);
        mdcat.alert_note_style = reader_fg_bold(reader.alert_note);
        mdcat.alert_tip_style = reader_fg_bold(reader.alert_tip);
        mdcat.alert_important_style = reader_fg_bold(reader.alert_important);
        mdcat.alert_warning_style = reader_fg_bold(reader.alert_warning);
        mdcat.alert_caution_style = reader_fg_bold(reader.alert_caution);
        let h1 = AnstyleStyle::new()
            .fg_color(Some(anstyle_color(reader.h1)))
            .bg_color(Some(anstyle_color(reader.h1_background)))
            .bold();
        mdcat = mdcat.with_h1(h1);

        ReaderRenderTheme {
            mdcat,
            syntax: self.syntax.as_ref().map(syntect_theme),
            link_style: Style::default().fg(reader.link),
        }
    }

    /// Syntect theme for the code viewer.
    ///
    /// Uses the `[syntax]` table when the theme sets one; without it the
    /// built-in [`SyntaxTheme::default`] palette applies, matching what the
    /// reader shows for code blocks.
    pub fn code_syntax_theme(&self) -> SyntectTheme {
        self.reader_render_theme()
            .syntax
            .unwrap_or_else(|| syntect_theme(&SyntaxTheme::default()))
    }
}

fn anstyle_color(color: Color) -> AnstyleColor {
    match color {
        Color::Reset => AnsiColor::White.into(),
        Color::Black => AnsiColor::Black.into(),
        Color::Red => AnsiColor::Red.into(),
        Color::Green => AnsiColor::Green.into(),
        Color::Yellow => AnsiColor::Yellow.into(),
        Color::Blue => AnsiColor::Blue.into(),
        Color::Magenta => AnsiColor::Magenta.into(),
        Color::Cyan => AnsiColor::Cyan.into(),
        Color::Gray => AnsiColor::White.into(),
        Color::DarkGray => AnsiColor::BrightBlack.into(),
        Color::LightRed => AnsiColor::BrightRed.into(),
        Color::LightGreen => AnsiColor::BrightGreen.into(),
        Color::LightYellow => AnsiColor::BrightYellow.into(),
        Color::LightBlue => AnsiColor::BrightBlue.into(),
        Color::LightMagenta => AnsiColor::BrightMagenta.into(),
        Color::LightCyan => AnsiColor::BrightCyan.into(),
        Color::White => AnsiColor::BrightWhite.into(),
        Color::Rgb(red, green, blue) => RgbColor(red, green, blue).into(),
        Color::Indexed(index) => anstyle::Ansi256Color(index).into(),
    }
}

fn reader_fg(color: Color) -> AnstyleStyle {
    AnstyleStyle::new().fg_color(Some(anstyle_color(color)))
}

fn reader_fg_bold(color: Color) -> AnstyleStyle {
    reader_fg(color).bold()
}

fn is_dark_background(color: Color) -> bool {
    match color {
        Color::Rgb(red, green, blue) => {
            f32::from(red) * 0.2126 + f32::from(green) * 0.7152 + f32::from(blue) * 0.0722 < 128.0
        }
        _ => true,
    }
}

fn syntect_theme(syntax: &SyntaxTheme) -> SyntectTheme {
    let rules = [
        ("comment, meta.documentation", syntax.comment),
        ("string, string.regexp", syntax.string),
        ("constant.numeric", syntax.number),
        (
            "constant, constant.language, constant.character, constant.other, support.constant, meta.preprocessor",
            syntax.constant,
        ),
        ("keyword.operator", syntax.operator),
        ("keyword, storage, storage.modifier", syntax.keyword),
        (
            "entity.name.function, support.function, variable.function",
            syntax.function,
        ),
        (
            "entity.name.type, entity.name.class, entity.other.inherited-class, support.type, support.class, storage.type",
            syntax.type_name,
        ),
        (
            "variable, variable.parameter, variable.language",
            syntax.variable,
        ),
        ("entity.name.tag", syntax.tag),
        ("entity.other.attribute-name", syntax.attribute),
    ];
    let scopes = rules
        .into_iter()
        .filter_map(|(scope, color)| {
            let foreground = syntect_color(color)?;
            Some(ThemeItem {
                scope: scope.parse().expect("static syntax scope selector"),
                style: StyleModifier {
                    foreground: Some(foreground),
                    background: None,
                    font_style: None,
                },
            })
        })
        .collect();
    SyntectTheme {
        name: Some("Naskah".to_owned()),
        author: None,
        settings: ThemeSettings {
            foreground: syntect_color(syntax.text),
            ..ThemeSettings::default()
        },
        scopes,
    }
}

fn syntect_color(color: Color) -> Option<SyntectColor> {
    match color {
        Color::Rgb(red, green, blue) => Some(SyntectColor {
            r: red,
            g: green,
            b: blue,
            a: 0xff,
        }),
        _ => None,
    }
}

/// Raw `[colors]` table; every token is optional and unknown keys are ignored.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ThemeFile {
    colors: ColorsFile,
    reader: ReaderFile,
    syntax: Option<SyntaxFile>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ColorsFile {
    accent: Option<String>,
    folder: Option<String>,
    date: Option<String>,
    section: Option<String>,
    summary: Option<String>,
    breadcrumb: Option<String>,
    breadcrumb_dim: Option<String>,
    status: Option<String>,
    error: Option<String>,
    empty: Option<String>,
    empty_key: Option<String>,
    help_text: Option<String>,
    help_key: Option<String>,
    help_border: Option<String>,
    cursor_bg: Option<String>,
    cursor_fg: Option<String>,
    multi_bg: Option<String>,
    selected_folder: Option<String>,
    marker: Option<String>,
    warning: Option<String>,
    placeholder: Option<String>,
    background: Option<String>,
    foreground: Option<String>,
}

/// Raw `[reader]` table; every token is optional and unknown keys are ignored.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ReaderFile {
    html_block: Option<String>,
    inline_html: Option<String>,
    code: Option<String>,
    link: Option<String>,
    image_link: Option<String>,
    rule: Option<String>,
    quote_border: Option<String>,
    h1: Option<String>,
    h1_background: Option<String>,
    h2: Option<String>,
    h3: Option<String>,
    h4: Option<String>,
    h5: Option<String>,
    h6: Option<String>,
    footnote: Option<String>,
    math: Option<String>,
    mermaid: Option<String>,
    alert_note: Option<String>,
    alert_tip: Option<String>,
    alert_important: Option<String>,
    alert_warning: Option<String>,
    alert_caution: Option<String>,
}

/// Raw `[syntax]` table; its presence turns on custom syntax highlighting.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SyntaxFile {
    text: Option<String>,
    comment: Option<String>,
    keyword: Option<String>,
    string: Option<String>,
    number: Option<String>,
    function: Option<String>,
    #[serde(rename = "type")]
    type_name: Option<String>,
    variable: Option<String>,
    constant: Option<String>,
    operator: Option<String>,
    tag: Option<String>,
    attribute: Option<String>,
}

fn load_file(path: &Path) -> Result<Theme, ThemeError> {
    let contents = fs::read_to_string(path).map_err(|source| ThemeError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let file: ThemeFile = toml::from_str(&contents).map_err(|source| ThemeError::Parse {
        path: path.to_path_buf(),
        source,
    })?;
    theme_from_file(path, file)
}

fn theme_from_file(path: &Path, file: ThemeFile) -> Result<Theme, ThemeError> {
    let colors = file.colors;
    let default = Theme::default();
    let reader = reader_from_file(path, file.reader)?;
    let syntax = file
        .syntax
        .map(|syntax| syntax_from_file(path, syntax))
        .transpose()?;
    Ok(Theme {
        accent: color(path, "accent", colors.accent, default.accent)?,
        folder: color(path, "folder", colors.folder, default.folder)?,
        date: color(path, "date", colors.date, default.date)?,
        section: color(path, "section", colors.section, default.section)?,
        summary: color(path, "summary", colors.summary, default.summary)?,
        breadcrumb: color(path, "breadcrumb", colors.breadcrumb, default.breadcrumb)?,
        breadcrumb_dim: color(
            path,
            "breadcrumb_dim",
            colors.breadcrumb_dim,
            default.breadcrumb_dim,
        )?,
        status: color(path, "status", colors.status, default.status)?,
        error: color(path, "error", colors.error, default.error)?,
        empty: color(path, "empty", colors.empty, default.empty)?,
        empty_key: color(path, "empty_key", colors.empty_key, default.empty_key)?,
        help_text: color(path, "help_text", colors.help_text, default.help_text)?,
        help_key: color(path, "help_key", colors.help_key, default.help_key)?,
        help_border: color(path, "help_border", colors.help_border, default.help_border)?,
        cursor_bg: color(path, "cursor_bg", colors.cursor_bg, default.cursor_bg)?,
        cursor_fg: color(path, "cursor_fg", colors.cursor_fg, default.cursor_fg)?,
        multi_bg: color(path, "multi_bg", colors.multi_bg, default.multi_bg)?,
        selected_folder: color(
            path,
            "selected_folder",
            colors.selected_folder,
            default.selected_folder,
        )?,
        marker: color(path, "marker", colors.marker, default.marker)?,
        warning: color(path, "warning", colors.warning, default.warning)?,
        placeholder: color(path, "placeholder", colors.placeholder, default.placeholder)?,
        background: optional_color(path, "background", colors.background)?,
        foreground: optional_color(path, "foreground", colors.foreground)?,
        reader,
        syntax,
    })
}

fn reader_from_file(path: &Path, reader: ReaderFile) -> Result<ReaderTheme, ThemeError> {
    let default = ReaderTheme::default();
    Ok(ReaderTheme {
        html_block: color(
            path,
            "reader.html_block",
            reader.html_block,
            default.html_block,
        )?,
        inline_html: color(
            path,
            "reader.inline_html",
            reader.inline_html,
            default.inline_html,
        )?,
        code: color(path, "reader.code", reader.code, default.code)?,
        link: color(path, "reader.link", reader.link, default.link)?,
        image_link: color(
            path,
            "reader.image_link",
            reader.image_link,
            default.image_link,
        )?,
        rule: color(path, "reader.rule", reader.rule, default.rule)?,
        quote_border: color(
            path,
            "reader.quote_border",
            reader.quote_border,
            default.quote_border,
        )?,
        h1: color(path, "reader.h1", reader.h1, default.h1)?,
        h1_background: color(
            path,
            "reader.h1_background",
            reader.h1_background,
            default.h1_background,
        )?,
        h2: color(path, "reader.h2", reader.h2, default.h2)?,
        h3: color(path, "reader.h3", reader.h3, default.h3)?,
        h4: color(path, "reader.h4", reader.h4, default.h4)?,
        h5: color(path, "reader.h5", reader.h5, default.h5)?,
        h6: color(path, "reader.h6", reader.h6, default.h6)?,
        footnote: color(path, "reader.footnote", reader.footnote, default.footnote)?,
        math: color(path, "reader.math", reader.math, default.math)?,
        mermaid: color(path, "reader.mermaid", reader.mermaid, default.mermaid)?,
        alert_note: color(
            path,
            "reader.alert_note",
            reader.alert_note,
            default.alert_note,
        )?,
        alert_tip: color(
            path,
            "reader.alert_tip",
            reader.alert_tip,
            default.alert_tip,
        )?,
        alert_important: color(
            path,
            "reader.alert_important",
            reader.alert_important,
            default.alert_important,
        )?,
        alert_warning: color(
            path,
            "reader.alert_warning",
            reader.alert_warning,
            default.alert_warning,
        )?,
        alert_caution: color(
            path,
            "reader.alert_caution",
            reader.alert_caution,
            default.alert_caution,
        )?,
    })
}

fn syntax_from_file(path: &Path, syntax: SyntaxFile) -> Result<SyntaxTheme, ThemeError> {
    let default = SyntaxTheme::default();
    Ok(SyntaxTheme {
        text: color(path, "syntax.text", syntax.text, default.text)?,
        comment: color(path, "syntax.comment", syntax.comment, default.comment)?,
        keyword: color(path, "syntax.keyword", syntax.keyword, default.keyword)?,
        string: color(path, "syntax.string", syntax.string, default.string)?,
        number: color(path, "syntax.number", syntax.number, default.number)?,
        function: color(path, "syntax.function", syntax.function, default.function)?,
        type_name: color(path, "syntax.type", syntax.type_name, default.type_name)?,
        variable: color(path, "syntax.variable", syntax.variable, default.variable)?,
        constant: color(path, "syntax.constant", syntax.constant, default.constant)?,
        operator: color(path, "syntax.operator", syntax.operator, default.operator)?,
        tag: color(path, "syntax.tag", syntax.tag, default.tag)?,
        attribute: color(
            path,
            "syntax.attribute",
            syntax.attribute,
            default.attribute,
        )?,
    })
}

fn color(
    path: &Path,
    token: &'static str,
    value: Option<String>,
    fallback: Color,
) -> Result<Color, ThemeError> {
    match value {
        Some(value) => parse_color(path, token, &value),
        None => Ok(fallback),
    }
}

fn optional_color(
    path: &Path,
    token: &'static str,
    value: Option<String>,
) -> Result<Option<Color>, ThemeError> {
    value
        .map(|value| parse_color(path, token, &value))
        .transpose()
}

fn parse_color(path: &Path, token: &'static str, value: &str) -> Result<Color, ThemeError> {
    parse_hex(value).ok_or_else(|| ThemeError::InvalidColor {
        path: path.to_path_buf(),
        token,
        value: value.to_owned(),
    })
}

/// Parse a `#rrggbb` string into an RGB color.
fn parse_hex(value: &str) -> Option<Color> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let red = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let green = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let blue = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Color::Rgb(red, green, blue))
}

/// Errors from loading a theme file.
#[derive(Debug, Error)]
pub enum ThemeError {
    #[error("invalid theme name `{name}`: theme names must be a single directory name")]
    InvalidName { name: String },

    #[error("could not read theme file {}: {source}", .path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("could not parse theme file {}: {source}", .path.display())]
    Parse {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },

    #[error(
        "invalid color `{value}` for `{token}` in theme file {}: expected #rrggbb",
        .path.display()
    )]
    InvalidColor {
        path: PathBuf,
        token: &'static str,
        value: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_theme(root: &Path, name: &str, contents: &str) -> PathBuf {
        let dir = root.join("themes").join(name);
        fs::create_dir_all(&dir).expect("create theme directory");
        let path = dir.join("theme.toml");
        fs::write(&path, contents).expect("write theme");
        path
    }

    #[test]
    fn default_palette_matches_the_builtin_tokens() {
        let theme = Theme::default();

        assert_eq!(theme.accent, Color::Rgb(0x5a, 0xc8, 0xff));
        assert_eq!(theme.folder, Color::Rgb(0x3d, 0xa9, 0xff));
        assert_eq!(theme.date, Color::Rgb(0x3a, 0x4a, 0x6d));
        assert_eq!(theme.section, Color::Rgb(0x3a, 0x4a, 0x6d));
        assert_eq!(theme.summary, Color::Rgb(0x3a, 0x4a, 0x6d));
        assert_eq!(theme.breadcrumb, Color::Rgb(0xa8, 0xb6, 0xd4));
        assert_eq!(theme.breadcrumb_dim, Color::Rgb(0x3a, 0x4a, 0x6d));
        assert_eq!(theme.status, Color::Rgb(0x5c, 0xff, 0xc6));
        assert_eq!(theme.error, Color::Rgb(0xff, 0x5c, 0x6c));
        assert_eq!(theme.empty, Color::Rgb(0x8a, 0x9a, 0xbf));
        assert_eq!(theme.empty_key, Color::Rgb(0x5c, 0xff, 0xc6));
        assert_eq!(theme.help_text, Color::Rgb(0x8a, 0x9a, 0xbf));
        assert_eq!(theme.help_key, Color::Rgb(0x5a, 0xc8, 0xff));
        assert_eq!(theme.help_border, Color::Rgb(0x3a, 0x4a, 0x6d));
        assert_eq!(theme.cursor_bg, Color::Rgb(0x1e, 0x27, 0x42));
        assert_eq!(theme.cursor_fg, Color::Rgb(0xd6, 0xe2, 0xff));
        assert_eq!(theme.multi_bg, Color::Rgb(0x0a, 0x0f, 0x1e));
        assert_eq!(theme.selected_folder, Color::Rgb(0x5a, 0xc8, 0xff));
        assert_eq!(theme.marker, Color::Rgb(0x5c, 0xff, 0xc6));
        assert_eq!(theme.warning, Color::Rgb(0xff, 0xcc, 0x66));
        assert_eq!(theme.placeholder, Color::Rgb(0x3a, 0x4a, 0x6d));
        assert_eq!(theme.background, None);
        assert_eq!(theme.foreground, None);
        assert_eq!(theme.base(), Style::default());
    }

    #[test]
    fn the_example_theme_template_parses_to_the_builtin_defaults() {
        let temp = tempfile::tempdir().expect("temp dir");
        write_theme(
            temp.path(),
            "example",
            include_str!("../../themes/example/theme.toml"),
        );

        let theme = Theme::load(temp.path(), "example").expect("load example theme");

        assert_eq!(theme, Theme::default());
    }

    #[test]
    fn a_theme_file_overrides_colors_and_missing_tokens_fall_back() {
        let temp = tempfile::tempdir().expect("temp dir");
        write_theme(
            temp.path(),
            "ocean",
            "[colors]\naccent = \"#112233\"\nfolder = \"#445566\"\nunknown = \"ignored\"\n",
        );

        let theme = Theme::load(temp.path(), "ocean").expect("load theme");

        assert_eq!(theme.accent, Color::Rgb(0x11, 0x22, 0x33));
        assert_eq!(theme.folder, Color::Rgb(0x44, 0x55, 0x66));
        assert_eq!(theme.date, Theme::default().date);
        assert_eq!(theme.background, None);
        assert_eq!(theme.brand().fg, Some(Color::Rgb(0x11, 0x22, 0x33)));
    }

    #[test]
    fn empty_and_default_names_use_the_builtin_theme_without_a_file() {
        let temp = tempfile::tempdir().expect("temp dir");

        assert_eq!(
            Theme::load(temp.path(), "").expect("empty name"),
            Theme::default()
        );
        assert_eq!(
            Theme::load(temp.path(), "default").expect("default name"),
            Theme::default()
        );
    }

    #[test]
    fn background_and_foreground_are_optional_frame_colors() {
        let temp = tempfile::tempdir().expect("temp dir");
        write_theme(
            temp.path(),
            "frame",
            "[colors]\nbackground = \"#102030\"\nforeground = \"#a0b0c0\"\n",
        );

        let theme = Theme::load(temp.path(), "frame").expect("load theme");

        assert_eq!(theme.background, Some(Color::Rgb(0x10, 0x20, 0x30)));
        assert_eq!(theme.foreground, Some(Color::Rgb(0xa0, 0xb0, 0xc0)));
        assert_eq!(theme.base().bg, Some(Color::Rgb(0x10, 0x20, 0x30)));
        assert_eq!(theme.base().fg, Some(Color::Rgb(0xa0, 0xb0, 0xc0)));
    }

    #[test]
    fn a_missing_theme_file_reports_its_path() {
        let temp = tempfile::tempdir().expect("temp dir");
        let expected = temp
            .path()
            .join("themes")
            .join("missing")
            .join("theme.toml");

        let error = Theme::load(temp.path(), "missing").expect_err("missing theme");

        assert!(matches!(error, ThemeError::Read { .. }));
        assert!(error.to_string().contains(&expected.display().to_string()));
    }

    #[test]
    fn invalid_toml_reports_the_theme_file() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = write_theme(temp.path(), "broken", "colors = [\n");

        let error = Theme::load(temp.path(), "broken").expect_err("invalid TOML");

        assert!(matches!(error, ThemeError::Parse { .. }));
        assert!(error.to_string().contains(&path.display().to_string()));
    }

    #[test]
    fn an_invalid_color_reports_the_token_and_file() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = write_theme(temp.path(), "bad-color", "[colors]\naccent = \"blue\"\n");

        let error = Theme::load(temp.path(), "bad-color").expect_err("invalid color");

        assert!(matches!(
            error,
            ThemeError::InvalidColor {
                token: "accent",
                ..
            }
        ));
        let message = error.to_string();
        assert!(message.contains("blue"));
        assert!(message.contains(&path.display().to_string()));
    }

    #[test]
    fn theme_names_cannot_escape_the_themes_directory() {
        let temp = tempfile::tempdir().expect("temp dir");

        for name in ["../escape", "nested/theme", ".", "..", "back\\slash"] {
            let error = Theme::load(temp.path(), name).expect_err(name);
            assert!(matches!(error, ThemeError::InvalidName { .. }), "{name}");
        }
    }

    #[test]
    fn default_reader_theme_matches_mdcat_dark() {
        let render = Theme::default().reader_render_theme();

        assert_eq!(render.mdcat, MdcatTheme::dark());
        assert!(render.syntax.is_none());
    }

    #[test]
    fn reader_and_syntax_tokens_are_loaded() {
        let temp = tempfile::tempdir().expect("temp dir");
        write_theme(
            temp.path(),
            "reader",
            "[reader]\nlink = \"#112233\"\nh1_background = \"#445566\"\n\
             [syntax]\nkeyword = \"#778899\"\ntype = \"#aabbcc\"\n",
        );

        let theme = Theme::load(temp.path(), "reader").expect("load theme");

        assert_eq!(theme.reader.link, Color::Rgb(0x11, 0x22, 0x33));
        assert_eq!(theme.reader.h1_background, Color::Rgb(0x44, 0x55, 0x66));
        assert_eq!(theme.reader.code, ReaderTheme::default().code);
        let syntax = theme.syntax.as_ref().expect("syntax theme");
        assert_eq!(syntax.keyword, Color::Rgb(0x77, 0x88, 0x99));
        assert_eq!(syntax.type_name, Color::Rgb(0xaa, 0xbb, 0xcc));
        assert_eq!(syntax.string, SyntaxTheme::default().string);

        let render = theme.reader_render_theme();
        assert_eq!(
            render.mdcat.link_style.get_fg_color(),
            Some(anstyle::RgbColor(0x11, 0x22, 0x33).into())
        );
        assert_eq!(
            render.mdcat.h1_prefix_style.get_bg_color(),
            Some(anstyle::RgbColor(0x44, 0x55, 0x66).into())
        );
        let syntax = render.syntax.expect("syntect theme");
        assert_eq!(
            syntax.settings.foreground,
            Some(SyntectColor {
                r: 0x83,
                g: 0x94,
                b: 0x96,
                a: 0xff
            })
        );
    }

    #[test]
    fn an_invalid_reader_color_reports_the_token() {
        let temp = tempfile::tempdir().expect("temp dir");
        write_theme(temp.path(), "bad-reader", "[reader]\nlink = \"blue\"\n");

        let error = Theme::load(temp.path(), "bad-reader").expect_err("invalid color");

        assert!(matches!(
            error,
            ThemeError::InvalidColor {
                token: "reader.link",
                ..
            }
        ));
    }

    #[test]
    fn an_invalid_syntax_color_reports_the_token() {
        let temp = tempfile::tempdir().expect("temp dir");
        write_theme(temp.path(), "bad-syntax", "[syntax]\nkeyword = \"nope\"\n");

        let error = Theme::load(temp.path(), "bad-syntax").expect_err("invalid color");

        assert!(matches!(
            error,
            ThemeError::InvalidColor {
                token: "syntax.keyword",
                ..
            }
        ));
    }
}
