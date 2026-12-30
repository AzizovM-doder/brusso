//! The parts of Git a collection needs, through the `git` program: status,
//! diff, commit, pull, push and branches.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A diff longer than this is cut.
const MAX_DIFF: usize = 200_000;

#[derive(Debug, Clone)]
pub struct Change {
    /// Relative to the repository, with `/` separators.
    pub path: String,
    /// `M` changed, `A` added, `D` deleted, `R` renamed, `U` conflicted,
    /// `?` not yet tracked.
    pub code: char,
}

impl Change {
    /// A file that is likely to hold secrets.
    pub fn is_secret(&self) -> bool {
        let name = self.path.rsplit('/').next().unwrap_or_default();
        name == ".env"
            || name.starts_with(".env.")
            || [".pem", ".key", ".p12", ".pfx"]
                .iter()
                .any(|end| name.ends_with(end))
    }
}

#[derive(Debug, Clone, Default)]
pub struct Status {
    /// The branch, or the commit while detached.
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub changes: Vec<Change>,
}

/// The repository around one collection folder.
#[derive(Debug, Clone)]
pub struct Repository {
    top: PathBuf,
    /// The collection folder relative to `top`; `.` for the top itself.
    folder: String,
}

fn command(folder: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(folder)
        // A repository must not get a program run just by being looked at.
        .args(["-c", "core.fsmonitor=false", "-c", "core.quotePath=false"])
        // There is no terminal to type a password into.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        command.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    command
}

fn run(command: &mut Command) -> Result<Output, String> {
    command.output().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "git is not installed".to_string(),
        _ => format!("cannot run git: {e}"),
    })
}

/// The output of a command that must succeed.
fn output(command: &mut Command) -> Result<String, String> {
    let out = run(command)?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let error = String::from_utf8_lossy(&out.stderr);
    let error = if error.trim().is_empty() {
        String::from_utf8_lossy(&out.stdout)
    } else {
        error
    };
    Err(error.trim().to_string())
}

fn cut(mut text: String) -> String {
    if text.len() > MAX_DIFF {
        let mut end = MAX_DIFF;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str("\n… (cut)");
    }
    text
}

