//! All file I/O under `~/voice-dictate/`: history.jsonl, dictionary.txt, corrections.txt, keep.txt,
//! cleanup_prompt.md. Rule files are rewritten whole through `write_atomic` (temp file + rename);
//! history lines are appended with one write each.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::cleanup::{content_lines, parse_corrections, parse_dictionary, DEFAULT_PROMPT};
use crate::engine::Change;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct HistoryEntry {
    pub id: String,
    pub ts: String,
    pub raw: String,
    pub text: String,
    pub mode: String,
    pub fallback: Option<String>,
    pub asr_ms: u32,
    pub clean_ms: u32,
    pub acknowledged: bool,
    pub changes: Vec<Change>,
    pub pasted: Option<String>,
    pub corrected: Option<String>,
    pub corrections: Option<Vec<String>>,
    pub terms: Option<Vec<String>>,
    /// Learn entries that took a rule back: correction pairs removed, as "wrong -> right".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed: Option<Vec<String>>,
    /// Learn entries: edits the user rejected, recorded as "heard -> written" ("for -> " for a
    /// removed word); the prompt asks the model to leave these words as spoken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept: Option<Vec<String>>,
    /// Learn entries: rejected edits the user forgot again (taken off `keep.txt`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unkept: Option<Vec<String>>,
    /// Dictated in pieces: this entry continues the one before it (joined when pasted).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub continued: bool,
}

/// The most rejected edits kept in `keep.txt` (and so in the prompt); the oldest drop off.
pub const MAX_KEPT: usize = 30;

/// "heard -> written" for a kept (rejected) edit; either side may be empty, not both.
pub fn kept_line(from: &str, to: &str) -> String {
    format!("{} -> {}", from.trim(), to.trim()).trim().to_string()
}

/// `keep.txt`: one "heard -> written" per line, `#` comments; unlike corrections either side may
/// be empty (a dropped word, an added one).
pub fn parse_kept(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let Some((from, to)) = line.split_once("->") else { continue };
        let pair = (from.trim().to_string(), to.trim().to_string());
        if (pair.0.is_empty() && pair.1.is_empty()) || out.contains(&pair) {
            continue;
        }
        out.push(pair);
    }
    out
}

/// Lines written by the Python server have no id; they get a stable one from their line number.
const LEGACY_PREFIX: &str = "legacy-";

#[derive(Clone)]
pub struct Store {
    data_dir: PathBuf,
}

impl Store {
    pub fn new(data_dir: PathBuf) -> Self {
        Store { data_dir }
    }

