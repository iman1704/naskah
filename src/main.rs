//! Thin entrypoint: parse the CLI, load config, run the browser, and report
//! startup errors to stderr.

use std::io::{self, IsTerminal, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use clap::Parser;
use crossterm::event::{self, Event, KeyEventKind};
use naskah::app::{App, Effect, Msg};
use naskah::browser::CodeExtensions;
use naskah::error::Error;
use naskah::links::NoteIndex;
use naskah::reader::{self, ImageCapability, ImagePicker, ImageProtocol};
use naskah::search::Snapshot;
use naskah::watch::{FolderWatcher, WatchMessage};
use naskah::zellij_images;
use naskah::{browser, config, editor, history, svg, ui};

const POLL_TIMEOUT: Duration = Duration::from_millis(250);

/// Faster poll while reader images are loading, so completions from the image
/// worker reach the screen promptly.
const IMAGE_POLL_TIMEOUT: Duration = Duration::from_millis(25);

/// A TUI markdown note browser.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("naskah: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Error> {
    Cli::parse();
    ensure_terminal()?;

    let config = config::Config::load()?;
    let entries = browser::list_filtered(
        &config.notes_dir,
        &config.notes_dir,
        &config.code_extensions,
        config.respect_gitignore,
    )?;
    let wikilinks = config.wikilinks;
    let mut app = App::new(config.notes_dir, entries);
    app.set_wikilinks(wikilinks);
    app.code_extensions = config.code_extensions;
    app.code_line_numbers = config.code_line_numbers;
    app.config_path = Some(config.config_path.clone());
    app.respect_gitignore = config.respect_gitignore;
    app.start_search_index();
    app.theme = config.theme;
    app.images.set_fetch_remote(config.fetch_remote_images);
    let editor_command = config.editor;
    let link_opener = config.link_opener.unwrap_or_else(|| {
        if cfg!(target_os = "macos") {
            "open".to_owned()
        } else {
            "xdg-open".to_owned()
        }
    });

    // SVG text needs the system font database, which is slow to scan on the
    // first image. Warm it while the browser is already usable.
    let _ = std::thread::Builder::new()
        .name("naskah-svg-fonts".to_owned())
        .spawn(svg::warm_fonts);

    // Deferred past the first frame (see run_terminal): the watcher spawn
    // registers the vault recursively, which costs real syscall time on big
    // vaults but changes nothing the first paint shows.
    let mut watcher = None;

    let mut terminal = match ratatui::try_init() {
        Ok(terminal) => terminal,
        Err(error) => {
            ratatui::restore();
            return Err(error.into());
        }
    };
    // The stdio probe can block on terminals that never answer queries, so
    // it runs on its own thread with a short timeout and lands via channel.
    app.zellij_painter = in_zellij();
    let (probe_tx, probe_rx) = channel();
    let _ = std::thread::Builder::new()
        .name("naskah-image-probe".to_owned())
        .spawn(move || {
            let _ = probe_tx.send(reader::detect_image_picker_fast());
        });
    // Fire queued background loads (index, metadata, folder scans).
    let workers = BackgroundWorkers::spawn();
    for effect in app.take_pending_effects() {
        workers.start(effect);
    }
    let result = run_terminal(
        &mut terminal,
        &mut app,
        &mut watcher,
        editor_command.as_deref(),
        &link_opener,
        &workers,
        probe_rx,
    );
    ratatui::try_restore()?;
    result
}

/// Choose the reader image picker from a terminal probe.
///
/// The probe is authoritative outside Zellij: a Kitty result is used as-is,
/// and a probe that saw the Kitty capability but fell back (for example when
/// the terminal did not answer the cell-size query) is upgraded back to Kitty.
/// Inside Zellij the text fallback is always kept: Zellij's Kitty support does
/// not resolve the unicode placeholders `ratatui-image` displays through, so
/// any Kitty picker would leave blank gaps where images belong. Alt text and
/// unicode math stay readable instead.
fn select_image_picker(probed: Option<ImagePicker>, in_zellij: bool) -> Option<ImagePicker> {
    if in_zellij {
        return None;
    }
    if let Some(picker) = probed {
        if picker.protocol_type() == ImageProtocol::Kitty {
            return Some(picker);
        }
        if picker.capabilities().contains(&ImageCapability::Kitty) {
            let mut picker = picker;
            picker.set_protocol_type(ImageProtocol::Kitty);
            return Some(picker);
        }
    }
    None
}

