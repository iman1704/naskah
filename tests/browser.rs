use std::fs;

use naskah::browser;
use tempfile::tempdir;

#[test]
fn lists_folders_first_then_markdown_notes() {
    let temp = tempdir().expect("temp dir");
    let dir = temp.path();

    fs::create_dir(dir.join("beta")).expect("create beta");
    fs::create_dir(dir.join("Alpha")).expect("create Alpha");
    fs::create_dir(dir.join("folder.md")).expect("create folder.md");
    fs::create_dir(dir.join(".hidden")).expect("create hidden dir");
    fs::create_dir(dir.join(".git")).expect("create .git dir");
    fs::write(dir.join(".git/x.md"), "git").expect("write git note");
    fs::write(dir.join("note.md"), "note").expect("write note");
    fs::write(dir.join("UPPER.MD"), "note").expect("write UPPER");
    fs::write(dir.join("image.png"), "image").expect("write image");
    fs::write(dir.join(".hidden.md"), "hidden").expect("write hidden note");
    fs::write(dir.join("draft.txt"), "draft").expect("write draft");

    let entries = browser::list(dir).expect("list directory");
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();

    assert_eq!(
        names,
        [
            ".hidden",
            "Alpha",
            "beta",
            "folder.md",
            ".hidden.md",
            "note.md",
            "UPPER.MD"
        ]
    );
    assert!(!names.contains(&".git"), "`.git` is never listed");
    assert!(entries[0].is_dir);
    assert!(entries[3].is_dir);
    assert!(!entries[4].is_dir);
    assert_eq!(entries[5].path, dir.join("note.md"));
    assert!(entries[5].modified.is_some());
}

#[test]
fn empty_directory_returns_no_entries() {
    let temp = tempdir().expect("temp dir");

    let entries = browser::list(temp.path()).expect("list directory");

    assert!(entries.is_empty());
}

#[test]
fn missing_directory_is_an_error() {
    let temp = tempdir().expect("temp dir");

    let error = browser::list(&temp.path().join("missing")).expect_err("missing directory");

    assert!(matches!(error, browser::BrowserError::ReadDir { .. }));
}

#[cfg(unix)]
#[test]
fn follows_symlinked_directories_and_skips_dangling_links() {
    use std::os::unix::fs::symlink;

    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    fs::create_dir(dir.join("real")).expect("create real directory");
    symlink(dir.join("real"), dir.join("linked")).expect("link directory");
    symlink(dir.join("missing.md"), dir.join("broken.md")).expect("link missing note");

    let entries = browser::list(dir).expect("list directory");

    assert!(
        entries
            .iter()
            .any(|entry| entry.name == "linked" && entry.is_dir)
    );
    assert!(!entries.iter().any(|entry| entry.name == "broken.md"));
}

fn write_note_at(path: &std::path::Path, modified: std::time::SystemTime) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, "note").expect("write note");
    let file = fs::File::options()
        .write(true)
        .open(path)
        .expect("open note");
    file.set_times(fs::FileTimes::new().set_modified(modified))
        .expect("set mtime");
}

fn preview_title(entry: &browser::Entry) -> Option<&str> {
    entry.preview.as_ref().map(|preview| preview.title.as_str())
}

/// List with folder previews/children filled in, the way the app's
/// background scan does it: listings stay shallow, folder decoration is a
/// separate `folder_scan` per folder.
fn list_with_scans(dir: &std::path::Path) -> Vec<browser::Entry> {
    let mut entries = browser::list(dir).expect("list directory");
    for entry in &mut entries {
        if entry.is_dir {
            let scan = browser::folder_scan(&entry.path);
            entry.preview = scan.preview;
            entry.children = Some(scan.children);
        }
    }
    entries
}

