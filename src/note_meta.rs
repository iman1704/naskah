//! Note metadata parsed from a note's front matter and body.
//!
//! The browser shows a note's front-matter description and the footer shows
//! its word count and reading time. This module parses those values and keeps
//! the parsed metadata in a process-local cache keyed by path.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Words per minute used to estimate reading time.
const WORDS_PER_MINUTE: usize = 200;

/// Metadata parsed from one markdown note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteMeta {
    /// Normalized one-line front-matter `description`, when present.
    pub description: Option<String>,
    /// Whitespace-separated word count of the body after front matter.
    pub words: usize,
}

impl NoteMeta {
    /// Reading time in whole minutes: `ceil(words / 200)`.
    pub fn reading_minutes(&self) -> usize {
        self.words.div_ceil(WORDS_PER_MINUTE)
    }
}

/// Parse only a note's front-matter description, without counting body words.
///
/// Front matter starts on a `---` line at the top of the file and ends at the
/// next `---` or `...` line. The block is parsed as YAML and only a top-level
/// string `description` is used; malformed or missing front matter means no
/// description.
pub fn parse_description(text: &str) -> Option<String> {
    let (front_matter, _) = split_front_matter(text);
    front_matter.and_then(description_from_yaml)
}

/// Parse a note's front matter description and body word count.
///
/// The description follows [`parse_description`]; the body after a valid
/// front-matter block supplies the word count.
pub fn parse(text: &str) -> NoteMeta {
    let description = parse_description(text);
    let (_, body) = split_front_matter(text);
    NoteMeta {
        description,
        words: body.split_whitespace().count(),
    }
}

/// Format a word count for display: exact below 1000, `k` above it.
pub fn word_count_label(words: usize) -> String {
    let word = if words == 1 { "word" } else { "words" };
    format!("{} {word}", format_count(words))
}

/// Format reading minutes for display.
pub fn reading_time_label(minutes: usize) -> String {
    format!("{minutes} min")
}

fn format_count(count: usize) -> String {
    if count < 1000 {
        return count.to_string();
    }
    let thousands = format!("{:.1}", count as f64 / 1000.0);
    let thousands = thousands.strip_suffix(".0").unwrap_or(&thousands);
    format!("{thousands}k")
}

fn split_front_matter(text: &str) -> (Option<&str>, &str) {
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return (None, text);
    };
    if strip_line_ending(first) != "---" {
        return (None, text);
    }

    let start = first.len();
    let mut cursor = start;
    for line in lines {
        let content = strip_line_ending(line);
        let end = cursor + line.len();
        if content == "---" || content == "..." {
            return (Some(&text[start..cursor]), &text[end..]);
        }
        cursor = end;
    }

    (None, text)
}

