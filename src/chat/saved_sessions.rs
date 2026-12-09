use crate::engine::session::{kind_from_header, SessionKind};
use crate::{ui::messages::Ui, Result};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError},
    Arc, Mutex, OnceLock,
};
use std::time::{Duration, Instant, SystemTime};

pub(crate) struct SessionInfo {
    pub(crate) kind: SessionKind,
    pub(crate) path: PathBuf,
    pub(crate) title: String,
    pub(crate) modified: SystemTime,
}

fn session_dir(_cwd: &Path) -> Result<PathBuf> {
    Ok(crate::paths::home()?.join("sessions"))
}

pub(crate) fn list(cwd: &Path) -> Result<Vec<SessionInfo>> {
    list_cancelled(cwd, &AtomicBool::new(false))
}

fn list_cancelled(cwd: &Path, cancelled: &AtomicBool) -> Result<Vec<SessionInfo>> {
    list_in_dir_cancelled(cwd, &session_dir(cwd)?, cancelled)
}

/// Scan on a worker only for full-screen /sessions and /continue. No second
/// session index: Hibiscus's files and the same disposable display cache are used.
pub(crate) struct Scan {
    receiver: Receiver<Result<Vec<SessionInfo>>>,
    cancelled: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Scan {
    pub(crate) fn start(cwd: PathBuf) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancelled);
        let (sender, receiver) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let result = list_cancelled(&cwd, &stop);
            if !stop.load(Ordering::Relaxed) {
                let _ = sender.send(result);
            }
        });
        Self {
            receiver,
            cancelled,
            worker: Some(worker),
        }
    }
    pub(crate) fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> std::result::Result<Result<Vec<SessionInfo>>, RecvTimeoutError> {
        self.receiver.recv_timeout(timeout)
    }
}
impl Drop for Scan {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            if worker.is_finished() {
                let _ = worker.join();
            }
            // Otherwise detach. It checks cancellation on each record and the
            // next operation never reuses this result or waits for the worker.
        }
    }
}

type SessionDisplay = (String, SessionKind);

// Disposable, process-local presentation cache. Hibiscus's files remain authoritative.
// Include inode and ctime as well as size/mtime: equal-size edits, replacements
// and restored mtimes must not silently reuse an old title.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}
impl Stamp {
    #[cfg(unix)]
    fn of(meta: &fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            device: meta.dev(),
            inode: meta.ino(),
            size: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        }
    }
    // shortcut: Windows has no stable file ID in std yet, so a replaced file of
    // the same size and times reuses the cached title until the next change.
    #[cfg(windows)]
    fn of(meta: &fs::Metadata) -> Self {
        use std::os::windows::fs::MetadataExt;
        Self {
            device: 0,
            inode: 0,
            size: meta.len(),
            modified: (meta.last_write_time() as i64, 0),
            changed: (meta.creation_time() as i64, 0),
        }
    }
}
#[derive(Default)]
struct SessionCache {
    scope: Option<(PathBuf, PathBuf)>,
    entries: HashMap<PathBuf, (Stamp, Instant, Option<SessionDisplay>)>,
    #[cfg(test)]
    scans: usize,
}

#[cfg(test)]
fn list_in_dir(cwd: &Path, dir: &Path) -> Result<Vec<SessionInfo>> {
    list_in_dir_cancelled(cwd, dir, &AtomicBool::new(false))
}

fn list_in_dir_cancelled(
    cwd: &Path,
    dir: &Path,
    cancelled: &AtomicBool,
) -> Result<Vec<SessionInfo>> {
    static CACHE: OnceLock<Mutex<SessionCache>> = OnceLock::new();
    CACHE
        .get_or_init(|| Mutex::new(SessionCache::default()))
        .lock()
        .map_err(|_| "session display cache unavailable")?
        .list_cancelled(cwd, dir, cancelled)
}

