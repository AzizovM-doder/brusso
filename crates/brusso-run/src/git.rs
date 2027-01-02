//! The parts of Git a collection needs, through the `git` program: status,
//! diff, commit, discard, pull, push, branches, merge and clone.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The branch `folder` is on, read from the files so that it costs no
/// process: `None` when it is in no repository.
pub fn head_of(folder: &Path) -> Option<String> {
    let dot = folder
        .ancestors()
        .map(|a| a.join(".git"))
        .find(|p| p.exists())?;
    let git = if dot.is_file() {
        // A worktree or a submodule names its folder.
        let text = std::fs::read_to_string(&dot).ok()?;
        let named = text.strip_prefix("gitdir:")?.trim();
        dot.parent()?.join(named)
    } else {
        dot
    };
    let head = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let head = head.trim();
    Some(match head.strip_prefix("ref: refs/heads/") {
        Some(branch) => branch.to_string(),
        None => head.chars().take(8).collect(),
    })
}

/// A diff longer than this is cut.
const MAX_DIFF: usize = 200_000;

#[derive(Debug, Clone)]
pub struct Change {
    /// Relative to the repository, with `/` separators.
    pub path: String,
    /// `M` changed, `A` added, `D` deleted, `R` renamed, `U` conflicted,
    /// `?` not yet tracked.
    pub code: char,
    /// The old name of a renamed file.
    pub from: Option<String>,
    /// Has something in the index, ready for the next commit.
    pub staged: bool,
    /// Has something on disk that is not in the index.
    pub unstaged: bool,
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
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, crate::NO_WINDOW);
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

    /// Clones `address` into a new folder under `parent` and returns it.
    pub fn clone_into(address: &str, parent: &Path) -> Result<PathBuf, String> {
        let address = address.trim();
        let name = address
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .rsplit(['/', ':', '\\'])
            .next()
            .unwrap_or_default();
        if address.starts_with('-') || name.is_empty() || name.starts_with('.') {
            return Err("that is not the address of a repository".to_string());
        }
        let folder = parent.join(name);
        if folder.exists() {
            return Err(format!("{} already exists", folder.display()));
        }
        // `ext::` addresses name a program to run.
        output(
            command(parent)
                .args(["-c", "protocol.ext.allow=never", "clone", "--"])
                .arg(address)
                .arg(&folder),
        )?;
        Ok(folder)
    }

    /// Makes `collection` a new repository.
    pub fn init(collection: &Path) -> Result<(), String> {
        let chosen = run(command(collection).args(["config", "--get", "init.defaultBranch"]))?
            .status
            .success();
        let mut command = command(collection);
        // As Bruno's repositories do, unless the user chose another name.
        if !chosen {
            command.args(["-c", "init.defaultBranch=main"]);
        }
        output(command.arg("init")).map(|_| ())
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
                // `XY`: the index, then the file on disk; `.` for no change.
                let (staged, unstaged) = match kind {
                    "1" | "2" => (!xy.starts_with('.'), !xy.ends_with('.')),
                    _ => (false, true),
                };
                // The old name of a renamed file follows as its own record.
                let from = renamed
                    .then(|| records.next())
                    .flatten()
                    .map(str::to_string);
                status.changes.push(Change {
                    path: path.to_string(),
                    code,
                    from,
                    staged,
                    unstaged,
                });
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

    /// What the next commit will hold of one file, or what it will not.
    pub fn diff_of(&self, change: &Change, staged: bool) -> Result<String, String> {
        let mut command = self.git();
        command.args(["diff", "--no-ext-diff", "--no-textconv", "--no-color"]);
        if change.code == '?' {
            command.args(["--no-index", "--", "/dev/null", &change.path]);
            let out = run(&mut command)?;
            return Ok(cut(String::from_utf8_lossy(&out.stdout).into_owned()));
        }
        if staged {
            command.arg("--cached");
        }
        command.args(["--", &change.path]);
        output(&mut command).map(cut)
    }

    /// Puts these files, as they are now, into the next commit.
    pub fn stage(&self, paths: &[String]) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }
        output(
            self.git()
                .args(["--literal-pathspecs", "add", "--all", "--"])
                .args(paths),
        )
        .map(|_| ())
    }

    /// Takes these files out of the next commit; the files stay as they are.
    pub fn unstage(&self, paths: &[String]) -> Result<(), String> {
        if paths.is_empty() {
            return Ok(());
        }
        output(
            self.git()
                .args(["--literal-pathspecs", "reset", "--quiet", "--"])
                .args(paths),
        )
        .map(|_| ())
    }

    /// Commits what was staged.
    pub fn commit_staged(&self, message: &str) -> Result<String, String> {
        if message.trim().is_empty() {
            return Err("write a commit message".to_string());
        }
        let unresolved = output(self.git().args(["diff", "--name-only", "--diff-filter=U"]))?;
        if !unresolved.trim().is_empty() {
            return Err(format!(
                "choose Mine or Theirs, or abort the merge, for: {}",
                unresolved.trim().replace('\n', ", ")
            ));
        }
        let staged = output(self.git().args(["diff", "--cached", "--name-only", "-z"]))?;
        let staged: Vec<&str> = staged.split('\0').filter(|p| !p.is_empty()).collect();
        if !self.merging()? {
            if staged.is_empty() {
                return Err("stage the files to commit".to_string());
            }
            // A commit made here holds the collection's files only.
            let inside = format!("{}/", self.folder);
            if self.folder != "." {
                if let Some(other) = staged.iter().find(|p| !p.starts_with(&inside)) {
                    return Err(format!(
                        "{other} is staged outside this collection: commit it in the terminal"
                    ));
                }
            }
        }
        output(self.git().args(["commit", "-m", message.trim()]))
    }

    /// Puts a file on disk back to what is staged. A file Git does not track
    /// is deleted.
    pub fn discard_unstaged(&self, change: &Change) -> Result<(), String> {
        if change.code == '?' {
            return match std::fs::remove_file(self.top.join(&change.path)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    Err(format!("cannot delete {}: {e}", change.path))
                }
                _ => Ok(()),
            };
        }
        output(self.git().args([
            "--literal-pathspecs",
            "restore",
            "--worktree",
            "--",
            &change.path,
        ]))
        .map(|_| ())
    }

    /// The address of `origin`, if the repository has one.
    pub fn remote(&self) -> Result<Option<String>, String> {
        let out = run(self.git().args(["remote", "get-url", "origin"]))?;
        Ok(out
            .status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string()))
    }

    /// Connects `origin` to `address`, or removes it for an empty one.
    pub fn set_remote(&self, address: &str) -> Result<(), String> {
        let address = address.trim();
        // `ext::` addresses name a program to run.
        if address.starts_with('-') || address.starts_with("ext::") {
            return Err("that is not the address of a repository".to_string());
        }
        let verb = match (self.remote()?, address.is_empty()) {
            (None, true) => return Ok(()),
            (Some(_), true) => {
                return output(self.git().args(["remote", "remove", "origin"])).map(|_| ())
            }
            (None, false) => "add",
            (Some(_), false) => "set-url",
        };
        output(self.git().args(["remote", verb, "origin", address])).map(|_| ())
    }

    /// Who the commits of this repository are by.
    pub fn set_identity(&self, name: &str, email: &str) -> Result<(), String> {
        let (name, email) = (name.trim(), email.trim());
        if name.is_empty() || email.is_empty() {
            return Err("write a name and an email".to_string());
        }
        output(self.git().args(["config", "user.name", name]))?;
        output(self.git().args(["config", "user.email", email])).map(|_| ())
    }

    /// Sets the collection's changes aside.
    pub fn stash(&self) -> Result<String, String> {
        output(
            self.git()
                .args(["stash", "push", "--include-untracked", "--", &self.folder]),
        )
    }

    /// Brings back what was set aside last.
    pub fn stash_pop(&self) -> Result<String, String> {
        output(self.git().args(["stash", "pop"]))
    }

    pub fn stashes(&self) -> Result<Vec<String>, String> {
        let text = output(self.git().args(["stash", "list"]))?;
        Ok(text.lines().map(str::to_string).collect())
    }

    /// Commits these files and nothing else.
    pub fn commit(&self, message: &str, paths: &[String]) -> Result<String, String> {
        if message.trim().is_empty() {
            return Err("write a commit message".to_string());
        }
        if paths.is_empty() {
            return Err("pick the files to commit".to_string());
        }
        // Adding a conflicted file would commit its conflict markers.
        let unresolved = output(self.git().args(["diff", "--name-only", "--diff-filter=U"]))?;
        if !unresolved.trim().is_empty() {
            return Err(format!(
                "choose Mine or Theirs, or abort the merge, for: {}",
                unresolved.trim().replace('\n', ", ")
            ));
        }
        // `--literal-pathspecs`: a file name is never a pattern.
        output(
            self.git()
                .args(["--literal-pathspecs", "add", "--all", "--"])
                .args(paths),
        )?;
        // A merge is committed whole: Git takes no list of files for it.
        if self.merging()? {
            return output(self.git().args(["commit", "-m", message.trim()]));
        }
        output(
            self.git()
                .args(["--literal-pathspecs", "commit", "-m", message.trim(), "--"])
                .args(paths),
        )
    }

    /// Throws away what changed in one file since the last commit. A file
    /// Git does not track is deleted.
    pub fn discard(&self, change: &Change) -> Result<(), String> {
        let paths: Vec<&str> = change
            .from
            .iter()
            .chain([&change.path])
            .map(String::as_str)
            .collect();
        for path in paths {
            let tracked = run(self.git().args(["cat-file", "-e", &format!("HEAD:{path}")]))?
                .status
                .success();
            if tracked {
                output(self.git().args([
                    "--literal-pathspecs",
                    "restore",
                    "--source=HEAD",
                    "--staged",
                    "--worktree",
                    "--",
                    path,
                ]))?;
                continue;
            }
            // New since the last commit: out of the index, then off the disk.
            output(self.git().args([
                "--literal-pathspecs",
                "rm",
                "--cached",
                "--force",
                "--ignore-unmatch",
                "--quiet",
                "--",
                path,
            ]))?;
            let file = self.top.join(path);
            match std::fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("cannot delete {path}: {e}"))
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Whether a merge waits to be finished or given up.
    pub fn merging(&self) -> Result<bool, String> {
        Ok(run(self
            .git()
            .args(["rev-parse", "--verify", "-q", "MERGE_HEAD"]))?
        .status
        .success())
    }

    /// Merges `branch` into the current one. Conflicts are left in the files
    /// and said in the error.
    pub fn merge(&self, branch: &str) -> Result<String, String> {
        let branch = branch.trim();
        if branch.is_empty() || branch.starts_with('-') {
            return Err("that is not a branch name".to_string());
        }
        output(self.git().args(["merge", "--no-edit", branch]))
    }

    pub fn abort_merge(&self) -> Result<(), String> {
        output(self.git().args(["merge", "--abort"])).map(|_| ())
    }

    /// Settles a conflicted file with this branch's version (`ours`) or the
    /// one being merged in.
    pub fn resolve(&self, path: &str, ours: bool) -> Result<(), String> {
        let side = if ours { "--ours" } else { "--theirs" };
        output(
            self.git()
                .args(["--literal-pathspecs", "checkout", side, "--", path]),
        )?;
        output(self.git().args(["--literal-pathspecs", "add", "--", path])).map(|_| ())
    }

    /// Takes in the upstream's commits, merging when both sides have new
    /// ones. Conflicts are left in the files, as with `merge`.
    pub fn pull(&self) -> Result<String, String> {
        let status = self.status()?;
        let mut command = self.git();
        command.args(["pull", "--no-rebase", "--no-edit"]);
        if status.upstream.is_none() {
            if self.remote()?.is_none() {
                return Err("connect a remote repository first".to_string());
            }
            command.args(["origin", &status.branch]);
        }
        output(&mut command)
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

    #[test]
    fn stages_connects_a_remote_and_pulls_both_sides() {
        let root = std::env::temp_dir().join(format!("brusso-remote-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (remote, work, other) = (root.join("remote"), root.join("work"), root.join("other"));
        std::fs::create_dir_all(&remote).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        git(&remote, &["init", "--bare", "-b", "main"]);
        Repository::init(&work).unwrap();
        git(&work, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        assert_eq!(super::head_of(&work).as_deref(), Some("main"));
        let repository = Repository::find(&work).unwrap().unwrap();
        repository.set_identity("T", "t@example.invalid").unwrap();
        git(&work, &["config", "commit.gpgsign", "false"]);
        std::fs::write(work.join("a.bru"), "one\n").unwrap();

        let change = |r: &Repository| r.status().unwrap().changes.remove(0);
        assert!(!change(&repository).staged && change(&repository).unstaged);
        repository.stage(&["a.bru".into()]).unwrap();
        assert!(change(&repository).staged && !change(&repository).unstaged);
        // Unstaging works before the first commit too.
        repository.unstage(&["a.bru".into()]).unwrap();
        assert_eq!(change(&repository).code, '?');
        assert!(repository.commit_staged("first").is_err());
        repository.stage(&["a.bru".into()]).unwrap();
        repository.commit_staged("first").unwrap();

        assert_eq!(repository.remote().unwrap(), None);
        assert!(repository.pull().is_err());
        assert!(repository.set_remote("ext::sh -c true").is_err());
        repository.set_remote(remote.to_str().unwrap()).unwrap();
        repository.push().unwrap();
        assert_eq!(
            repository.status().unwrap().upstream.as_deref(),
            Some("origin/main")
        );
        assert_eq!(super::head_of(&work).as_deref(), Some("main"));

        // Both sides move on: the pull merges them.
        git(&root, &["clone", remote.to_str().unwrap(), "other"]);
        git(&other, &["config", "user.name", "U"]);
        git(&other, &["config", "user.email", "u@example.invalid"]);
        git(&other, &["config", "commit.gpgsign", "false"]);
        std::fs::write(other.join("b.bru"), "theirs\n").unwrap();
        git(&other, &["add", "b.bru"]);
        git(&other, &["commit", "-m", "theirs"]);
        git(&other, &["push"]);
        std::fs::write(work.join("a.bru"), "two\n").unwrap();
        repository.stage(&["a.bru".into()]).unwrap();
        repository.commit_staged("ours").unwrap();
        repository.pull().unwrap();
        assert!(work.join("b.bru").exists());
        repository.push().unwrap();

        // Changes set aside come back.
        std::fs::write(work.join("a.bru"), "three\n").unwrap();
        repository.stash().unwrap();
        assert_eq!(repository.stashes().unwrap().len(), 1);
        assert!(repository.status().unwrap().changes.is_empty());
        repository.stash_pop().unwrap();
        repository.discard_unstaged(&change(&repository)).unwrap();
        assert_eq!(
            std::fs::read_to_string(work.join("a.bru")).unwrap(),
            "two\n"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn discards_merges_and_clones() {
        let root = std::env::temp_dir().join(format!("brusso-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let work = root.join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-b", "main"]);
        git(&work, &["config", "user.name", "T"]);
        git(&work, &["config", "user.email", "t@example.invalid"]);
        git(&work, &["config", "commit.gpgsign", "false"]);
        let write = |name: &str, text: &str| std::fs::write(work.join(name), text).unwrap();
        let read = |name: &str| std::fs::read_to_string(work.join(name)).unwrap();
        write("a.bru", "one\n");
        let repository = Repository::find(&work).unwrap().unwrap();
        repository.commit("first", &["a.bru".into()]).unwrap();

        // Discarding brings a changed file back and removes a new one.
        write("a.bru", "changed\n");
        write("new.bru", "new\n");
        git(&work, &["mv", "a.bru", "moved.bru"]);
        for change in repository.status().unwrap().changes {
            repository.discard(&change).unwrap();
        }
        assert_eq!(read("a.bru"), "one\n");
        assert!(!work.join("moved.bru").exists() && !work.join("new.bru").exists());
        assert!(repository.status().unwrap().changes.is_empty());

        // A conflict is settled one file at a time, or given up.
        repository.switch("other", true).unwrap();
        write("a.bru", "theirs\n");
        repository.commit("theirs", &["a.bru".into()]).unwrap();
        repository.switch("main", false).unwrap();
        write("a.bru", "ours\n");
        repository.commit("ours", &["a.bru".into()]).unwrap();
        assert!(repository.merge("other").is_err());
        assert!(repository.merging().unwrap());
        assert_eq!(repository.status().unwrap().changes[0].code, 'U');
        // Conflict markers are never committed by accident.
        assert!(repository.commit("no", &["a.bru".into()]).is_err());
        assert!(repository.merging().unwrap());
        repository.abort_merge().unwrap();
        assert!(!repository.merging().unwrap());
        assert_eq!(read("a.bru"), "ours\n");

        assert!(repository.merge("other").is_err());
        repository.resolve("a.bru", false).unwrap();
        assert_eq!(read("a.bru"), "theirs\n");
        repository.commit("merged", &["a.bru".into()]).unwrap();
        assert!(!repository.merging().unwrap());

        let parent = root.join("clones");
        std::fs::create_dir_all(&parent).unwrap();
        let cloned = Repository::clone_into(work.to_str().unwrap(), &parent).unwrap();
        assert_eq!(cloned, parent.join("work"));
        assert_eq!(
            std::fs::read_to_string(cloned.join("a.bru")).unwrap(),
            "theirs\n"
        );
        assert!(Repository::clone_into(work.to_str().unwrap(), &parent).is_err());
        assert!(Repository::clone_into("--upload-pack=x", &parent).is_err());
        assert!(Repository::clone_into("ext::sh -c true", &parent).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