fn strip_line_ending(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

fn description_from_yaml(yaml: &str) -> Option<String> {
    let value: serde_yaml::Value = serde_yaml::from_str(yaml).ok()?;
    let description = value.get("description")?.as_str()?;
    let normalized = description.split_whitespace().collect::<Vec<_>>().join(" ");
    (!normalized.is_empty()).then_some(normalized)
}

/// File stamp deciding whether cached metadata is still current.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

impl Stamp {
    fn read(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        if !metadata.is_file() {
            return None;
        }
        Some(Self {
            modified: metadata.modified().ok(),
            len: metadata.len(),
        })
    }
}

#[derive(Debug)]
struct Cached {
    stamp: Stamp,
    meta: NoteMeta,
}

/// Process-local cache of note metadata, keyed by path.
#[derive(Debug, Default)]
pub struct NoteMetaCache {
    entries: HashMap<PathBuf, Cached>,
}

impl NoteMetaCache {
    /// Create an empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the metadata for `path`.
    ///
    /// Cached metadata is reused while the file's modification time and
    /// length are unchanged. A new or changed file is read and parsed now; a
    /// missing or unreadable file is a miss with no cached entry.
    pub fn get(&mut self, path: &Path) -> Option<&NoteMeta> {
        let Some(stamp) = Stamp::read(path) else {
            self.entries.remove(path);
            return None;
        };
        let hit = self
            .entries
            .get(path)
            .is_some_and(|cached| cached.stamp == stamp);
        if !hit {
            let Ok(text) = fs::read_to_string(path) else {
                self.entries.remove(path);
                return None;
            };
            self.entries.insert(
                path.to_path_buf(),
                Cached {
                    stamp,
                    meta: parse(&text),
                },
            );
        }
        self.entries.get(path).map(|cached| &cached.meta)
    }

    /// Insert metadata loaded off the current thread. Re-stamps the file so
    /// a later `get` re-reads it when it changed in the meantime; a file that
    /// vanished is not cached.
    pub fn insert_loaded(&mut self, path: PathBuf, meta: Option<NoteMeta>) {
        let Some(meta) = meta else {
            self.entries.remove(&path);
            return;
        };
        let Some(stamp) = Stamp::read(&path) else {
            self.entries.remove(&path);
            return;
        };
        self.entries.insert(path, Cached { stamp, meta });
    }

    /// Return metadata already loaded for `path` without touching the disk.
    pub fn cached(&self, path: &Path) -> Option<&NoteMeta> {
        self.entries.get(path).map(|cached| &cached.meta)
    }

    /// Drop cached metadata for `path` so the next [`Self::get`] re-reads it.
    pub fn invalidate(&mut self, path: &Path) {
        self.entries.remove(path);
    }

    /// Drop every cached path for which `keep` returns `false`.
    pub fn retain(&mut self, mut keep: impl FnMut(&Path) -> bool) {
        self.entries.retain(|path, _| keep(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::FileTimes;
    use std::io::Write;
    use std::time::Duration;

    #[test]
    fn parses_and_normalizes_a_description() {
        let meta = parse("---\ndescription: Guidelines for agents\n---\none two three\n");
        assert_eq!(meta.description.as_deref(), Some("Guidelines for agents"));
        assert_eq!(meta.words, 3);
    }

    #[test]
    fn accepts_quoted_and_multiline_descriptions() {
        let meta = parse("---\ndescription: \"quoted: value\"\n---\n");
        assert_eq!(meta.description.as_deref(), Some("quoted: value"));

        let meta = parse("---\ndescription: |\n  first   line\n  second line\n---\n");
        assert_eq!(meta.description.as_deref(), Some("first line second line"));
    }

    #[test]
    fn accepts_a_dots_closing_delimiter() {
        let meta = parse("---\ndescription: hello\n...\nbody\n");
        assert_eq!(meta.description.as_deref(), Some("hello"));
        assert_eq!(meta.words, 1);
    }

    #[test]
    fn a_missing_block_or_key_means_no_description() {
        let meta = parse("# Heading\n\nA paragraph.\n");
        assert_eq!(meta.description, None);

        let meta = parse("---\ntitle: only a title\n---\nbody\n");
        assert_eq!(meta.description, None);
    }

    #[test]
    fn non_string_malformed_and_unterminated_front_matter_are_ignored() {
        let meta = parse("---\ndescription: 42\n---\nbody\n");
        assert_eq!(meta.description, None);

        let meta = parse("---\ndescription: [unclosed\n---\nbody\n");
        assert_eq!(meta.description, None);

        let meta = parse("---\ndescription: never closed\n");
        assert_eq!(meta.description, None);
        assert_eq!(meta.words, 4);
    }

    #[test]
    fn parse_description_reads_only_front_matter() {
        assert_eq!(
            parse_description("---\ndescription: \"  spaced:   value  \"\n---\nbody words\n")
                .as_deref(),
            Some("spaced: value")
        );
        assert_eq!(
            parse_description("---\ndescription: |\n  first\n  second\n...\nbody\n").as_deref(),
            Some("first second")
        );
        assert_eq!(
            parse_description("---\ndescription: hello\n---\n"),
            Some("hello".to_owned())
        );
        assert_eq!(
            parse_description("# Heading\n\ndescription: body text\n"),
            None
        );
        assert_eq!(parse_description("---\ndescription: 42\n---\nbody\n"), None);
        assert_eq!(
            parse_description("---\ndescription: [unclosed\n---\nbody\n"),
            None
        );
        assert_eq!(parse_description("---\ndescription: never closed\n"), None);
        assert_eq!(parse_description("---\ndescription: \"   \"\n---\n"), None);
    }

    #[test]
    fn counts_words_from_the_body_after_front_matter() {
        let meta = parse("---\ndescription: many words in the block\n---\n**bold** _italic_\n");
        assert_eq!(meta.words, 2);

        assert_eq!(parse("").words, 0);
        assert_eq!(parse("one").words, 1);
        assert_eq!(parse("one two three").words, 3);
    }

    #[test]
    fn reading_time_rounds_up_at_two_hundred_words_per_minute() {
        assert_eq!(parse("").reading_minutes(), 0);
        assert_eq!(parse("one").reading_minutes(), 1);
        assert_eq!(parse(&"word ".repeat(200)).reading_minutes(), 1);
        assert_eq!(parse(&"word ".repeat(201)).reading_minutes(), 2);
    }

    #[test]
    fn labels_use_singular_words_and_compact_thousands() {
        assert_eq!(word_count_label(0), "0 words");
        assert_eq!(word_count_label(1), "1 word");
        assert_eq!(word_count_label(999), "999 words");
        assert_eq!(word_count_label(1000), "1k words");
        assert_eq!(word_count_label(1200), "1.2k words");
        assert_eq!(word_count_label(2000), "2k words");
        assert_eq!(reading_time_label(0), "0 min");
        assert_eq!(reading_time_label(1), "1 min");
        assert_eq!(reading_time_label(6), "6 min");
    }

    fn write_note(path: &Path, description: &str) -> SystemTime {
        fs::write(
            path,
            format!("---\ndescription: {description}\n---\nbody\n"),
        )
        .expect("write note");
        fs::metadata(path)
            .expect("stat note")
            .modified()
            .expect("mtime")
    }

    fn set_mtime(path: &Path, time: SystemTime) {
        let file = fs::File::options()
            .write(true)
            .open(path)
            .expect("open note");
        file.set_times(FileTimes::new().set_modified(time))
            .expect("set mtime");
    }

    #[test]
    fn unchanged_stamp_is_a_cache_hit() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("note.md");
        let stamp = write_note(&path, "First");
        let mut cache = NoteMetaCache::new();
        assert_eq!(
            cache
                .get(&path)
                .and_then(|meta| meta.description.as_deref()),
            Some("First")
        );

        fs::write(&path, "---\ndescription: Other\n---\nbody\n").expect("rewrite note");
        set_mtime(&path, stamp);
        assert_eq!(
            cache
                .get(&path)
                .and_then(|meta| meta.description.as_deref()),
            Some("First")
        );
    }

    #[test]
    fn changed_stamp_invalidates_the_cache() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("note.md");
        let stamp = write_note(&path, "First");
        let mut cache = NoteMetaCache::new();
        cache.get(&path);

        fs::write(&path, "---\ndescription: Second\n---\nbody\n").expect("rewrite note");
        set_mtime(&path, stamp + Duration::from_secs(1));
        assert_eq!(
            cache
                .get(&path)
                .and_then(|meta| meta.description.as_deref()),
            Some("Second")
        );
    }

    #[test]
    fn invalidate_forces_the_next_get_to_reread() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("note.md");
        let stamp = write_note(&path, "First");
        let mut cache = NoteMetaCache::new();
        cache.get(&path);

        fs::write(&path, "---\ndescription: Second\n---\nbody\n").expect("rewrite note");
        set_mtime(&path, stamp);
        cache.invalidate(&path);
        assert!(cache.cached(&path).is_none());
        assert_eq!(
            cache
                .get(&path)
                .and_then(|meta| meta.description.as_deref()),
            Some("Second")
        );
    }

    #[test]
    fn unreadable_paths_are_misses_and_pruned_paths_are_dropped() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("note.md");
        write_note(&path, "Kept");
        let mut cache = NoteMetaCache::new();
        cache.get(&path);
        assert!(cache.cached(&path).is_some());
        assert!(cache.get(&temp.path().join("missing.md")).is_none());

        cache.retain(|cached| cached != path.as_path());
        assert!(cache.cached(&path).is_none());
        assert!(cache.get(&path).is_some());
    }

    #[test]
    fn missing_paths_remove_a_stale_cache_entry() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("note.md");
        write_note(&path, "Gone");
        let mut cache = NoteMetaCache::new();
        cache.get(&path);
        fs::remove_file(&path).expect("remove note");
        assert!(cache.get(&path).is_none());
        assert!(cache.cached(&path).is_none());
    }

    #[test]
    fn a_read_failure_is_not_cached() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("note.md");
        let mut file = fs::File::create(&path).expect("create note");
        file.write_all(b"\xff\xfe").expect("write invalid utf8");
        let mut cache = NoteMetaCache::new();
        assert!(cache.get(&path).is_none());
        assert!(cache.cached(&path).is_none());
    }
}