#[test]
fn folder_preview_is_the_newest_markdown_note_at_any_depth() {
    use std::time::{Duration, SystemTime};

    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    write_note_at(&dir.join("docs/old.md"), base + Duration::from_secs(10));
    write_note_at(
        &dir.join("docs/nested/new.md"),
        base + Duration::from_secs(30),
    );
    write_note_at(
        &dir.join("docs/ignored.txt"),
        base + Duration::from_secs(100),
    );
    fs::create_dir(dir.join("empty")).expect("create empty folder");
    fs::write(dir.join("top.md"), "note").expect("write top note");

    let entries = list_with_scans(dir);
    let docs = entries
        .iter()
        .find(|entry| entry.name == "docs")
        .expect("docs");
    let preview = docs.preview.as_ref().expect("docs preview");
    assert_eq!(preview.title, "new");
    assert_eq!(preview.modified, base + Duration::from_secs(30));
    assert!(
        entries
            .iter()
            .find(|entry| entry.name == "empty")
            .expect("empty")
            .preview
            .is_none()
    );
    assert!(
        entries
            .iter()
            .find(|entry| entry.name == "top.md")
            .expect("top note")
            .preview
            .is_none()
    );

    write_note_at(&dir.join("docs/old.md"), base + Duration::from_secs(50));
    let entries = list_with_scans(dir);
    let docs = entries
        .iter()
        .find(|entry| entry.name == "docs")
        .expect("docs");
    assert_eq!(preview_title(docs), Some("old"));
}

#[test]
fn folder_preview_includes_dot_notes_but_skips_dot_git() {
    use std::time::{Duration, SystemTime};

    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    write_note_at(&dir.join("docs/kept.md"), base + Duration::from_secs(10));
    write_note_at(
        &dir.join("docs/nested/found.md"),
        base + Duration::from_secs(20),
    );
    write_note_at(&dir.join("docs/.hidden.md"), base + Duration::from_secs(90));
    write_note_at(
        &dir.join("docs/.hidden/inner.md"),
        base + Duration::from_secs(80),
    );
    write_note_at(
        &dir.join("docs/nested/.secret.md"),
        base + Duration::from_secs(70),
    );
    write_note_at(
        &dir.join("docs/.git/newest.md"),
        base + Duration::from_secs(120),
    );

    let entries = list_with_scans(dir);
    let docs = entries
        .iter()
        .find(|entry| entry.name == "docs")
        .expect("docs");
    assert_eq!(preview_title(docs), Some(".hidden"));
    assert_eq!(
        docs.preview.as_ref().expect("preview").modified,
        base + Duration::from_secs(90)
    );
}

#[test]
fn folder_preview_breaks_mtime_ties_by_path() {
    use std::time::{Duration, SystemTime};

    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    write_note_at(&dir.join("docs/b.md"), modified);
    write_note_at(&dir.join("docs/a.md"), modified);
    write_note_at(&dir.join("docs/nested/c.md"), modified);

    let entries = list_with_scans(dir);
    let docs = entries
        .iter()
        .find(|entry| entry.name == "docs")
        .expect("docs");
    assert_eq!(preview_title(docs), Some("a"));
}

#[cfg(unix)]
#[test]
fn folder_preview_skips_unreadable_subtrees() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, SystemTime};

    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    write_note_at(&dir.join("docs/good.md"), base + Duration::from_secs(10));
    write_note_at(
        &dir.join("docs/locked/new.md"),
        base + Duration::from_secs(90),
    );
    let locked = dir.join("docs/locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("lock subtree");
    if fs::read_dir(&locked).is_ok() {
        // Privileged users can still read the subtree; the restriction does
        // not hold, so there is nothing to assert here.
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).expect("unlock");
        return;
    }

    let entries = {
        let mut entries = browser::list(dir).expect("list directory");
        // Scan while locked, like the background worker would see it.
        let docs_path = dir.join("docs");
        for entry in &mut entries {
            if entry.path == docs_path {
                let scan = browser::folder_scan(&entry.path);
                entry.preview = scan.preview;
                entry.children = Some(scan.children);
            }
        }
        entries
    };
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).expect("unlock subtree");
    let docs = entries
        .iter()
        .find(|entry| entry.name == "docs")
        .expect("docs");
    assert_eq!(preview_title(docs), Some("good"));
}

#[cfg(unix)]
#[test]
fn folder_preview_survives_symlinked_directory_loops() {
    use std::os::unix::fs::symlink;
    use std::time::{Duration, SystemTime};

    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    write_note_at(&dir.join("docs/sub/note.md"), base);
    symlink(dir.join("docs"), dir.join("docs/sub/loop")).expect("link directory loop");
    symlink(dir.join("docs"), dir.join("linked")).expect("link directory");

    let entries = list_with_scans(dir);
    let docs = entries
        .iter()
        .find(|entry| entry.name == "docs")
        .expect("docs");
    assert_eq!(preview_title(docs), Some("note"));
    let linked = entries
        .iter()
        .find(|entry| entry.name == "linked")
        .expect("linked");
    assert_eq!(preview_title(linked), Some("note"));
}

