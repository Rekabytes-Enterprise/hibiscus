//! Per-turn observations of repeated failures, unchanged native reads or local
//! HTTP checks, and checks that keep running after one passed.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::time::SystemTime;

type Signature = [u8; 32];

#[derive(Default)]
pub(super) struct Monitor {
    recent: VecDeque<Observation>,
}

struct Observation {
    call: Signature,
    outcome: Signature,
    repetitions: u8,
    suppressed: bool,
}

#[derive(PartialEq, Eq)]
pub(super) enum Decision {
    Run,
    Suppress,
    Stop,
}

pub(super) fn signature(name: &str, args: &Value, malformed: Option<&Signature>) -> Signature {
    let mut hash = Sha256::new();
    hash.update(name.as_bytes());
    hash.update([0]);
    let mut canonical = args.clone();
    if name == "bash" {
        if let Some(fields) = canonical.as_object_mut() {
            fields.remove("description");
        }
    }
    hash.update(canonical.to_string().as_bytes());
    if let Some(raw) = malformed {
        hash.update(raw);
    }
    hash.finalize().into()
}

impl Monitor {
    pub(super) fn reset(&mut self) {
        self.recent.clear();
    }

    pub(super) fn before(&mut self, signature: Signature) -> Decision {
        let Some(observation) = self
            .recent
            .iter_mut()
            .find(|record| record.call == signature)
        else {
            return Decision::Run;
        };
        if observation.repetitions < 2 {
            return Decision::Run;
        }
        if observation.suppressed {
            return Decision::Stop;
        }
        observation.suppressed = true;
        Decision::Suppress
    }

    /// Observe before adding presentation notes, durations or per-attempt counters.
    pub(super) fn observe(
        &mut self,
        call: Signature,
        name: &str,
        failed: bool,
        result: &Value,
    ) -> bool {
        let details = &result["details"];
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        if name == "batch_edit"
            && details["editedPaths"]
                .as_array()
                .is_some_and(|files| !files.is_empty())
        {
            // A stopped batch may still have completed edits.
            self.reset();
            return false;
        }
        let outcome = if failed {
            if let Some(exit) = details["exitCode"].as_i64() {
                // Same command and exit status in one unchanged workspace epoch.
                format!("exit:{exit}")
            } else {
                format!("error:{text}")
            }
        } else if details["reportedCrash"] == true {
            "reported-crash".into()
        } else if matches!(name, "read" | "grep" | "glob")
            || (name == "bash" && details["localHttpCheck"] == true)
        {
            format!("unchanged:{text}")
        } else {
            if matches!(
                name,
                "write"
                    | "edit"
                    | "batch_edit"
                    | "checkpoint_restore"
                    | "bash"
                    | "working_repository"
            ) || (name == "dev_server" && details["serverChanged"] == true)
            {
                self.reset();
            }
            return false;
        };
        let outcome = Sha256::digest(outcome.as_bytes()).into();
        let mut repetitions = 1;
        if let Some(index) = self.recent.iter().position(|record| record.call == call) {
            let previous = self.recent.remove(index).unwrap();
            if previous.outcome == outcome {
                repetitions = previous.repetitions + 1;
            }
        }
        if self.recent.len() == 64 {
            self.recent.pop_front();
        }
        self.recent.push_back(Observation {
            call,
            outcome,
            repetitions,
            suppressed: false,
        });
        repetitions == 2
    }
}

/// Further checks, with the project unchanged since one passed, before a note.
const NOTE_AFTER: u8 = 4;
/// Further checks like that before the turn stops.
const STOP_AFTER: u8 = 6;

/// Watches for checks that keep running after one passed while nothing in the
/// project changed, such as new verification scripts written one after another.
/// Exact repeats are [`Monitor`]'s job; this catches differently worded checks.
#[derive(Default)]
pub(super) struct Verification {
    passed: Option<Passed>,
}

struct Passed {
    command: String,
    state: State,
    since: u8,
}

pub(super) enum Verdict {
    Quiet,
    Note(String),
    Stop(String),
}

/// Changed and untracked files, by path: whether untracked, size and modified time.
type State = BTreeMap<String, (bool, u64, Option<SystemTime>)>;

impl Verification {
    pub(super) fn reset(&mut self) {
        self.passed = None;
    }

    pub(super) fn observe(
        &mut self,
        cwd: &Path,
        name: &str,
        args: &Value,
        failed: bool,
        result: &Value,
    ) -> Verdict {
        let Some(command) = args["command"]
            .as_str()
            .filter(|c| name == "bash" && is_check(c))
        else {
            return Verdict::Quiet;
        };
        let Some(now) = state(cwd) else {
            return Verdict::Quiet;
        };
        if let Some(passed) = self.passed.as_mut().filter(|p| unchanged(&p.state, &now)) {
            passed.since += 1;
            let what = format!(
                "`{}` already passed and nothing in the project has changed since",
                passed.command
            );
            return if passed.since >= STOP_AFTER {
                Verdict::Stop(format!("Hibiscus stopped this turn: {what}, through {} more checks. Report what is verified and what is left.", passed.since))
            } else if passed.since == NOTE_AFTER {
                Verdict::Note(format!("{what}, so more checks can't change that result. Report what you verified and what is left, or make an edit first."))
            } else {
                Verdict::Quiet
            };
        }
        let ok = !failed
            && result["details"]["exitCode"].as_i64() == Some(0)
            && result["details"]["reportedCrash"] != true;
        self.passed = ok.then(|| Passed {
            command: summary(command),
            state: now,
            since: 0,
        });
        Verdict::Quiet
    }
}

