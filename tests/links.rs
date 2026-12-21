use std::fs;
use std::path::{Path, PathBuf};

use naskah::links::{FollowAction, NoteIndex, Resolution, ResolveState};
use tempfile::TempDir;

fn write(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create fixture directory");
    }
    fs::write(path, contents).expect("write fixture note");
}

fn path(relative: &str) -> PathBuf {
    PathBuf::from(relative)
}

fn resolution(index: &NoteIndex, note: &str, ordinal: usize) -> Resolution {
    index
        .resolve(&path(note), ordinal)
        .unwrap_or_else(|| panic!("missing resolution for {note} link {ordinal}"))
}

fn resolved_state(index: &NoteIndex, note: &str, ordinal: usize) -> ResolveState {
    resolution(index, note, ordinal).state
}

fn plain_folder_vault() -> TempDir {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    write(
        root,
        "index.md",
        "\
# Index

[target](folder/target.md)
[target anchor](folder/target.md#Details)
[missing anchor](folder/target.md#nope)
[self](#index)
[missing](folder/missing.md)
[shared](Shared)
[duplicate title](Duplicate)
[web](https://example.com/x)
",
    );
    write(root, "folder/target.md", "# Target Notes\n\n## Details\n");
    write(root, "a/Shared.md", "# Shared A\n");
    write(root, "b/Shared.md", "# Shared B\n");
    write(root, "one.md", "# Duplicate\n");
    write(root, "two.md", "# Duplicate\n");
    temp
}

#[test]
fn plain_folder_links_resolve_to_the_expected_states() {
    let temp = plain_folder_vault();
    let index = NoteIndex::scan(temp.path(), true);
    let note = "index.md";

    let links = index.outlinks(&path(note)).expect("indexed links");
    assert_eq!(links.len(), 8);
    assert_eq!(links[0].target, "folder/target.md");

    assert_eq!(
        resolved_state(&index, note, 0),
        ResolveState::Resolved(path("folder/target.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 1),
        ResolveState::Resolved(path("folder/target.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 2),
        ResolveState::AnchorMissing(path("folder/target.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 3),
        ResolveState::Resolved(path("index.md"))
    );
    assert_eq!(resolved_state(&index, note, 4), ResolveState::Unresolved);
    assert_eq!(
        resolved_state(&index, note, 5),
        ResolveState::Ambiguous(vec![path("a/Shared.md"), path("b/Shared.md")])
    );
    assert_eq!(
        resolved_state(&index, note, 6),
        ResolveState::Ambiguous(vec![path("one.md"), path("two.md")])
    );
    assert_eq!(resolved_state(&index, note, 7), ResolveState::External);
}

#[test]
fn resolution_previews_show_the_decoded_target_or_title_and_heading() {
    let temp = plain_folder_vault();
    let index = NoteIndex::scan(temp.path(), true);
    let note = "index.md";

    let target = resolution(&index, note, 0);
    assert_eq!(target.target, "folder/target.md");

    let anchored = resolution(&index, note, 1);
    assert_eq!(anchored.target, "Target Notes › Details");

    let missing = resolution(&index, note, 2);
    assert_eq!(missing.target, "Target Notes › nope");

    let same_note = resolution(&index, note, 3);
    assert_eq!(same_note.target, "Index › index");

    let missing_note = resolution(&index, note, 4);
    assert_eq!(missing_note.target, "folder/missing.md");

    let external = resolution(&index, note, 7);
    assert_eq!(external.target, "https://example.com/x");
}

#[test]
fn follow_actions_match_each_resolution_state() {
    let temp = plain_folder_vault();
    let index = NoteIndex::scan(temp.path(), true);
    let note = "index.md";

    assert_eq!(
        index.follow(&path(note), 0),
        Some(FollowAction::Open {
            note: path("folder/target.md"),
            anchor: None,
        })
    );
    assert_eq!(
        index.follow(&path(note), 1),
        Some(FollowAction::Open {
            note: path("folder/target.md"),
            anchor: Some("details".to_owned()),
        })
    );
    assert_eq!(
        index.follow(&path(note), 2),
        Some(FollowAction::MissingHeading {
            note: path("folder/target.md"),
            anchor: "nope".to_owned(),
        })
    );
    assert_eq!(
        index.follow(&path(note), 3),
        Some(FollowAction::Scroll {
            slug: "index".to_owned(),
        })
    );
    assert_eq!(index.follow(&path(note), 4), Some(FollowAction::Create));
    assert_eq!(
        index.follow(&path(note), 5),
        Some(FollowAction::Choose {
            candidates: vec![path("a/Shared.md"), path("b/Shared.md")],
        })
    );
    assert_eq!(
        index.follow(&path(note), 7),
        Some(FollowAction::External {
            url: "https://example.com/x".to_owned(),
        })
    );

    assert_eq!(index.follow(&path(note), 99), None);
    assert_eq!(index.follow(&path("missing.md"), 0), None);
}

#[test]
fn obsidian_basics_fixture_resolves_wikilinks_and_encoded_paths() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    write(
        root,
        "Home.md",
        "\
# Home

[[folder/Target]]
[[folder/Target#Details]]
[[#Home]]
[[Target]]
[[Unique Title]]
[[Nowhere]]
[[folder/Target|Alias]]
[encoded](<folder/my note.md>)
[decoded](folder/my%20note.md)
[root-relative](root-note.md)
",
    );
    write(root, "folder/Target.md", "# Folder Target\n\n## Details\n");
    write(root, "deep/Target.md", "# Deep Target\n");
    write(root, "folder/my note.md", "# Spaced\n");
    write(root, "root-note.md", "# Root Note\n");
    write(root, "arbitrary.md", "# Unique Title\n");

    let index = NoteIndex::scan(root, true);
    let note = "Home.md";

    assert_eq!(
        resolved_state(&index, note, 0),
        ResolveState::Resolved(path("folder/Target.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 1),
        ResolveState::Resolved(path("folder/Target.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 2),
        ResolveState::Resolved(path("Home.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 3),
        ResolveState::Ambiguous(vec![path("deep/Target.md"), path("folder/Target.md")])
    );
    assert_eq!(
        resolved_state(&index, note, 4),
        ResolveState::Resolved(path("arbitrary.md"))
    );
    assert_eq!(resolved_state(&index, note, 5), ResolveState::Unresolved);
    assert_eq!(
        resolved_state(&index, note, 6),
        ResolveState::Resolved(path("folder/Target.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 7),
        ResolveState::Resolved(path("folder/my note.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 8),
        ResolveState::Resolved(path("folder/my note.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 9),
        ResolveState::Resolved(path("root-note.md"))
    );

    let links = index.outlinks(&path(note)).expect("links");
    assert_eq!(links[6].display, "Alias");
    assert_eq!(links[7].target, "folder/my note.md");

    assert_eq!(
        index.follow(&path(note), 2),
        Some(FollowAction::Scroll {
            slug: "home".to_owned(),
        })
    );
    assert_eq!(index.follow(&path(note), 5), Some(FollowAction::Create));
}

#[test]
fn lookup_order_prefers_source_directory_then_root_then_stem_then_title_then_suffix() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    write(
        root,
        "sub/source.md",
        "\
# Source

[same folder](Shared.md)
[root fallback](RootOnly.md)
[stem fallback](StemUnique)
[title fallback](<Some Title>)
[path suffix](folder/Target)
",
    );
    write(root, "sub/Shared.md", "# Sub Shared\n");
    write(root, "Shared.md", "# Root Shared\n");
    write(root, "RootOnly.md", "# Root Only\n");
    write(root, "other/StemUnique.md", "# Different\n");
    write(root, "other/file.md", "# Some Title\n");
    write(root, "x/folder/Target.md", "# Suffix Target\n");

    let index = NoteIndex::scan(root, true);
    let note = "sub/source.md";

    assert_eq!(
        resolved_state(&index, note, 0),
        ResolveState::Resolved(path("sub/Shared.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 1),
        ResolveState::Resolved(path("RootOnly.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 2),
        ResolveState::Resolved(path("other/StemUnique.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 3),
        ResolveState::Resolved(path("other/file.md"))
    );
    assert_eq!(
        resolved_state(&index, note, 4),
        ResolveState::Resolved(path("x/folder/Target.md"))
    );
}

#[test]
fn normalisation_matches_encoding_case_separators_and_duplicate_heading_slugs() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    write(
        root,
        "Note.md",
        "\
# Note

[spaces](<my%20note.md>)
[backslash](folder\\Target.md)
[case](FOLDER/target.MD)
[anchor](folder/target.md#hello-world)
[duplicate](folder/target.md#title-1)
[last duplicate](folder/target.md#title-2)
[missing](folder/target.md#title-3)
",
    );
    write(root, "my note.md", "# My Note\n");
    write(
        root,
        "folder/target.md",
        "# Title\n## Title\n### Title\n## Hello, World!\n",
    );

    let index = NoteIndex::scan(root, true);

    assert_eq!(
        resolved_state(&index, "Note.md", 0),
        ResolveState::Resolved(path("my note.md"))
    );
    assert_eq!(
        resolved_state(&index, "Note.md", 1),
        ResolveState::Resolved(path("folder/target.md"))
    );
    assert_eq!(
        resolved_state(&index, "Note.md", 2),
        ResolveState::Resolved(path("folder/target.md"))
    );
    assert_eq!(
        resolved_state(&index, "Note.md", 3),
        ResolveState::Resolved(path("folder/target.md"))
    );
    assert_eq!(
        resolved_state(&index, "Note.md", 4),
        ResolveState::Resolved(path("folder/target.md"))
    );
    assert_eq!(
        resolved_state(&index, "Note.md", 5),
        ResolveState::Resolved(path("folder/target.md"))
    );
    assert_eq!(
        resolved_state(&index, "Note.md", 6),
        ResolveState::AnchorMissing(path("folder/target.md"))
    );

    let spaced = resolution(&index, "Note.md", 0);
    assert_eq!(spaced.target, "my note.md");
}

#[test]
fn disabling_wikilinks_leaves_them_plain_and_inline_links_still_index() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    write(
        root,
        "Home.md",
        "# Home\n\n[[Target]] and [target](Target.md)\n",
    );
    write(root, "Target.md", "# Target\n");

    let with_wikilinks = NoteIndex::scan(root, true);
    assert_eq!(
        with_wikilinks
            .outlinks(&path("Home.md"))
            .expect("links")
            .len(),
        2
    );

    let without = NoteIndex::scan(root, false);
    let links = without.outlinks(&path("Home.md")).expect("links");
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].target, "Target.md");
    assert_eq!(
        resolved_state(&without, "Home.md", 0),
        ResolveState::Resolved(path("Target.md"))
    );
}

#[test]
fn unresolved_creation_paths_preserve_case_and_use_source_relative_wikilinks() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    write(
        root,
        "sub/source.md",
        "# Source\n\n[a](Missing%20Note.md)\n[[New]]\n[[folder/Sub Note]]\n",
    );

    let index = NoteIndex::scan(root, true);
    let source = path("sub/source.md");

    assert_eq!(
        index.create_path(&source, 0).expect("standard target"),
        path("sub/Missing Note.md")
    );
    assert_eq!(
        index.create_path(&source, 1).expect("bare wikilink"),
        path("New.md")
    );
    assert_eq!(
        index.create_path(&source, 2).expect("path wikilink"),
        path("sub/folder/Sub Note.md")
    );

    let created = index.create_from_unresolved(&source, 0).expect("create");
    assert_eq!(created, root.join("sub/Missing Note.md"));
    assert!(created.exists());
    assert_eq!(fs::read_to_string(&created).expect("read"), "");

    let nested = index.create_from_unresolved(&source, 2).expect("create");
    assert_eq!(nested, root.join("sub/folder/Sub Note.md"));
    assert!(nested.exists());

    let rescanned = NoteIndex::scan(root, true);
    assert!(rescanned.note(Path::new("sub/Missing Note.md")).is_some());
    assert!(rescanned.note(Path::new("New.md")).is_none());
}

#[test]
fn creating_an_unresolved_note_uses_files_collision_suffixes() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    write(root, "index.md", "# Home\n\n[taken](taken.md)\n");
    let index = NoteIndex::scan(root, true);
    fs::write(root.join("taken.md"), "existing").expect("create racing note");

    let created = index
        .create_from_unresolved(&path("index.md"), 0)
        .expect("create");

    assert_eq!(created, root.join("taken.1.md"));
    assert!(created.exists());
    assert_eq!(
        fs::read_to_string(root.join("taken.md")).expect("read"),
        "existing"
    );
}

#[test]
fn creation_rejects_resolved_missing_and_escaping_links() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    write(
        root,
        "index.md",
        "# Home\n\n[ok](ok.md)\n[out](../out.md)\n",
    );
    write(root, "ok.md", "# OK\n");
    let index = NoteIndex::scan(root, true);

    assert!(matches!(
        index.create_path(&path("index.md"), 0),
        Err(naskah::links::LinkCreateError::NotUnresolved(0))
    ));
    assert!(matches!(
        index.create_path(&path("index.md"), 1),
        Err(naskah::links::LinkCreateError::OutsideVault)
    ));
    assert!(matches!(
        index.create_path(&path("index.md"), 9),
        Err(naskah::links::LinkCreateError::Missing(9))
    ));
    assert!(!root.parent().expect("parent").join("out.md").exists());
}

#[test]
fn incremental_refresh_matches_a_fresh_scan_after_edits_creates_and_removes() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path();
    write(
        root,
        "index.md",
        "# Index\n\n[[Old Title]]\n[gone](gone.md)\n",
    );
    write(root, "notes/Target.md", "# Old Title\n\n## Part\n");
    write(root, "notes/extra.md", "# Extra\n");
    let mut index = NoteIndex::scan(root, true);
    assert!(matches!(
        resolved_state(&index, "index.md", 0),
        ResolveState::Resolved(path) if path == Path::new("notes/Target.md")
    ));

    write(root, "notes/Target.md", "# New Title\n\n## Part\n");
    write(root, "created.md", "# Created\n\n[[New Title]]\n");
    fs::remove_file(root.join("notes/extra.md")).expect("remove note");
    index.refresh_paths(&[
        root.join("notes/Target.md"),
        root.join("created.md"),
        root.join("notes/extra.md"),
    ]);

    assert_eq!(index, NoteIndex::scan(root, true));
    assert_eq!(
        resolved_state(&index, "index.md", 0),
        ResolveState::Unresolved
    );
    assert!(matches!(
        resolved_state(&index, "created.md", 0),
        ResolveState::Resolved(path) if path == Path::new("notes/Target.md")
    ));
}