#[test]
fn folder_children_are_direct_and_visible_only() {
    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    let docs = dir.join("docs");
    fs::create_dir_all(docs.join("sub")).expect("create subfolder");
    fs::create_dir_all(docs.join("empty")).expect("create empty folder");
    fs::create_dir_all(docs.join(".hidden")).expect("create hidden folder");
    fs::create_dir_all(docs.join(".git")).expect("create .git folder");
    fs::write(docs.join(".git/x.md"), "note").expect("write .git note");
    fs::write(docs.join("a.md"), "note").expect("write a");
    fs::write(docs.join("b.MD"), "note").expect("write b");
    fs::write(docs.join("ignored.txt"), "text").expect("write text");
    fs::write(docs.join(".hidden.md"), "note").expect("write hidden note");
    fs::write(docs.join("sub/nested.md"), "note").expect("write nested note");

    let entries = list_with_scans(dir);
    let docs_entry = entries
        .iter()
        .find(|entry| entry.name == "docs")
        .expect("docs");
    assert_eq!(
        docs_entry.children,
        Some(browser::ChildCounts {
            folders: 3,
            notes: 3
        })
    );
    assert!(
        entries
            .iter()
            .all(|entry| entry.is_dir || entry.children.is_none())
    );

    let children = list_with_scans(&docs);
    assert_eq!(
        children
            .iter()
            .find(|entry| entry.name == "sub")
            .expect("sub")
            .children,
        Some(browser::ChildCounts {
            folders: 0,
            notes: 1
        })
    );
    assert_eq!(
        children
            .iter()
            .find(|entry| entry.name == "empty")
            .expect("empty")
            .children,
        Some(browser::ChildCounts {
            folders: 0,
            notes: 0
        })
    );
}

#[test]
fn code_files_are_hidden_by_default_and_filtered_by_extension() {
    use naskah::browser::{CodeExtensions, EntryKind};

    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    fs::create_dir(dir.join("docs")).expect("create docs");
    fs::write(dir.join("note.md"), "note").expect("write note");
    fs::write(dir.join("main.py"), "print('hi')").expect("write py");
    fs::write(dir.join("config.toml"), "key = 1").expect("write toml");
    fs::write(dir.join("image.png"), "png").expect("write png");
    fs::write(dir.join(".hidden.py"), "hidden").expect("write hidden");

    let default_entries = browser::list(dir).expect("default list");
    let names: Vec<&str> = default_entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, ["docs", "note.md"]);

    let filter = CodeExtensions::parse(["PY", ".toml", "", ".md"]);
    assert!(!filter.is_markdown_only());
    assert!(!filter.allows(std::ffi::OsStr::new("note.md")));
    let entries = browser::list_with(dir, &filter).expect("filtered list");
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(
        names,
        ["docs", "note.md", ".hidden.py", "main.py", "config.toml"]
    );
    assert_eq!(entries[0].kind(), EntryKind::Folder);
    assert_eq!(entries[1].kind(), EntryKind::Note);
    assert_eq!(entries[2].kind(), EntryKind::Code);
    assert_eq!(entries[3].kind(), EntryKind::Code);
    assert_eq!(entries[4].kind(), EntryKind::Code);
    assert!(!entries.iter().any(|entry| entry.name == "image.png"));
    assert!(
        entries
            .iter()
            .any(|entry| entry.name == ".hidden.py" && entry.kind() == EntryKind::Code),
        "allowed dot code file is listed"
    );
}

#[test]
fn star_extension_lists_every_non_markdown_file() {
    use naskah::browser::{CodeExtensions, EntryKind};

    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("note.md"), "note").expect("write note");
    fs::write(dir.join("main.py"), "print('hi')").expect("write py");
    fs::write(dir.join("README"), "plain").expect("write README");
    fs::write(dir.join("image.png"), "png").expect("write png");
    fs::write(dir.join(".hidden"), "hidden").expect("write hidden");

    let filter = CodeExtensions::parse(["*"]);
    assert!(filter.allows(std::ffi::OsStr::new("main.py")));
    assert!(!filter.allows(std::ffi::OsStr::new("note.md")));
    let entries = browser::list_with(dir, &filter).expect("star list");
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(
        names,
        ["note.md", "image.png", "main.py", ".hidden", "README"]
    );
    assert_eq!(entries[0].kind(), EntryKind::Note);
    assert_eq!(entries[1].kind(), EntryKind::Code);
}