impl SessionCache {
    #[cfg(test)]
    fn list(&mut self, cwd: &Path, dir: &Path) -> Result<Vec<SessionInfo>> {
        self.list_cancelled(cwd, dir, &AtomicBool::new(false))
    }
    fn list_cancelled(
        &mut self,
        cwd: &Path,
        dir: &Path,
        cancelled: &AtomicBool,
    ) -> Result<Vec<SessionInfo>> {
        let scope = (
            cwd.to_path_buf(),
            dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf()),
        );
        if self.scope.as_ref() != Some(&scope) {
            self.entries.clear();
            self.scope = Some(scope);
        }
        let mut seen = HashSet::new();
        let mut sessions = Vec::new();
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.entries.clear();
                return Ok(sessions);
            }
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            if cancelled.load(Ordering::Relaxed) {
                return Err("session scan cancelled".into());
            }
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_none_or(|ext| ext != "jsonl") || !entry.file_type()?.is_file() {
                continue;
            }
            // List only sessions with a valid header for this workspace, even when
            // the session directory is shared by multiple projects.
            let meta = entry.metadata()?;
            let stamp = Stamp::of(&meta);
            seen.insert(path.clone());
            // Periodic rescanning bounds staleness on coarse-timestamp filesystems.
            let title = match self.entries.get(&path).filter(|(old, checked, _)| {
                *old == stamp && checked.elapsed() < Duration::from_secs(30)
            }) {
                Some((_, _, title)) => title.clone(),
                None => {
                    #[cfg(test)]
                    {
                        self.scans += 1;
                    }
                    let title = inspect(&path, cwd, cancelled)?;
                    // Don't cache a file observed changing during the scan. Bound
                    // cache memory independently of how many sessions Runtime retains.
                    if path
                        .metadata()
                        .is_ok_and(|after| Stamp::of(&after) == stamp)
                        && (self.entries.len() < 1024 || self.entries.contains_key(&path))
                        && title.as_ref().is_none_or(|(s, _)| s.len() <= 8192)
                    {
                        self.entries
                            .insert(path.clone(), (stamp, Instant::now(), title.clone()));
                    } else {
                        self.entries.remove(&path);
                    }
                    title
                }
            };
            if let Some((title, kind)) = title {
                let modified = meta.modified()?;
                sessions.push(SessionInfo {
                    kind,
                    path,
                    title,
                    modified,
                });
            }
        }
        self.entries.retain(|path, _| seen.contains(path));
        sessions.sort_by(|a, b| {
            b.modified
                .cmp(&a.modified)
                .then_with(|| a.path.cmp(&b.path))
        });
        Ok(sessions)
    }
}

