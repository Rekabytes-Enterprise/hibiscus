use serde::Serialize;
use std::path::Path;

fn command(program: &str) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command.env("GIT_OPTIONAL_LOCKS", "0");
    command
}

/// Diff text sent to the window at most; a huge diff would freeze it.
const MAX_DIFF: usize = 4 << 20;
/// Untracked files shown at most; each costs a `git diff` call.
const MAX_UNTRACKED: usize = 200;

#[derive(Serialize)]
pub struct Changes {
    /// The branch compared with, e.g. `dev`; `None` when there is none.
    pub base: Option<String>,
    /// Branches the user can compare with instead, for the pane's dropdown.
    pub bases: Vec<String>,
    pub branch: Option<String>,
    /// Unified diff of the working tree against where the branch left `base`,
    /// plus untracked files, as Claude and Codex show a branch's changes.
    pub diff: String,
    pub truncated: bool,
}

/// Runs git in `folder`; `ok` lists the exit codes that still mean success.
fn git(folder: &Path, args: &[&str], ok: &[i32]) -> Option<Vec<u8>> {
    let out = command("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .output()
        .ok()?;
    ok.contains(&out.status.code()?).then_some(out.stdout)
}

fn line(folder: &Path, args: &[&str]) -> Option<String> {
    let out = String::from_utf8(git(folder, args, &[0])?).ok()?;
    Some(out.trim().to_owned()).filter(|s| !s.is_empty())
}

/// Branch names that usually hold work in progress, nearest first when tied.
const KNOWN_BASES: [&str; 6] = ["dev", "develop", "development", "staging", "main", "master"];

/// Local and `origin` branch names, without duplicates or `current`.
fn branches(folder: &Path, current: Option<&str>) -> Vec<String> {
    let refs = line(
        folder,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/heads",
            "refs/remotes/origin",
        ],
    )
    .unwrap_or_default();
    let mut names: Vec<String> = Vec::new();
    for name in refs.lines().map(|r| r.strip_prefix("origin/").unwrap_or(r)) {
        // `origin/HEAD` lists as plain `origin`.
        if name != "origin"
            && name != "HEAD"
            && Some(name) != current
            && !names.iter().any(|n| n == name)
        {
            names.push(name.to_owned());
        }
    }
    names
}

/// Where HEAD left `name` (local or `origin/`), and how many commits HEAD has since.
/// The nearer of the two wins: a stale local branch forks further back.
fn fork_point(folder: &Path, name: &str) -> Option<(String, u64)> {
    [name.to_owned(), format!("origin/{name}")]
        .iter()
        .filter_map(|r| {
            let fork = line(folder, &["merge-base", "HEAD", r])?;
            let ahead = line(folder, &["rev-list", "--count", &format!("{fork}..HEAD")])?;
            Some((fork, ahead.parse().ok()?))
        })
        .min_by_key(|(_, ahead)| *ahead)
}

/// The branch to compare with: `picked` when it exists, else the nearest of the
/// upstream, the default branch and the usual base names. A branch made from `dev`
/// compares with `dev`, so unreleased `dev` work does not show as its own.
fn pick_base(
    folder: &Path,
    current: Option<&str>,
    bases: &[String],
    picked: Option<&str>,
) -> Option<(String, String)> {
    if let Some(name) = picked.filter(|p| bases.iter().any(|b| b == p)) {
        if let Some((fork, _)) = fork_point(folder, name) {
            return Some((name.to_owned(), fork));
        }
    }
    // The upstream counts only when it is another branch, not this one's push target.
    let upstream = line(folder, &["rev-parse", "--abbrev-ref", "@{upstream}"])
        .map(|r| r.strip_prefix("origin/").map(str::to_owned).unwrap_or(r));
    let default = line(folder, &["rev-parse", "--abbrev-ref", "origin/HEAD"])
        .and_then(|r| r.strip_prefix("origin/").map(str::to_owned));
    let mut candidates: Vec<String> = Vec::new();
    for name in upstream
        .into_iter()
        .chain(default)
        .chain(KNOWN_BASES.iter().map(|b| b.to_string()))
    {
        if Some(name.as_str()) != current && bases.contains(&name) && !candidates.contains(&name) {
            candidates.push(name);
        }
    }
    // min_by_key keeps the first of equals, so ties go to the upstream, then the default.
    candidates
        .into_iter()
        .filter_map(|name| fork_point(folder, &name).map(|(fork, ahead)| (name, fork, ahead)))
        .min_by_key(|(_, _, ahead)| *ahead)
        .map(|(name, fork, _)| (name, fork))
}