#[test]
fn dot_entries_obey_code_filter_and_skip_dot_git() {
    use naskah::browser::{CodeExtensions, EntryKind};

    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    fs::create_dir(dir.join(".config")).expect("create .config");
    fs::write(dir.join(".config/settings.toml"), "key = 1").expect("write settings");
    fs::write(dir.join(".env.md"), "note").expect("write .env note");
    fs::write(dir.join("main.rs"), "fn main() {}").expect("write rs");
    fs::create_dir(dir.join(".git")).expect("create .git");
    fs::write(dir.join(".git/x.md"), "git").expect("write .git note");
    fs::write(dir.join(".gitignore"), "target\n").expect("write gitignore");

    let star = CodeExtensions::parse(["*"]);
    let entries = browser::list_with(dir, &star).expect("star list");
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, [".config", ".env.md", "main.rs", ".gitignore"]);
    assert!(!names.contains(&".git"), "`.git` is never listed");
    let config = entries
        .iter()
        .find(|entry| entry.name == ".config")
        .expect(".config");
    assert!(config.is_dir);
    let config_children = browser::list_with(&dir.join(".config"), &star).expect("list .config");
    assert!(
        config_children
            .iter()
            .any(|entry| entry.name == "settings.toml" && entry.kind() == EntryKind::Code),
        "`.config` is navigable"
    );

    let entries = browser::list(dir).expect("default list");
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, [".config", ".env.md"]);
    assert!(!names.contains(&".gitignore"));
}

#[test]
fn excluded_extensions_are_hidden_even_when_allowed() {
    use naskah::browser::CodeExtensions;
    use std::ffi::OsStr;

    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("note.md"), "note").expect("write note");
    fs::write(dir.join("main.py"), "print('hi')").expect("write py");
    fs::write(dir.join("lib.rs"), "fn main() {}").expect("write rs");
    fs::write(dir.join("image.png"), "png").expect("write png");
    fs::write(dir.join("README"), "plain").expect("write README");

    // Denylist beats an explicit allowlist entry (same parsing rules).
    let filter = CodeExtensions::parse_with_exclusions(["py", "rs"], [".PY"]);
    assert!(filter.allows(OsStr::new("lib.rs")));
    assert!(!filter.allows(OsStr::new("main.py")));
    assert!(!filter.allows(OsStr::new("MAIN.PY")));
    let entries = browser::list_with(dir, &filter).expect("filtered list");
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["note.md", "lib.rs"]);

    // Denylist beats "*"; extensionless files survive a named exclusion.
    let filter = CodeExtensions::parse_with_exclusions(["*"], ["png"]);
    assert!(filter.allows(OsStr::new("main.py")));
    assert!(filter.allows(OsStr::new("README")));
    assert!(!filter.allows(OsStr::new("image.png")));
    let entries = browser::list_with(dir, &filter).expect("filtered list");
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["note.md", "main.py", "lib.rs", "README"]);

    // Excluding "*" hides every code file, markdown notes unaffected.
    let filter = CodeExtensions::parse_with_exclusions(["*"], ["*"]);
    assert!(!filter.allows(OsStr::new("main.py")));
    assert!(!filter.allows(OsStr::new("README")));
    let entries = browser::list_with(dir, &filter).expect("filtered list");
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["note.md"]);

    // Exclusions alone stay markdown-only: they never widen the allowlist.
    let filter = CodeExtensions::parse_with_exclusions::<_, &str, _, &str>([], ["py"]);
    assert!(filter.is_markdown_only());
    assert!(!filter.allows(OsStr::new("lib.rs")));
}

#[test]
fn code_files_are_grouped_by_extension_with_extensionless_files_last() {
    use naskah::browser::CodeExtensions;

    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(dir.join("note.md"), "note").expect("write note");
    fs::write(dir.join("z.PY"), "print('z')").expect("write z");
    fs::write(dir.join("a.py"), "print('a')").expect("write a");
    fs::write(dir.join("a.rs"), "fn main() {}").expect("write rs");
    fs::write(dir.join("LICENSE"), "license").expect("write license");
    fs::write(dir.join("README"), "readme").expect("write readme");

    let entries = browser::list_with(dir, &CodeExtensions::parse(["*"])).expect("grouped list");
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();

    assert_eq!(
        names,
        ["note.md", "a.py", "z.PY", "a.rs", "LICENSE", "README"]
    );
}