fn inspect(path: &Path, cwd: &Path, cancelled: &AtomicBool) -> Result<Option<SessionDisplay>> {
    let file = File::open(path)?;
    let mut lines = BufReader::new(file).lines();
    let Some(header) = lines.next() else {
        return Ok(None);
    };
    let header = header?;
    let Ok(header) = serde_json::from_str::<Value>(&header) else {
        return Ok(None);
    };
    if header["type"] != "session"
        || !header["id"].is_string()
        || header["cwd"].as_str() != cwd.to_str()
    {
        return Ok(None);
    }
    let Ok(kind) = kind_from_header(&header, path) else {
        return Ok(None);
    };
    let named = header["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let mut title = None;
    let mut first = None;
    let mut message_count = 0;
    for line in lines {
        if cancelled.load(Ordering::Relaxed) {
            return Err("session scan cancelled".into());
        }
        let line = line?;
        let Ok(record) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if record["type"] == "session_info" {
            title = record["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        } else if record["type"] == "message" {
            message_count += 1;
            if first.is_none() && record["message"]["role"] == "user" {
                first = text(&record["message"]["content"]);
            }
        }
    }
    if message_count == 0 && kind == SessionKind::Chat {
        return Ok(None);
    }
    // After a compaction the first message is the summary, so the title kept
    // at compaction stands in for it.
    let compacted = header
        .get("compacted")
        .map(|c| c["title"].as_str().unwrap_or("Compacted chat").to_owned());
    Ok(Some((
        named
            .or(title)
            .or(compacted)
            .or(first)
            .map(|t| one_line(&t))
            .unwrap_or_else(|| {
                if kind == SessionKind::Canvas {
                    "Untitled Canvas".into()
                } else {
                    "(no messages)".into()
                }
            }),
        kind,
    )))
}

/// A title as one line: runs of spaces and newlines become one space, so a
/// multi-line first message can't spill out of a one-line title row.
pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn text(content: &Value) -> Option<String> {
    match content {
        Value::String(value) => Some(value.clone()),
        Value::Array(parts) => {
            let text = parts
                .iter()
                .filter_map(|part| match part["type"].as_str() {
                    Some("text") => part["text"].as_str(),
                    Some("image") => Some("[image attached]"),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ");
            (!text.is_empty()).then_some(text)
        }
        _ => None,
    }
}

pub(crate) fn pick<R: BufRead, W: Write>(
    sessions: &[SessionInfo],
    input: &mut R,
    output: &mut W,
    interactive: bool,
) -> Result<Option<PathBuf>> {
    pick_with(sessions, output, |display| {
        if interactive {
            write!(display, "Choose a session number (Enter to cancel): ")?;
            display.flush()?;
        }
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            Ok(None)
        } else {
            Ok(Some(line.trim().to_owned()))
        }
    })
}

pub(crate) fn pick_with<W: Write>(
    sessions: &[SessionInfo],
    output: &mut W,
    mut ask: impl FnMut(&mut W) -> Result<Option<String>>,
) -> Result<Option<PathBuf>> {
    if sessions.is_empty() {
        writeln!(output, "No saved sessions for this directory.")?;
        return Ok(None);
    }
    writeln!(
        output,
        "Sessions for this directory (most recently updated first):"
    )?;
    for (i, session) in sessions.iter().enumerate() {
        let title = session.title.replace(['\r', '\n'], " ");
        let preview = title.chars().take(80).collect::<String>();
        writeln!(output, "  {}. {}", i + 1, preview)?;
    }
    let line = ask(output)?;
    let Some(line) = line else { return Ok(None) };
    if line.trim().is_empty() {
        return Ok(None);
    }
    let number: usize = line
        .trim()
        .parse()
        .map_err(|_| "enter a session number from the list")?;
    let session = sessions
        .get(number.checked_sub(1).ok_or("invalid session number")?)
        .ok_or("invalid session number")?;
    Ok(Some(session.path.clone()))
}

#[cfg(test)]
pub(crate) fn show_recent<W: Write>(messages: &[Value], output: &mut W) -> Result<()> {
    show_recent_with(messages, output, &Ui::new(false))
}

pub(crate) fn show_recent_with<W: Write>(
    messages: &[Value],
    output: &mut W,
    ui: &Ui,
) -> Result<()> {
    // Select the last five user turns, then show only visible user/assistant text
    // from those turns. Tool, system, summary and thinking content stays hidden.
    let starts: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter_map(|(i, msg)| (msg["role"] == "user").then_some(i))
        .collect();
    let Some(&start) = starts.iter().rev().take(5).next_back() else {
        return Ok(());
    };
    let mut shown = false;
    for message in &messages[start..] {
        let label = match message["role"].as_str() {
            Some("user") => "you",
            Some("assistant") => "assistant",
            _ => continue,
        };
        if let Some(content) = text(&message["content"]) {
            if !content.is_empty() {
                if ui.interactive {
                    if label == "you" {
                        ui.user(output)?;
                    } else {
                        ui.assistant(output)?;
                    }
                    writeln!(output, "{content}")?;
                } else {
                    writeln!(output, "{label}> {content}")?;
                }
                shown = true;
            }
        }
    }
    if shown {
        writeln!(output)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_name_in_the_header_is_the_title() {
        let root = std::env::temp_dir().join(format!(
            "hibiscus-named-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        fs::write(
            root.join("a.jsonl"),
            format!(
                "{}\n{}\n{}\n",
                json!({"type":"session","id":"a","cwd":root,"name":"Named"}),
                json!({"type":"session_info","name":"older"}),
                json!({"type":"message","message":{"role":"user","content":"first"}})
            ),
        )
        .unwrap();
        assert_eq!(list_in_dir(&root, &root).unwrap()[0].title, "Named");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn compacted_chats_keep_their_title_and_titles_are_one_line() {
        let root = std::env::temp_dir().join(format!(
            "hibiscus-compacted-title-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let summary = json!({"type":"message","message":{"role":"user","content":"Previous conversation summary:\n# Goal\n- Research"}});
        for (file, header, message) in [
            (
                "a.jsonl",
                json!({"type":"session","id":"a","cwd":root,"compacted":{"boundary":1,"summarized":9,"title":"Research OpenBot"}}),
                summary.clone(),
            ),
            (
                "b.jsonl",
                json!({"type":"session","id":"b","cwd":root,"compacted":{"boundary":1,"summarized":9}}),
                summary.clone(),
            ),
            (
                "c.jsonl",
                json!({"type":"session","id":"c","cwd":root}),
                json!({"type":"message","message":{"role":"user","content":"Fix the\n\n  header\ttitle"}}),
            ),
        ] {
            fs::write(root.join(file), format!("{header}\n{message}\n")).unwrap();
        }
        let mut titles: Vec<String> = list_in_dir(&root, &root)
            .unwrap()
            .into_iter()
            .map(|s| s.title)
            .collect();
        titles.sort();
        assert_eq!(
            titles,
            ["Compacted chat", "Fix the header title", "Research OpenBot"]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cache_reuses_unchanged_files_and_invalidates_rename_replace_delete_and_scope() {
        let root = std::env::temp_dir().join(format!(
            "hibiscus-cache-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let file = root.join("a.jsonl");
        let initial = format!(
            "{}\n{}\n",
            json!({"type":"session","id":"a","cwd":root}),
            json!({"type":"message","message":{"role":"user","content":"first"}})
        );
        fs::write(&file, &initial).unwrap();
        let mut cache = SessionCache::default();
        assert_eq!(cache.list(&root, &root).unwrap()[0].title, "first");
        assert_eq!(cache.list(&root, &root).unwrap()[0].title, "first");
        assert_eq!(cache.scans, 1);
        let renamed = format!(
            "{initial}{}\n",
            json!({"type":"session_info","name":"renamed"})
        );
        fs::write(&file, &renamed).unwrap();
        assert_eq!(cache.list(&root, &root).unwrap()[0].title, "renamed");
        // A same-size replacement must invalidate even if its mtime is restored.
        let modified = file.metadata().unwrap().modified().unwrap();
        let replacement = root.join("replacement");
        fs::write(&replacement, renamed.replace("renamed", "changed")).unwrap();
        File::options()
            .write(true)
            .open(&replacement)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        fs::rename(&replacement, &file).unwrap();
        assert_eq!(cache.list(&root, &root).unwrap()[0].title, "changed");
        assert_eq!(cache.scans, 3);
        cache.entries.get_mut(&file).unwrap().1 = Instant::now() - Duration::from_secs(31);
        assert_eq!(cache.list(&root, &root).unwrap()[0].title, "changed");
        assert_eq!(cache.scans, 4, "expired entries must be rescanned");
        fs::write(&file, "").unwrap();
        assert!(cache.list(&root, &root).unwrap().is_empty());
        fs::write(&file, &initial).unwrap();
        assert_eq!(cache.list(&root, &root).unwrap().len(), 1);
        assert!(cache
            .list(&root.join("other-workspace"), &root)
            .unwrap()
            .is_empty());
        assert_eq!(cache.list(&root, &root).unwrap().len(), 1);
        fs::remove_file(&file).unwrap();
        assert!(cache.list(&root, &root).unwrap().is_empty());
        assert!(cache.entries.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn history_shows_image_placeholders_without_base64() {
        let mut output = Vec::new();
        show_recent(&[json!({"role":"user","content":[{"type":"image","mimeType":"image/png","data":"private-image-bytes"}]})], &mut output).unwrap();
        let output = String::from_utf8(output).unwrap();
        assert!(output.contains("you> [image attached]"));
        assert!(!output.contains("private-image-bytes"));
    }

    #[test]
    fn interactive_history_preserves_user_and_agent_roles() {
        let messages = vec![
            json!({"role":"user","content":"question\ncontinued"}),
            json!({"role":"assistant","content":"answer"}),
        ];
        let mut output = Vec::new();
        show_recent_with(&messages, &mut output, &Ui::new(true)).unwrap();
        let output = String::from_utf8(output).unwrap();
        assert!(output.contains("you ›"), "{output}");
        assert!(output.contains("hibi ›"), "{output}");
        assert_eq!(output.matches("you ›").count(), 1);
        assert_eq!(output.matches("hibi ›").count(), 1);
    }

    #[test]
    fn shows_only_last_five_user_turns_and_their_replies() {
        let mut messages = vec![json!({"role":"system","content":"secret"})];
        for i in 0..7 {
            messages.push(json!({"role":"user","content":format!("question {i}")}));
            messages.push(json!({"role":"assistant","content":[{"type":"thinking","thinking":"hidden"},{"type":"text","text":format!("answer {i}")},{"type":"toolCall","name":"bash"}]}));
            messages
                .push(json!({"role":"toolResult","content":[{"type":"text","text":"private"}]}));
        }
        let mut output = Vec::new();
        show_recent(&messages, &mut output).unwrap();
        let output = String::from_utf8(output).unwrap();
        assert!(!output.contains("question 1"));
        assert!(!output.contains("answer 1"));
        assert!(output.contains("you> question 2\nassistant> answer 2"));
        assert!(output.contains("you> question 6\nassistant> answer 6"));
        assert!(!output.contains("secret"));
        assert!(!output.contains("private"));
        assert!(!output.contains("hidden"));
    }

    #[test]
    fn lists_only_this_directory_and_sorts_newest_first() {
        let root =
            std::env::temp_dir().join(format!("hibiscus-sessions-test-{}", std::process::id()));
        let cwd = root.join("project");
        let dir = root.join("sessions");
        fs::create_dir_all(&cwd).unwrap();
        fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.jsonl");
        let b = dir.join("b.jsonl");
        fs::write(
            &a,
            format!(
                "{}\n{}\n",
                json!({"type":"session","id":"a","cwd":cwd}),
                json!({"type":"message","message":{"role":"user","content":"first"}})
            ),
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(
            &b,
            format!(
                "{}\n{}\n",
                json!({"type":"session","id":"b","cwd":cwd}),
                json!({"type":"message","message":{"role":"user","content":"second"}})
            ),
        )
        .unwrap();
        fs::write(
            dir.join("other.jsonl"),
            format!(
                "{}\n{}\n",
                json!({"type":"session","id":"other","cwd":"/unrelated"}),
                json!({"type":"message","message":{"role":"user","content":"private"}})
            ),
        )
        .unwrap();
        fs::write(
            dir.join("empty.jsonl"),
            format!("{}\n", json!({"type":"session","id":"empty","cwd":cwd})),
        )
        .unwrap();
        let found = list_in_dir(&cwd, &dir).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].title, "second");
        assert_eq!(found[1].title, "first");
        let stopped = AtomicBool::new(true);
        assert!(list_in_dir_cancelled(&cwd, &dir, &stopped).is_err());
        assert_eq!(
            list_in_dir(&cwd, &dir).unwrap().len(),
            2,
            "cancelled scan cannot poison later discovery"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn picker_handles_cancel_and_selection() {
        let sessions = vec![SessionInfo {
            kind: SessionKind::Chat,
            path: PathBuf::from("a.jsonl"),
            title: "one".into(),
            modified: SystemTime::UNIX_EPOCH,
        }];
        assert_eq!(
            pick(&sessions, &mut b"1\n".as_slice(), &mut Vec::new(), false).unwrap(),
            Some(PathBuf::from("a.jsonl"))
        );
        assert!(
            pick(&sessions, &mut b"\n".as_slice(), &mut Vec::new(), false)
                .unwrap()
                .is_none()
        );
        assert!(pick(&sessions, &mut b"2\n".as_slice(), &mut Vec::new(), false).is_err());
    }
}