pub fn git_changes(folder: &Path, picked: Option<&str>) -> Option<Changes> {
    if line(folder, &["rev-parse", "--is-inside-work-tree"]).as_deref() != Some("true") {
        return None;
    }
    let branch = line(folder, &["branch", "--show-current"]);
    let bases = branches(folder, branch.as_deref());
    let chosen = pick_base(folder, branch.as_deref(), &bases, picked);
    let fork = chosen.as_ref().map(|(_, fork)| fork.clone());
    // No shared history (or no commits yet): compare with HEAD, or with nothing.
    const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    let from = fork
        .clone()
        .or_else(|| line(folder, &["rev-parse", "--verify", "--quiet", "HEAD"]))
        .unwrap_or_else(|| EMPTY_TREE.into());
    let mut diff = git(
        folder,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--relative",
            &from,
        ],
        &[0],
    )
    .unwrap_or_default();
    let untracked = git(
        folder,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        &[0],
    )
    .unwrap_or_default();
    for path in untracked
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .take(MAX_UNTRACKED)
    {
        if diff.len() > MAX_DIFF {
            break;
        }
        let path = String::from_utf8_lossy(path);
        // --no-index exits 1 when the files differ, which they always do here.
        let args = [
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--no-index",
            "--",
            "/dev/null",
            &path,
        ];
        diff.extend(git(folder, &args, &[0, 1]).unwrap_or_default());
    }
    let truncated = diff.len() > MAX_DIFF;
    if truncated {
        // Cut at a line end so no half line is shown.
        let end = diff[..MAX_DIFF]
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |i| i + 1);
        diff.truncate(end);
    }
    Some(Changes {
        base: chosen.map(|(name, _)| name),
        bases,
        branch,
        diff: String::from_utf8_lossy(&diff).into_owned(),
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_cover_the_branch_since_main_and_untracked_files() {
        let repo = std::env::temp_dir().join(format!("hibiscus-changes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&repo);
        std::fs::create_dir_all(&repo).unwrap();
        let run = |args: &[&str]| {
            let ok = command("git")
                .arg("-C")
                .arg(&repo)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        run(&["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("a.txt"), "one\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "base"]);
        run(&["switch", "-qc", "work"]);
        std::fs::write(repo.join("a.txt"), "two\n").unwrap();
        run(&["commit", "-qam", "on the branch"]);
        std::fs::write(repo.join("b.txt"), "uncommitted\n").unwrap();
        run(&["add", "b.txt"]);
        std::fs::write(repo.join("new file.txt"), "untracked\n").unwrap();

        let c = git_changes(&repo, None).unwrap();
        assert_eq!(c.base.as_deref(), Some("main"));
        assert_eq!(c.bases, ["main"]);
        assert_eq!(c.branch.as_deref(), Some("work"));
        assert!(!c.truncated);
        for expected in ["-one", "+two", "+uncommitted", "+untracked", "new file.txt"] {
            assert!(
                c.diff.contains(expected),
                "{expected} missing from:\n{}",
                c.diff
            );
        }
        assert!(git_changes(&std::env::temp_dir().join("hibiscus-not-a-repo-xyz"), None).is_none());
        std::fs::remove_dir_all(&repo).unwrap();
    }

    #[test]
    fn changes_compare_with_the_nearest_base_or_the_picked_one() {
        let repo = std::env::temp_dir().join(format!("hibiscus-bases-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&repo);
        std::fs::create_dir_all(&repo).unwrap();
        let run = |args: &[&str]| {
            let ok = command("git")
                .arg("-C")
                .arg(&repo)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        run(&["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("a.txt"), "one\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "base"]);
        // Unreleased work on dev, then a docs branch made from dev.
        run(&["switch", "-qc", "dev"]);
        std::fs::write(repo.join("ci.yml"), "unreleased\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "dev work"]);
        run(&["switch", "-qc", "docs"]);
        std::fs::write(repo.join("README.md"), "docs\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "docs"]);

        let c = git_changes(&repo, None).unwrap();
        assert_eq!(c.base.as_deref(), Some("dev"));
        assert_eq!(c.bases, ["dev", "main"]);
        assert!(
            c.diff.contains("+docs") && !c.diff.contains("unreleased"),
            "{}",
            c.diff
        );

        let main = git_changes(&repo, Some("main")).unwrap();
        assert_eq!(main.base.as_deref(), Some("main"));
        assert!(main.diff.contains("+docs") && main.diff.contains("+unreleased"));

        // A branch that no longer exists falls back to the nearest one.
        assert_eq!(
            git_changes(&repo, Some("gone")).unwrap().base.as_deref(),
            Some("dev")
        );
        std::fs::remove_dir_all(&repo).unwrap();
    }
}