#[test]
fn folder_scans_stay_markdown_only_when_code_files_exist() {
    use std::time::{Duration, SystemTime};

    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    write_note_at(&dir.join("docs/note.md"), base + Duration::from_secs(10));
    write_note_at(&dir.join("docs/main.py"), base + Duration::from_secs(90));

    let scan = browser::folder_scan(&dir.join("docs"));

    assert_eq!(
        scan.preview.as_ref().map(|p| p.title.as_str()),
        Some("note")
    );
    assert_eq!(
        scan.children,
        browser::ChildCounts {
            folders: 0,
            notes: 1
        }
    );
}

#[test]
fn gitignore_toggle_hides_matching_entries_with_nested_and_negated_rules() {
    let temp = tempdir().expect("temp dir");
    let dir = temp.path();
    fs::write(
        dir.join(".gitignore"),
        "ignored.md\nignored_dir/\n*.tmp\n!keep.tmp\n",
    )
    .expect("write root gitignore");
    fs::write(dir.join("visible.md"), "visible").expect("write visible");
    fs::write(dir.join("ignored.md"), "ignored").expect("write ignored");
    fs::create_dir_all(dir.join("ignored_dir")).expect("create ignored dir");
    fs::write(dir.join("ignored_dir/inner.md"), "inner").expect("write inner");
    fs::write(dir.join("drop.tmp"), "drop").expect("write dropped tmp");
    fs::write(dir.join("keep.tmp"), "keep").expect("write kept tmp");
    fs::create_dir_all(dir.join("nested")).expect("create nested");
    fs::write(dir.join("nested/.gitignore"), "secret.md\n").expect("write nested ignore");
    fs::write(dir.join("nested/keep.md"), "keep").expect("write nested keep");
    fs::write(dir.join("nested/secret.md"), "secret").expect("write nested secret");

    let code = browser::CodeExtensions::parse(["*"]);
    let unfiltered = browser::list_with(dir, &code).expect("unfiltered list");
    let names: Vec<&str> = unfiltered.iter().map(|entry| entry.name.as_str()).collect();
    for expected in ["ignored.md", "ignored_dir", "drop.tmp", "keep.tmp"] {
        assert!(names.contains(&expected), "default keeps {expected}");
    }

    let filtered = browser::list_filtered(dir, dir, &code, true).expect("filtered list");
    let names: Vec<&str> = filtered.iter().map(|entry| entry.name.as_str()).collect();
    assert!(names.contains(&"visible.md"));
    assert!(names.contains(&"nested"));
    assert!(names.contains(&"keep.tmp"));
    for hidden in ["ignored.md", "ignored_dir", "drop.tmp"] {
        assert!(!names.contains(&hidden), "gitignore hides {hidden}");
    }

    let nested = browser::list_filtered(dir, &dir.join("nested"), &code, true)
        .expect("filtered nested list");
    let names: Vec<&str> = nested.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["keep.md", ".gitignore"]);
}

#[test]
fn folder_scan_filtered_respects_gitignore() {
    use std::time::{Duration, SystemTime};

    let temp = tempdir().expect("temp dir");
    let root = temp.path();
    let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    fs::write(root.join(".gitignore"), "docs/ignored.md\n").expect("write gitignore");
    write_note_at(&root.join("docs/visible.md"), base);
    write_note_at(
        &root.join("docs/ignored.md"),
        base + Duration::from_secs(60),
    );

    let unfiltered = browser::folder_scan(&root.join("docs"));
    assert_eq!(
        unfiltered
            .preview
            .as_ref()
            .map(|preview| preview.title.as_str()),
        Some("ignored")
    );
    assert_eq!(unfiltered.children.notes, 2);

    let filtered = browser::folder_scan_filtered(root, &root.join("docs"), true);
    assert_eq!(
        filtered
            .preview
            .as_ref()
            .map(|preview| preview.title.as_str()),
        Some("visible")
    );
    assert_eq!(
        filtered.children,
        browser::ChildCounts {
            folders: 0,
            notes: 1
        }
    );
}