    /// `~/voice-dictate`
    pub fn default_dir() -> PathBuf {
        dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("voice-dictate")
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    fn file(&self, name: &str) -> PathBuf {
        self.data_dir.join(name)
    }

    // --- history ----------------------------------------------------------------------------------

    pub fn append_history(&self, entry: &HistoryEntry) -> Result<(), String> {
        fs::create_dir_all(&self.data_dir).map_err(|e| e.to_string())?;
        let mut entry = entry.clone();
        if entry.id.is_empty() {
            entry.id = new_id();
        }
        if entry.ts.is_empty() {
            entry.ts = now_rfc3339();
        }
        let line = serde_json::to_string(&entry).map_err(|e| e.to_string())?;
        let path = self.file("history.jsonl");
        let needs_newline = ends_without_newline(&path);
        let out = format!("{}{line}\n", if needs_newline { "\n" } else { "" });
        let mut f = OpenOptions::new().create(true).append(true).open(&path).map_err(|e| format!("history.jsonl: {e}"))?;
        // One write per line: a reader never sees half an entry.
        f.write_all(out.as_bytes()).map_err(|e| format!("history.jsonl: {e}"))
    }

    fn read_history(&self) -> Vec<HistoryEntry> {
        let text = fs::read_to_string(self.file("history.jsonl")).unwrap_or_default();
        text.lines()
            .enumerate()
            .filter_map(|(i, l)| {
                let mut e: HistoryEntry = serde_json::from_str(l).ok()?;
                if e.id.is_empty() {
                    e.id = format!("{LEGACY_PREFIX}{i}");
                }
                Some(e)
            })
            .collect()
    }

    /// Newest first.
    pub fn list_history(&self, limit: usize, offset: usize) -> Result<Vec<HistoryEntry>, String> {
        Ok(self.read_history().into_iter().rev().skip(offset).take(limit).collect())
    }

    pub fn last_history(&self) -> Option<HistoryEntry> {
        self.read_history().into_iter().rev().find(|e| e.mode != "learn")
    }

    pub fn get_history(&self, id: &str) -> Option<HistoryEntry> {
        self.read_history().into_iter().find(|e| e.id == id)
    }

    /// Removes the entries with these ids (rewrites the file; legacy lines get their id written
    /// in). Returns how many were removed.
    pub fn delete_history(&self, ids: &[String]) -> Result<usize, String> {
        let all = self.read_history();
        let kept: Vec<&HistoryEntry> = all.iter().filter(|e| !ids.contains(&e.id)).collect();
        let removed = all.len() - kept.len();
        if removed == 0 {
            return Ok(0);
        }
        let mut out = String::new();
        for e in kept {
            out.push_str(&serde_json::to_string(e).map_err(|e| e.to_string())?);
            out.push('\n');
        }
        self.write_history_file(&out)?;
        Ok(removed)
    }

    /// Empties the history. The file stays, so the app's watchers keep working.
    pub fn clear_history(&self) -> Result<usize, String> {
        let n = self.read_history().len();
        self.write_history_file("")?;
        Ok(n)
    }

    /// Atomic replace of history.jsonl (temp file, then rename), so a crash never leaves half a file.
    fn write_history_file(&self, text: &str) -> Result<(), String> {
        fs::create_dir_all(&self.data_dir).map_err(|e| e.to_string())?;
        let tmp = self.file("history.jsonl.tmp");
        fs::write(&tmp, text).map_err(|e| format!("history.jsonl: {e}"))?;
        fs::rename(&tmp, self.file("history.jsonl")).map_err(|e| format!("history.jsonl: {e}"))
    }

    /// Mark one entry acknowledged (rewrites the file; legacy lines get their id written in).
    pub fn acknowledge(&self, id: &str) -> Result<(), String> {
        self.update_history(id, |v| v["acknowledged"] = serde_json::Value::Bool(true))
    }

    /// The last dictation was pasted again as spoken: the line now says what was pasted, with
    /// `mode: "raw"` and `fallback: "user"` (the user rejected the cleanup).
    pub fn mark_spoken(&self, id: &str, text: &str, changes: &[Change]) -> Result<HistoryEntry, String> {
        let changes = serde_json::to_value(changes).map_err(|e| e.to_string())?;
        self.update_history(id, |v| {
            v["text"] = serde_json::Value::String(text.to_string());
            v["mode"] = serde_json::Value::String("raw".into());
            v["fallback"] = serde_json::Value::String("user".into());
            v["acknowledged"] = serde_json::Value::Bool(true);
            v["changes"] = changes;
        })?;
        self.get_history(id).ok_or_else(|| format!("no history entry {id}"))
    }

    /// Edit one line of history.jsonl in place (atomic rewrite); legacy lines get their id written in.
    fn update_history(&self, id: &str, edit: impl FnOnce(&mut serde_json::Value)) -> Result<(), String> {
        let path = self.file("history.jsonl");
        let text = fs::read_to_string(&path).map_err(|e| format!("history.jsonl: {e}"))?;
        let legacy_line: Option<usize> = id.strip_prefix(LEGACY_PREFIX).and_then(|n| n.parse().ok());
        let mut edit = Some(edit);
        let mut out = String::with_capacity(text.len() + 64);
        for (i, line) in text.lines().enumerate() {
            let mut replaced = None;
            if edit.is_some() {
                if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(line) {
                    let line_id = v.get("id").and_then(|x| x.as_str()).unwrap_or("");
                    if line_id == id || (line_id.is_empty() && legacy_line == Some(i)) {
                        v["id"] = serde_json::Value::String(id.to_string());
                        if let Some(f) = edit.take() {
                            f(&mut v);
                        }
                        replaced = Some(serde_json::to_string(&v).map_err(|e| e.to_string())?);
                    }
                }
            }
            out.push_str(replaced.as_deref().unwrap_or(line));
            out.push('\n');
        }
        if edit.is_some() {
            return Err(format!("no history entry {id}"));
        }
        write_atomic(&path, &out)
    }

    // --- dictionary and corrections -------------------------------------------------------------

    pub fn get_dictionary(&self) -> Result<Vec<String>, String> {
        Ok(parse_dictionary(&fs::read_to_string(self.file("dictionary.txt")).unwrap_or_default()))
    }

    pub fn set_dictionary(&self, terms: &[String]) -> Result<(), String> {
        self.rewrite_keeping_header("dictionary.txt", terms)
    }

    pub fn get_corrections(&self) -> Result<Vec<(String, String)>, String> {
        Ok(parse_corrections(&fs::read_to_string(self.file("corrections.txt")).unwrap_or_default()))
    }

    pub fn set_corrections(&self, pairs: &[(String, String)]) -> Result<(), String> {
        let lines: Vec<String> = pairs.iter().map(|(w, r)| format!("{} -> {}", w.trim(), r.trim())).collect();
        self.rewrite_keeping_header("corrections.txt", &lines)
    }

    /// Append terms not already listed; returns what was added.
    pub fn add_dictionary(&self, terms: &[String]) -> Result<Vec<String>, String> {
        append_unique(&self.file("dictionary.txt"), terms)
    }

    /// Append pairs not already listed; returns the added lines as "wrong -> right".
    pub fn add_corrections(&self, pairs: &[(String, String)]) -> Result<Vec<String>, String> {
        let existing = self.get_corrections()?;
        let lines: Vec<String> =
            pairs.iter().filter(|p| !existing.contains(p)).map(|(w, r)| format!("{w} -> {r}")).collect();
        append_unique(&self.file("corrections.txt"), &lines)
    }

    /// Take one pair out of corrections.txt; every other line, comments included, stays as it was.
    /// Returns false when the pair was not there.
    pub fn remove_correction(&self, wrong: &str, right: &str) -> Result<bool, String> {
        let target = (wrong.trim().to_string(), right.trim().to_string());
        self.remove_lines("corrections.txt", |line| parse_corrections(line).first() == Some(&target))
    }

    // --- rejected edits (keep.txt) ----------------------------------------------------------------

    pub fn get_kept(&self) -> Result<Vec<(String, String)>, String> {
        Ok(parse_kept(&fs::read_to_string(self.file("keep.txt")).unwrap_or_default()))
    }

    /// Record a rejected edit; returns false when it was already there. Holds at most `MAX_KEPT`
    /// (the oldest go first).
    pub fn add_kept(&self, from: &str, to: &str) -> Result<bool, String> {
        let pair = (from.trim().to_string(), to.trim().to_string());
        if pair.0.is_empty() && pair.1.is_empty() {
            return Err("nothing to keep: the edit is empty".into());
        }
        let mut kept = self.get_kept()?;
        if kept.contains(&pair) {
            return Ok(false);
        }
        kept.push(pair);
        let skip = kept.len().saturating_sub(MAX_KEPT);
        let lines: Vec<String> = kept[skip..].iter().map(|(f, t)| kept_line(f, t)).collect();
        self.write_with_header("keep.txt", KEEP_HEADER, &lines)?;
        Ok(true)
    }

    pub fn remove_kept(&self, from: &str, to: &str) -> Result<bool, String> {
        let target = (from.trim().to_string(), to.trim().to_string());
        self.remove_lines("keep.txt", |line| parse_kept(line).first() == Some(&target))
    }

    /// Rewrite a rule file without the lines `matches` picks; false when none matched.
    fn remove_lines(&self, name: &str, matches: impl Fn(&str) -> bool) -> Result<bool, String> {
        let path = self.file(name);
        let old = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(format!("{name}: {e}")),
        };
        let kept: Vec<&str> = old.lines().filter(|l| !matches(l)).collect();
        if kept.len() == old.lines().count() {
            return Ok(false);
        }
        let mut out = kept.join("\n");
        if !out.is_empty() {
            out.push('\n');
        }
        write_atomic(&path, &out)?;
        Ok(true)
    }