/// Whether the app runs inside a Zellij multiplexer pane.
fn in_zellij() -> bool {
    std::env::var_os("ZELLIJ").is_some() || std::env::var_os("ZELLIJ_SESSION_NAME").is_some()
}

/// Naskah needs an interactive terminal for input and drawing.
fn ensure_terminal() -> Result<(), Error> {
    if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        Ok(())
    } else {
        Err(Error::NotATerminal)
    }
}

/// Background filesystem work for effects that must not block the event
/// loop, served by one worker thread so slow disk I/O never freezes input.
/// Results return on `receiver` and are applied as `Msg`s next loop pass.
struct BackgroundWorkers {
    sender: Sender<Effect>,
    search_sender: Sender<(PathBuf, CodeExtensions, bool, u64)>,
    receiver: Receiver<Msg>,
}

impl BackgroundWorkers {
    fn spawn() -> Self {
        let (job_tx, job_rx) = channel::<Effect>();
        let (search_tx, search_rx) = channel::<(PathBuf, CodeExtensions, bool, u64)>();
        let (done_tx, done_rx) = channel::<Msg>();
        let worker_done = done_tx.clone();
        let _ = std::thread::Builder::new()
            .name("naskah-background".to_owned())
            .spawn(move || background_loop(job_rx, worker_done));
        // Search opens immediately, so its body scan must not queue behind the
        // startup index build on the shared worker.
        let _ = std::thread::Builder::new()
            .name("naskah-search".to_owned())
            .spawn(move || search_loop(search_rx, done_tx));
        Self {
            sender: job_tx,
            search_sender: search_tx,
            receiver: done_rx,
        }
    }

    fn start(&self, effect: Effect) {
        match effect {
            Effect::BuildSearch {
                root,
                code,
                respect_gitignore,
                request_id,
            } => {
                let _ = self
                    .search_sender
                    .send((root, code, respect_gitignore, request_id));
            }
            Effect::BuildIndex { .. }
            | Effect::LoadNoteMeta { .. }
            | Effect::ScanFolders { .. } => {
                let _ = self.sender.send(effect);
            }
            _ => {}
        }
    }

    /// Drain finished jobs without blocking.
    fn drain(&self) -> Vec<Msg> {
        let mut done = Vec::new();
        while let Ok(msg) = self.receiver.try_recv() {
            done.push(msg);
        }
        done
    }
}

fn search_loop(jobs: Receiver<(PathBuf, CodeExtensions, bool, u64)>, done: Sender<Msg>) {
    while let Ok(job) = jobs.recv() {
        // Collapse rapid open/close requests to the latest one; its result is
        // the only one a currently open view can accept.
        let mut latest = job;
        while let Ok(next) = jobs.try_recv() {
            latest = next;
        }
        let (root, code, respect_gitignore, request_id) = latest;
        if done
            .send(Msg::SearchLoaded {
                snapshot: Snapshot::scan_filtered(&root, &code, respect_gitignore),
                request_id,
            })
            .is_err()
        {
            return;
        }
    }
}