impl Repository {
    /// The repository `collection` is in, or `None` if it is in none.
    pub fn find(collection: &Path) -> Result<Option<Repository>, String> {
        let out = run(command(collection).args(["rev-parse", "--show-toplevel", "--show-prefix"]))?;
        if !out.status.success() {
            let error = String::from_utf8_lossy(&out.stderr);
            if error.contains("not a git repository") {
                return Ok(None);
            }
            return Err(error.trim().to_string());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut lines = text.lines();
        let top = PathBuf::from(lines.next().unwrap_or_default());
        let folder = lines.next().unwrap_or_default().trim_end_matches('/');
        let folder = if folder.is_empty() { "." } else { folder };
        Ok(Some(Repository {
            top,
            folder: folder.to_string(),
        }))
    }

    /// Makes `collection` a new repository.
    pub fn init(collection: &Path) -> Result<(), String> {
        output(command(collection).arg("init")).map(|_| ())
    }

    fn git(&self) -> Command {
        command(&self.top)
    }

    /// The branch, and what changed inside the collection folder.
    pub fn status(&self) -> Result<Status, String> {
        let text = output(self.git().args([
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=all",
            "-z",
            "--",
            &self.folder,
        ]))?;
        let mut status = Status::default();
        let mut oid = String::new();
        let mut records = text.split('\0');
        while let Some(record) = records.next() {
            if let Some(value) = record.strip_prefix("# branch.oid ") {
                oid = value.chars().take(8).collect();
            } else if let Some(value) = record.strip_prefix("# branch.head ") {
                status.branch = value.to_string();
            } else if let Some(value) = record.strip_prefix("# branch.upstream ") {
                status.upstream = Some(value.to_string());
            } else if let Some(value) = record.strip_prefix("# branch.ab ") {
                let mut counts = value
                    .split(' ')
                    .map(|n| n.get(1..).and_then(|n| n.parse().ok()).unwrap_or(0));
                status.ahead = counts.next().unwrap_or(0);
                status.behind = counts.next().unwrap_or(0);
            } else {
                // The path is what is left after a fixed number of fields.
                let (fields, renamed) = match record.as_bytes().first() {
                    Some(b'1') => (8, false),
                    Some(b'2') => (9, true),
                    Some(b'u') => (10, false),
                    Some(b'?') => (1, false),
                    _ => continue,
                };
                let mut parts = record.splitn(fields + 1, ' ');
                let kind = parts.next().unwrap_or_default();
                let xy = parts.clone().next().unwrap_or_default();
                let Some(path) = record.splitn(fields + 1, ' ').last() else {
                    continue;
                };
                let code = match kind {
                    "?" => '?',
                    "u" => 'U',
                    "2" => 'R',
                    _ if xy.contains('D') => 'D',
                    _ if xy.contains('A') => 'A',
                    _ => 'M',
                };
                status.changes.push(Change {
                    path: path.to_string(),
                    code,
                });
                if renamed {
                    // The old name follows as its own record.
                    records.next();
                }
            }
        }
        // Git lists untracked files apart; one list by name is easier to read.
        status.changes.sort_by(|a, b| a.path.cmp(&b.path));
        if status.branch == "(detached)" {
            status.branch = format!("detached at {oid}");
        }
        Ok(status)
    }

    /// What changed in one file since the last commit.
    pub fn diff(&self, change: &Change) -> Result<String, String> {
        let mut command = self.git();
        command.args(["diff", "--no-ext-diff", "--no-textconv", "--no-color"]);
        let has_commit = run(self.git().args(["rev-parse", "--verify", "-q", "HEAD"]))?
            .status
            .success();
        if change.code == '?' || !has_commit {
            // Exits with 1 when the files differ, which they do.
            command.args(["--no-index", "--", "/dev/null", &change.path]);
            let out = run(&mut command)?;
            return Ok(cut(String::from_utf8_lossy(&out.stdout).into_owned()));
        }
        command.args(["HEAD", "--", &change.path]);
        output(&mut command).map(cut)
    }

    /// Commits these files and nothing else.
    pub fn commit(&self, message: &str, paths: &[String]) -> Result<String, String> {
        if message.trim().is_empty() {
            return Err("write a commit message".to_string());
        }
        if paths.is_empty() {
            return Err("pick the files to commit".to_string());
        }
        // `--literal-pathspecs`: a file name is never a pattern.
        output(
            self.git()
                .args(["--literal-pathspecs", "add", "--all", "--"])
                .args(paths),
        )?;
        output(
            self.git()
                .args(["--literal-pathspecs", "commit", "-m", message.trim(), "--"])
                .args(paths),
        )
    }

    /// Takes in the upstream's commits, only when no merge is needed.
    pub fn pull(&self) -> Result<String, String> {
        output(self.git().args(["pull", "--ff-only"]))
    }

    /// Sends the branch to its upstream, setting one up if it has none.
    pub fn push(&self) -> Result<String, String> {
        let status = self.status()?;
        let mut command = self.git();
        command.arg("push");
        if status.upstream.is_none() {
            command.args(["--set-upstream", "origin", &status.branch]);
        }
        output(&mut command)
    }

    pub fn branches(&self) -> Result<Vec<String>, String> {
        let text =
            output(
                self.git()
                    .args(["for-each-ref", "--format=%(refname:short)", "refs/heads"]),
            )?;
        Ok(text.lines().map(str::to_string).collect())
    }

    /// Changes to `branch`, creating it when `create`. Git refuses if that
    /// would lose changes.
    pub fn switch(&self, branch: &str, create: bool) -> Result<(), String> {
        let branch = branch.trim();
        if branch.is_empty() || branch.starts_with('-') {
            return Err("that is not a branch name".to_string());
        }
        let mut command = self.git();
        command.arg("switch");
        if create {
            command.arg("--create");
        }
        output(command.arg(branch)).map(|_| ())
    }

    /// The last commits that touched the collection folder.
    pub fn log(&self, count: usize) -> Result<Vec<String>, String> {
        let text = run(self.git().args([
            "log",
            &format!("-{count}"),
            "--date=short",
            "--format=%h  %ad  %an  %s",
            "--",
            &self.folder,
        ]))?;
        // A repository with no commit yet has no log.
        Ok(String::from_utf8_lossy(&text.stdout)
            .lines()
            .map(str::to_string)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(folder: &Path, args: &[&str]) {
        output(command(folder).args(args)).unwrap();
    }

    #[test]
    fn shows_commits_and_syncs_a_collection_folder() {
        let root = std::env::temp_dir().join(format!("brusso-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (remote, work) = (root.join("remote"), root.join("work"));
        std::fs::create_dir_all(&remote).unwrap();
        std::fs::create_dir_all(work.join("api")).unwrap();
        git(&remote, &["init", "--bare", "-b", "main"]);
        let collection = work.join("api");
        assert!(Repository::find(&collection).unwrap().is_none());
        git(&work, &["init", "-b", "main"]);
        git(&work, &["config", "user.name", "T"]);
        git(&work, &["config", "user.email", "t@example.invalid"]);
        git(&work, &["config", "commit.gpgsign", "false"]);
        git(
            &work,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );

        let write = |name: &str, text: &str| std::fs::write(work.join(name), text).unwrap();
        write("api/a b.bru", "one\n");
        write("api/.env", "KEY=1\n");
        write("outside.txt", "not part of the collection\n");

        let repository = Repository::find(&collection).unwrap().unwrap();
        let status = repository.status().unwrap();
        let paths: Vec<_> = status.changes.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(paths, ["api/.env", "api/a b.bru"]);
        assert!(status.changes[0].is_secret() && !status.changes[1].is_secret());
        assert!(repository
            .diff(&status.changes[1])
            .unwrap()
            .contains("+one"));
        assert!(repository.commit(" ", &["api/a b.bru".into()]).is_err());
        repository
            .commit("add request", &["api/a b.bru".into()])
            .unwrap();
        repository.push().unwrap();

        write("api/a b.bru", "two\n");
        let status = repository.status().unwrap();
        assert_eq!(status.branch, "main");
        assert_eq!(status.upstream.as_deref(), Some("origin/main"));
        assert_eq!((status.ahead, status.behind), (0, 0));
        assert_eq!(status.changes[1].code, 'M');
        assert!(repository
            .diff(&status.changes[1])
            .unwrap()
            .contains("-one"));
        repository.pull().unwrap();
        assert!(repository.log(5).unwrap()[0].ends_with("add request"));

        repository.switch("next", true).unwrap();
        assert!(repository.switch("-f", false).is_err());
        assert_eq!(repository.branches().unwrap(), ["main", "next"]);

        std::fs::remove_file(work.join("api/a b.bru")).unwrap();
        let status = repository.status().unwrap();
        assert_eq!(status.changes[1].code, 'D');
        repository
            .commit("remove", &["api/a b.bru".into()])
            .unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }
}