    /// Write `lines` under the file's existing leading comment block, or under `header` when the
    /// file has none.
    fn write_with_header(&self, name: &str, header: &str, lines: &[String]) -> Result<(), String> {
        let old = fs::read_to_string(self.file(name)).unwrap_or_default();
        if old.trim_start().starts_with('#') {
            return self.rewrite_keeping_header(name, lines);
        }
        fs::create_dir_all(&self.data_dir).map_err(|e| format!("{name}: {e}"))?;
        let mut out = header.to_string();
        for l in lines {
            out.push_str(l);
            out.push('\n');
        }
        write_atomic(&self.file(name), &out)
    }

    /// Keep the leading `#` comment block of the file, replace everything after it.
    fn rewrite_keeping_header(&self, name: &str, lines: &[String]) -> Result<(), String> {
        fs::create_dir_all(&self.data_dir).map_err(|e| e.to_string())?;
        let path = self.file(name);
        let old = fs::read_to_string(&path).unwrap_or_default();
        let mut out: String = old.lines().take_while(|l| l.trim_start().starts_with('#')).map(|l| format!("{l}\n")).collect();
        for l in lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
            out.push_str(l);
            out.push('\n');
        }
        write_atomic(&path, &out)
    }

    // --- prompt -----------------------------------------------------------------------------------

    /// `cleanup_prompt.md`; on first run seeded from the Python install's `cleanup_prompt.txt`, else the default.
    pub fn get_prompt(&self) -> Result<String, String> {
        let md = self.file("cleanup_prompt.md");
        if let Ok(text) = fs::read_to_string(&md) {
            return Ok(text);
        }
        let seed = fs::read_to_string(self.file("cleanup_prompt.txt")).unwrap_or_else(|_| DEFAULT_PROMPT.to_string());
        self.set_prompt(&seed)?;
        Ok(seed)
    }

    pub fn set_prompt(&self, markdown: &str) -> Result<(), String> {
        fs::create_dir_all(&self.data_dir).map_err(|e| e.to_string())?;
        write_atomic(&self.file("cleanup_prompt.md"), markdown)
    }
}