fn background_loop(jobs: Receiver<Effect>, done: Sender<Msg>) {
    while let Ok(effect) = jobs.recv() {
        let msg = match effect {
            Effect::BuildIndex { root, wikilinks } => Msg::IndexLoaded {
                index: NoteIndex::scan(&root, wikilinks),
                wikilinks,
            },
            Effect::LoadNoteMeta { paths } => {
                let loaded = paths
                    .into_iter()
                    .map(|path| {
                        let meta = std::fs::read_to_string(&path)
                            .ok()
                            .map(|text| naskah::note_meta::parse(&text));
                        (path, meta)
                    })
                    .collect();
                Msg::NoteMetaLoaded(loaded)
            }
            Effect::ScanFolders {
                root,
                dir,
                folders,
                respect_gitignore,
            } => {
                let scans = folders
                    .into_iter()
                    .map(|folder| {
                        (
                            folder.clone(),
                            browser::folder_scan_filtered(&root, &folder, respect_gitignore),
                        )
                    })
                    .collect();
                Msg::FolderScansLoaded { dir, scans }
            }
            _ => continue,
        };
        if done.send(msg).is_err() {
            return;
        }
    }
}

fn run_terminal(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    watcher: &mut Option<FolderWatcher>,
    editor_command: Option<&str>,
    link_opener: &str,
    workers: &BackgroundWorkers,
    probe_rx: Receiver<ImagePicker>,
) -> Result<(), Error> {
    terminal.hide_cursor()?;
    let size = terminal.size()?;
    app.resize(size.width, size.height);
    // The resize queued visible-note/folder loads; start them right away.
    for effect in app.take_pending_effects() {
        workers.start(effect);
    }
    let mut watch_attempted = app.root.clone();
    // Redraw only after something changed. Re-sending Kitty image placements
    // on every poll wakes the terminal compositor for no visible change, which
    // feels laggy on image-heavy notes.
    let mut needs_redraw = true;
    // Deferred watcher spawn and image probe land just after the first frame.
    let mut watcher_spawn_pending = true;
    let mut picker_pending = true;

    while !app.should_quit {
        // Drain every image that arrived together, then refresh and redraw
        // once so a batch of completions costs one rebuild.
        if !app.images.drain_completions().is_empty() {
            app.refresh_reader_images();
            needs_redraw = true;
        }
        // A go-to-line gutter highlight expires on its own deadline: clear
        // it before drawing so the normal gutter returns without a keypress.
        if app.expire_code_line_highlight(Instant::now()) {
            needs_redraw = true;
        }
        if needs_redraw {
            terminal.draw(|frame| ui::draw(frame, app))?;
            needs_redraw = false;
            paint_zellij_images(app)?;
        }
        // First frame is on screen: spawn the watcher now. It is the only
        // caller that can fail fatally at startup, and surfacing its error
        // through the message row matches the retry path in `rewatch`.
        if watcher_spawn_pending {
            watcher_spawn_pending = false;
            match FolderWatcher::spawn(&app.root) {
                Ok(active) => *watcher = Some(active),
                Err(error) => {
                    app.refresh_failed(error.to_string());
                    needs_redraw = true;
                }
            }
        }
        // Install the image picker as soon as the probe answers; a reader
        // opened in the meantime re-renders with the real protocol.
        if picker_pending {
            match probe_rx.try_recv() {
                Ok(probed) => {
                    picker_pending = false;
                    let selected = select_image_picker(Some(probed.clone()), app.zellij_painter);
                    let size = probed.font_size();
                    if (size.width, size.height) != (0, 0) {
                        app.zellij_cell = (size.width, size.height);
                    }
                    if app.set_image_picker(selected) {
                        needs_redraw = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    picker_pending = false;
                    app.picker_ready = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        // Background filesystem results land as messages; apply them before
        // polling input so a finished index never lags a keypress behind.
        let background_msgs = workers.drain();
        if !background_msgs.is_empty() {
            let mut effects = Vec::new();
            for msg in background_msgs {
                effects.extend(app.update(msg));
            }
            for effect in effects {
                workers.start(effect);
            }
            needs_redraw = true;
        }
        let had_reader = app.reader.is_some();

        // Drain live folder reports before polling input so external changes
        // appear promptly. Stale reports are dropped by the app.
        let reports: Vec<WatchMessage> = watcher
            .as_ref()
            .map(FolderWatcher::drain)
            .unwrap_or_default();
        let has_reports = !reports.is_empty();
        let mut effects = Vec::new();
        for message in reports {
            let msg = match message {
                WatchMessage::Changed { dir } => Msg::WatcherEvent { dir },
                WatchMessage::NoteChanged { path } => Msg::NoteChanged { path },
                WatchMessage::VaultChanged { paths, rescan } => Msg::VaultChanged { paths, rescan },
                WatchMessage::Failed { error } => Msg::RefreshFailed { error },
            };
            effects.extend(app.update(msg));
        }
        if has_reports || !effects.is_empty() {
            needs_redraw = true;
        }
        apply_effects(app, effects, editor_command, link_opener, terminal, workers)?;

        let mut timeout = if app.images.has_pending() {
            IMAGE_POLL_TIMEOUT
        } else {
            POLL_TIMEOUT
        };
        // Wake at the highlight deadline instead of overshooting it by up
        // to a poll interval; a zero remaining means expire next pass.
        // This only caps the existing timeout — no continuous redraw.
        if let Some(remaining) = app.code_line_highlight_remaining() {
            timeout = timeout.min(remaining);
        }
        if event::poll(timeout)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    let effects = app.update(Msg::Key(key));
                    needs_redraw = true;
                    apply_effects(app, effects, editor_command, link_opener, terminal, workers)?;
                }
                Event::Resize(width, height) => {
                    let effects = app.update(Msg::Resize { width, height });
                    for effect in effects {
                        workers.start(effect);
                    }
                    needs_redraw = true;
                }
                _ => {}
            }
        }

        if rewatch(app, watcher, &mut watch_attempted) {
            needs_redraw = true;
        }

        // The painter's ids die with the reader, so delete the last frame
        // when the reader closed. Quitting needs no cleanup: restoring the
        // terminal clears the alternate screen the images live on.
        if had_reader && app.reader.is_none() {
            let ids = std::mem::take(&mut app.zellij_ids);
            if !ids.is_empty() {
                let mut stdout = io::stdout();
                zellij_images::delete_images(&mut stdout, &ids)?;
                stdout.flush()?;
            }
        }
    }

    Ok(())
}

/// Paint Zellij reader images after the frame, using the same content
/// rectangle the reader drew. Records the transmitted ids so the next paint
/// or a reader close can delete them.
fn paint_zellij_images(app: &mut App) -> Result<(), Error> {
    let Some(reader) = app.reader.as_mut() else {
        return Ok(());
    };
    if reader.is_search_active() {
        // The search view draws highlighted text without image spacers.
        // Free any images from the previous frame so they do not stay on top
        // of it, and keep the painter ready to retransmit after search clears.
        if !app.zellij_ids.is_empty() {
            let mut stdout = io::stdout();
            if let Some(painter) = reader.zellij_images() {
                painter.clear(&mut stdout)?;
            } else {
                zellij_images::delete_images(&mut stdout, &app.zellij_ids)?;
            }
            stdout.flush()?;
            app.zellij_ids.clear();
        }
        return Ok(());
    }
    let scroll = reader.scroll();
    let Some(painter) = reader.zellij_images() else {
        return Ok(());
    };
    let area = ratatui::layout::Rect::new(0, 0, app.terminal_width, app.terminal_height);
    let content = ui::reader::content_rect(area);
    if content.width == 0 || content.height == 0 {
        return Ok(());
    }
    let mut stdout = io::stdout();
    let ids = painter.paint(
        &mut stdout,
        content.x,
        content.y,
        content.height as usize,
        scroll,
    )?;
    stdout.flush()?;
    app.zellij_ids = ids;
    Ok(())
}

fn apply_effects(
    app: &mut App,
    effects: Vec<Effect>,
    editor_command: Option<&str>,
    link_opener: &str,
    terminal: &mut ratatui::DefaultTerminal,
    workers: &BackgroundWorkers,
) -> Result<(), Error> {
    // Worklist: handling one effect can emit more (a freshly loaded listing
    // queues its visible metadata and folder scans), so drain until empty.
    // Directory reads stay on this thread: one shallow `read_dir` of a single
    // folder is fast and keeps navigation ordering simple.
    let mut pending: Vec<Effect> = effects;
    while let Some(effect) = pending.pop() {
        match effect {
            Effect::LoadDirectory { path, reselect } => {
                let message = match browser::list_filtered(
                    &app.root,
                    &path,
                    &app.code_extensions,
                    app.respect_gitignore,
                ) {
                    Ok(entries) => Msg::DirectoryLoaded {
                        path,
                        entries,
                        reselect,
                    },
                    Err(error) => Msg::DirectoryLoadFailed { error },
                };
                pending.extend(app.update(message));
            }
            Effect::RefreshDirectory { dir } => {
                let message = match browser::list_filtered(
                    &app.root,
                    &dir,
                    &app.code_extensions,
                    app.respect_gitignore,
                ) {
                    Ok(entries) => Msg::RefreshLoaded { dir, entries },
                    Err(error) => Msg::RefreshFailed {
                        error: error.to_string(),
                    },
                };
                pending.extend(app.update(message));
            }
            Effect::OpenEditor { path } => {
                open_editor(app, editor_command, terminal, &path, workers)?;
            }
            Effect::OpenExternal { url } => {
                open_external_link(app, link_opener, &url);
            }
            Effect::LoadHistory { path } => {
                if app
                    .history
                    .as_ref()
                    .is_some_and(|history| history.is_loading())
                {
                    terminal.draw(|frame| ui::draw(frame, app))?;
                }
                let message = match history::load(&path) {
                    Ok(commits) => Msg::HistoryLoaded { commits },
                    Err(error) => Msg::HistoryLoadFailed {
                        error: error.to_string(),
                    },
                };
                pending.extend(app.update(message));
            }
            Effect::IgnoreExtensions { extensions } => {
                let Some(path) = app.config_path.clone() else {
                    app.error = Some("no config file path known; cannot persist ignore".to_owned());
                    continue;
                };
                match config::exclude_extensions(&path, &extensions) {
                    Ok(()) => {
                        app.code_extensions =
                            app.code_extensions.with_exclusions_added(&extensions);
                        let ignored = extensions
                            .iter()
                            .map(|extension| format!(".{extension}"))
                            .collect::<Vec<_>>()
                            .join(", ");
                        app.status = Some(format!("ignored {ignored}"));
                        app.request_search_rebuild();
                        for pending_effect in app.take_pending_effects() {
                            workers.start(pending_effect);
                        }
                    }
                    Err(error) => {
                        app.error = Some(format!("could not save ignored extensions: {error}"));
                    }
                }
            }
            effect @ (Effect::BuildIndex { .. }
            | Effect::BuildSearch { .. }
            | Effect::LoadNoteMeta { .. }
            | Effect::ScanFolders { .. }) => {
                workers.start(effect);
            }
        }
    }
    Ok(())
}

fn open_external_link(app: &mut App, command: &str, url: &str) {
    let Some((program, arguments)) = editor::split(command) else {
        app.error = Some("no link opener configured".to_owned());
        return;
    };
    match std::process::Command::new(&program)
        .args(arguments)
        .arg(url)
        .status()
    {
        Ok(status) if status.success() => {}
        Ok(status) => {
            app.error = Some(format!("link opener {program:?} exited with {status}"));
        }
        Err(source) => {
            app.error = Some(format!("could not start link opener {program:?}: {source}"));
        }
    }
}

/// Suspend the terminal, run the editor to completion, restore the terminal,
/// and refresh the listing and note dates. When the reader was open, stay in
/// the reader and re-render the note at its reading position; a note that can
/// no longer be read closes the reader and reports in the browser message row.
/// Editor failures are shown in the message row; the listing refresh is
/// best-effort so it never hides them.
fn open_editor(
    app: &mut App,
    editor_command: Option<&str>,
    terminal: &mut ratatui::DefaultTerminal,
    path: &Path,
    workers: &BackgroundWorkers,
) -> Result<(), Error> {
    ratatui::restore();
    let result = editor::run(editor_command, path);
    *terminal = ratatui::try_init()?;
    terminal.hide_cursor()?;

    if let Err(error) = result {
        app.error = Some(error.to_string());
    }
    let dir = app.notes_dir.clone();
    if let Ok(entries) =
        browser::list_filtered(&app.root, &dir, &app.code_extensions, app.respect_gitignore)
    {
        for effect in app.update(Msg::RefreshLoaded { dir, entries }) {
            workers.start(effect);
        }
    }
    app.apply_editor_exit(path);
    Ok(())
}

/// Point the watcher filter at the current directory after navigation (the
/// recursive vault watch stays rooted at `app.root`), and at the open note
/// while reading. A missing watcher (failed spawn) is retried once for the
/// vault root, and a failed re-watch surfaces in the message row while the
/// old watch keeps running. Returns whether the app state changed.
fn rewatch(
    app: &mut App,
    watcher: &mut Option<FolderWatcher>,
    watch_attempted: &mut std::path::PathBuf,
) -> bool {
    let mut changed = false;
    match watcher.as_mut() {
        Some(active) if active.watched() == app.notes_dir => {}
        Some(active) => {
            if let Err(error) = active.watch(&app.notes_dir) {
                let _ = app.update(Msg::RefreshFailed {
                    error: error.to_string(),
                });
                changed = true;
            }
        }
        None => {
            if *watch_attempted != app.root {
                *watch_attempted = app.root.clone();
                match FolderWatcher::spawn(&app.root) {
                    Ok(active) => *watcher = Some(active),
                    Err(error) => {
                        let _ = app.update(Msg::RefreshFailed {
                            error: error.to_string(),
                        });
                        changed = true;
                    }
                }
            }
        }
    }
    changed | sync_note_watch(app, watcher)
}

/// Keep the file watch on the open note or code file and drop it when the
/// reader/viewer closes. Failures surface in the message row; the directory
/// watch keeps running. Returns whether the app state changed.
fn sync_note_watch(app: &mut App, watcher: &mut Option<FolderWatcher>) -> bool {
    let Some(active) = watcher.as_mut() else {
        return false;
    };
    let wanted = app
        .reader
        .as_ref()
        .map(|reader| reader.path().to_path_buf())
        .or_else(|| {
            app.code_view
                .as_ref()
                .map(|viewer| viewer.path().to_path_buf())
        });
    if active.watched_note() == wanted.as_deref() {
        return false;
    }
    if let Err(error) = active.watch_note(wanted.as_deref()) {
        let _ = app.update(Msg::RefreshFailed {
            error: error.to_string(),
        });
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_no_arguments() {
        assert!(Cli::try_parse_from(["naskah"]).is_ok());
    }

    #[test]
    fn rejects_positional_arguments() {
        assert!(Cli::try_parse_from(["naskah", "note.md"]).is_err());
    }

    #[test]
    fn keeps_a_probed_kitty_picker() {
        let mut picker = ImagePicker::halfblocks();
        picker.set_protocol_type(ImageProtocol::Kitty);

        let selected = select_image_picker(Some(picker), false);

        assert_eq!(
            selected.map(|picker| picker.protocol_type()),
            Some(ImageProtocol::Kitty)
        );
    }

    #[test]
    fn uses_the_text_fallback_inside_zellij() {
        let mut picker = ImagePicker::halfblocks();
        picker.set_protocol_type(ImageProtocol::Kitty);

        assert!(select_image_picker(Some(picker), true).is_none());
        assert!(select_image_picker(None, true).is_none());
    }

    #[test]
    fn keeps_the_text_fallback_outside_zellij() {
        assert!(select_image_picker(None, false).is_none());

        let selected = select_image_picker(Some(ImagePicker::halfblocks()), false);

        assert!(selected.is_none());
    }
}
