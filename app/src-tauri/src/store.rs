//! All file I/O under `~/voice-dictate/`: history.jsonl, dictionary.txt, corrections.txt, cleanup_prompt.md.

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
        let needs_newline = fs::read(&path).map(|b| b.last().is_some_and(|c| *c != b'\n')).unwrap_or(false);
        let mut f = OpenOptions::new().create(true).append(true).open(&path).map_err(|e| e.to_string())?;
        if needs_newline {
            writeln!(f).map_err(|e| e.to_string())?;
        }
        writeln!(f, "{line}").map_err(|e| e.to_string())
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

    /// Mark one entry acknowledged (rewrites the file; legacy lines get their id written in).
    pub fn acknowledge(&self, id: &str) -> Result<(), String> {
        let path = self.file("history.jsonl");
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let legacy_line: Option<usize> = id.strip_prefix(LEGACY_PREFIX).and_then(|n| n.parse().ok());
        let mut found = false;
        let mut out = String::with_capacity(text.len() + 64);
        for (i, line) in text.lines().enumerate() {
            let mut replaced = None;
            if !found {
                if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(line) {
                    let line_id = v.get("id").and_then(|x| x.as_str()).unwrap_or("");
                    if line_id == id || (line_id.is_empty() && legacy_line == Some(i)) {
                        v["id"] = serde_json::Value::String(id.to_string());
                        v["acknowledged"] = serde_json::Value::Bool(true);
                        replaced = Some(serde_json::to_string(&v).map_err(|e| e.to_string())?);
                        found = true;
                    }
                }
            }
            out.push_str(replaced.as_deref().unwrap_or(line));
            out.push('\n');
        }
        if !found {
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

fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    let tmp = path.with_extension("tmp~");
    fs::write(&tmp, content).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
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
    let mut f = OpenOptions::new().create(true).append(true).open(path).map_err(|e| e.to_string())?;
    let sep = if !old.is_empty() && !old.ends_with('\n') { "\n" } else { "" };
    write!(f, "{sep}{}\n", new.join("\n")).map_err(|e| e.to_string())?;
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
}