const KEEP_HEADER: &str = "# Edits you rejected from the Board (\"That edit was wrong\"): heard -> written.\n\
# The cleanup is asked to leave these words as spoken. Dixi keeps the latest 30.\n";

/// The file's last byte is not a line break (a line cut short by a crash). Reads only that byte:
/// history grows with every dictation.
fn ends_without_newline(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let mut last = [0u8; 1];
    fs::File::open(path)
        .and_then(|mut f| f.seek(SeekFrom::End(-1)).and_then(|_| f.read_exact(&mut last)))
        .is_ok_and(|()| last[0] != b'\n')
}

/// Write to a temp file beside `path`, flush it to disk, then rename over `path`: a crash leaves
/// either the old file or the new one, never half of each.
fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
    let tmp = path.with_extension("tmp~");
    let mut f = fs::File::create(&tmp).map_err(|e| format!("{name}: {e}"))?;
    f.write_all(content.as_bytes()).and_then(|()| f.sync_all()).map_err(|e| format!("{name}: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| format!("{name}: {e}"))
}

/// Append lines not already present (comments ignored). Returns what was added.
fn append_unique(path: &Path, lines: &[String]) -> Result<Vec<String>, String> {
    let old = fs::read_to_string(path).unwrap_or_default();
    let existing = content_lines(&old);
    let mut new: Vec<String> = Vec::new();
    for l in lines.iter().map(|l| l.trim().to_string()) {
        if !l.is_empty() && !existing.contains(&l) && !new.contains(&l) {
            new.push(l);
        }
    }
    if new.is_empty() {
        return Ok(new);
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let sep = if !old.is_empty() && !old.ends_with('\n') { "\n" } else { "" };
    write_atomic(path, &format!("{old}{sep}{}\n", new.join("\n")))?;
    Ok(new)
}

pub fn new_id() -> String {
    ulid::Ulid::new().to_string()
}

/// RFC 3339 in local time, seconds precision.
pub fn now_rfc3339() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("vd-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Store::new(dir)
    }

    #[test]
    fn history_roundtrip_legacy_and_acknowledge() {
        let s = tmp("hist");
        fs::write(
            s.file("history.jsonl"),
            "{\"ts\": \"2026-12-13T20:11:36\", \"raw\": \"a\", \"text\": \"A.\", \"mode\": \"raw\", \"fallback\": null, \"asr_secs\": 0.17}",
        )
        .unwrap();
        s.append_history(&HistoryEntry { raw: "b".into(), text: "B.".into(), mode: "clean".into(), ..Default::default() }).unwrap();
        let all = s.list_history(10, 0).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].text, "B.");
        assert_eq!(all[0].id.len(), 26);
        assert_eq!(all[1].id, "legacy-0");
        s.acknowledge("legacy-0").unwrap();
        s.acknowledge(&all[0].id).unwrap();
        let all = s.list_history(10, 0).unwrap();
        assert!(all.iter().all(|e| e.acknowledged));
        assert_eq!(all[1].id, "legacy-0");
        assert!(s.acknowledge("nope").is_err());
        assert_eq!(s.list_history(1, 1).unwrap()[0].text, "A.");
        fs::remove_dir_all(s.data_dir()).unwrap();
    }

    #[test]
    fn rules_files() {
        let s = tmp("rules");
        fs::write(s.file("corrections.txt"), "# header\n# two\nold -> new").unwrap();
        assert_eq!(s.add_corrections(&[("old".into(), "new".into()), ("x".into(), "y".into())]).unwrap(), vec!["x -> y"]);
        assert_eq!(s.get_corrections().unwrap().len(), 2);
        s.set_corrections(&[("a".into(), "b".into())]).unwrap();
        assert_eq!(fs::read_to_string(s.file("corrections.txt")).unwrap(), "# header\n# two\na -> b\n");
        assert_eq!(s.add_dictionary(&["Claude".into(), "Claude".into()]).unwrap(), vec!["Claude"]);
        assert!(s.add_dictionary(&["Claude".into()]).unwrap().is_empty());
        assert_eq!(s.get_dictionary().unwrap(), vec!["Claude"]);
        assert!(s.get_prompt().unwrap().starts_with("You are a transcript cleanup engine"));
        fs::remove_dir_all(s.data_dir()).unwrap();
    }

    #[test]
    fn remove_correction_keeps_other_lines_and_comments() {
        let s = tmp("unlearn");
        fs::write(s.file("corrections.txt"), "# header\nOkay -> Ok\n# a note\nTyrone the Gun -> Tiran Dagan # learned\nherder -> Herdr").unwrap();
        assert!(s.remove_correction(" Tyrone the Gun", "Tiran Dagan ").unwrap());
        assert_eq!(fs::read_to_string(s.file("corrections.txt")).unwrap(), "# header\nOkay -> Ok\n# a note\nherder -> Herdr\n");
        assert!(!s.remove_correction("Tyrone the Gun", "Tiran Dagan").unwrap());
        // Case matters: "okay -> Ok" is not the listed pair.
        assert!(!s.remove_correction("okay", "Ok").unwrap());
        assert!(!s.file("corrections.tmp~").exists());
        let empty = tmp("unlearn-missing");
        assert!(!empty.remove_correction("a", "b").unwrap());
        fs::remove_dir_all(s.data_dir()).unwrap();
        fs::remove_dir_all(empty.data_dir()).unwrap();
    }

    #[test]
    fn kept_edits_are_bounded_and_removable() {
        let s = tmp("kept");
        assert!(s.add_kept("for", "").unwrap());
        assert!(!s.add_kept(" for ", "").unwrap());
        assert!(s.add_kept("Tyrone", "Tiran").unwrap());
        assert!(s.add_kept("", "please").unwrap());
        assert!(s.add_kept("", "").is_err());
        assert_eq!(
            s.get_kept().unwrap(),
            vec![("for".to_string(), String::new()), ("Tyrone".into(), "Tiran".into()), (String::new(), "please".into())]
        );
        let text = fs::read_to_string(s.file("keep.txt")).unwrap();
        assert!(text.starts_with("# Edits you rejected"), "{text}");
        assert!(text.contains("\nfor ->\n") && text.contains("\n-> please\n"), "{text}");
        assert!(s.remove_kept("Tyrone", "Tiran").unwrap());
        assert!(!s.remove_kept("Tyrone", "Tiran").unwrap());
        assert_eq!(s.get_kept().unwrap().len(), 2);
        for i in 0..MAX_KEPT + 5 {
            s.add_kept(&format!("w{i}"), "").unwrap();
        }
        let kept = s.get_kept().unwrap();
        assert_eq!(kept.len(), MAX_KEPT);
        assert_eq!(kept.last().unwrap().0, format!("w{}", MAX_KEPT + 4));
        assert!(fs::read_to_string(s.file("keep.txt")).unwrap().starts_with("# Edits you rejected"));
        fs::remove_dir_all(s.data_dir()).unwrap();
    }

    #[test]
    fn parses_kept_lines() {
        assert_eq!(
            parse_kept("# c\nfor ->\n-> so\n->\nno arrow\nTyrone -> Tiran # why\nfor ->"),
            vec![("for".into(), String::new()), (String::new(), "so".into()), ("Tyrone".into(), "Tiran".into())]
        );
        assert_eq!(kept_line(" for ", ""), "for ->");
        assert_eq!(kept_line("", "so"), "-> so");
    }

    #[test]
    fn mark_spoken_rewrites_the_line() {
        let s = tmp("spoken");
        s.append_history(&HistoryEntry { id: "A".into(), raw: "fix it once and for all".into(), text: "Fix it once and all.".into(), mode: "clean".into(), ..Default::default() }).unwrap();
        s.append_history(&HistoryEntry { id: "B".into(), raw: "b".into(), text: "B.".into(), mode: "clean".into(), ..Default::default() }).unwrap();
        let e = s.mark_spoken("A", "fix it once and for all", &[]).unwrap();
        assert_eq!((e.text.as_str(), e.mode.as_str(), e.fallback.as_deref(), e.acknowledged), ("fix it once and for all", "raw", Some("user"), true));
        assert_eq!(s.get_history("B").unwrap().text, "B.");
        assert!(s.mark_spoken("nope", "x", &[]).is_err());
        // New optional fields stay off ordinary lines.
        let text = fs::read_to_string(s.file("history.jsonl")).unwrap();
        assert!(!text.contains("removed") && !text.contains("kept"), "{text}");
        fs::remove_dir_all(s.data_dir()).unwrap();
    }
}