/// Whether a shell command looks like a build, test, lint or verification run.
fn is_check(command: &str) -> bool {
    const WORDS: [&str; 15] = [
        "test",
        "build",
        "lint",
        "check",
        "verif",
        "validat",
        "typecheck",
        "tsc",
        "clippy",
        "pytest",
        "vitest",
        "jest",
        "spec",
        "smoke",
        "e2e",
    ];
    command
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::to_ascii_lowercase)
        .any(|word| word != "checkout" && WORDS.iter().any(|w| word.starts_with(w)))
}

fn summary(command: &str) -> String {
    let line = command.lines().next().unwrap_or_default().trim();
    match line.char_indices().nth(80) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_owned(),
    }
}

/// The project's changed and untracked files, or None outside a Git checkout.
fn state(cwd: &Path) -> Option<State> {
    let git = |args: &[&str]| {
        let mut command = std::process::Command::new("git");
        crate::sys::own_group(&mut command);
        command
            .current_dir(cwd)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .args(args)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| output.stdout)
    };
    let root = String::from_utf8(git(&["rev-parse", "--show-toplevel"])?).ok()?;
    let root = Path::new(root.trim());
    let listing = git(&["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
    let mut state = State::new();
    let mut records = listing.split(|b| *b == 0);
    while let Some(record) = records.next() {
        if record.len() < 4 {
            continue;
        }
        let path = String::from_utf8_lossy(&record[3..]).into_owned();
        if matches!(record[0], b'R' | b'C') {
            // A rename or copy is followed by its original path.
            records.next();
        }
        let meta = std::fs::metadata(root.join(&path)).ok();
        state.insert(
            path,
            (
                record.starts_with(b"??"),
                meta.as_ref().map_or(0, |m| m.len()),
                meta.and_then(|m| m.modified().ok()),
            ),
        );
    }
    Some(state)
}

/// Whether the project is as it was when the check passed. Files that are new
/// and untracked since then don't count.
/// shortcut: a new source file alone doesn't reset the count; an edit to any
/// existing file does, and checks after it run freely again.
fn unchanged(before: &State, now: &State) -> bool {
    before
        .iter()
        .all(|(path, entry)| now.get(path) == Some(entry))
        && now
            .iter()
            .all(|(path, (untracked, ..))| before.contains_key(path) || *untracked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn git(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .current_dir(dir)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    }

    fn passed() -> Value {
        json!({"details":{"exitCode":0}})
    }

    #[test]
    fn checks_after_a_pass_note_then_stop_until_the_project_changes() {
        let dir = std::env::temp_dir().join(format!("hibiscus-verify-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        std::fs::write(dir.join("app.js"), "one").unwrap();
        let mut v = Verification::default();
        let check = |v: &mut Verification, command: &str| {
            v.observe(&dir, "bash", &json!({"command": command}), false, &passed())
        };
        // Reads and non-check commands are ignored.
        assert!(matches!(check(&mut v, "ls src"), Verdict::Quiet));
        assert!(matches!(check(&mut v, "npm run build"), Verdict::Quiet));
        for n in 1..=3 {
            // New scratch scripts don't count as changes.
            std::fs::write(dir.join(format!("verify{n}.mjs")), "x").unwrap();
            assert!(matches!(
                check(&mut v, &format!("node verify{n}.mjs")),
                Verdict::Quiet
            ));
        }
        assert!(
            matches!(check(&mut v, "bash check-dom.sh"), Verdict::Note(note) if note.contains("`npm run build` already passed"))
        );
        assert!(matches!(check(&mut v, "npx tsc --noEmit"), Verdict::Quiet));
        assert!(matches!(
            check(&mut v, "node verify4.mjs"),
            Verdict::Stop(_)
        ));
        // An edit to an existing file lets checks run freely again.
        std::fs::write(dir.join("app.js"), "changed").unwrap();
        assert!(matches!(check(&mut v, "npm test"), Verdict::Quiet));
        for _ in 0..3 {
            assert!(matches!(check(&mut v, "npm test"), Verdict::Quiet));
        }
        assert!(matches!(check(&mut v, "npm test"), Verdict::Note(_)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_check_or_another_tool_starts_nothing() {
        let dir = std::env::temp_dir();
        let mut v = Verification::default();
        let failed = json!({"details":{"exitCode":1}});
        assert!(matches!(
            v.observe(
                &dir,
                "bash",
                &json!({"command":"cargo test"}),
                true,
                &failed
            ),
            Verdict::Quiet
        ));
        assert!(v.passed.is_none());
        assert!(matches!(
            v.observe(&dir, "read", &json!({"path":"test.rs"}), false, &passed()),
            Verdict::Quiet
        ));
        assert!(v.passed.is_none());
        assert!(is_check("cargo clippy -- -D warnings") && is_check("./scripts/verify_layout.sh"));
        assert!(!is_check("git checkout main") && !is_check("cat README.md"));
    }
}
