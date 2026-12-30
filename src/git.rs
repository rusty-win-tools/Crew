use crate::board::local_path;
use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    str,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tracked,
    Untracked,
    Conflict,
}

#[derive(Debug)]
pub struct Change {
    pub kind: Kind,
    pub code: String,
    pub path: String,
    pub from: Option<String>,
}

impl Change {
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.path.as_str()).chain(self.from.as_deref())
    }

    pub fn label(&self) -> String {
        match &self.from {
            Some(old) => format!("{old}  →  {}", self.path),
            None => self.path.clone(),
        }
    }
}

#[derive(Debug, Default)]
pub struct Totals {
    pub staged: usize,
    pub unstaged: usize,
    pub untracked: usize,
    pub conflicted: usize,
}

#[derive(Debug)]
pub struct Repository {
    pub common: PathBuf,
    pub branch: String,
    pub head: String,
    pub upstream: Option<String>,
    pub divergence: Option<String>,
    pub changes: Vec<Change>,
    pub totals: Totals,
}

pub(crate) fn command(root: &Path) -> Result<Command> {
    let path = env::var_os("PATH")
        .context("PATH is unavailable. Install Git for Windows and restart Crew.")?;
    let exe = if cfg!(windows) { "git.exe" } else { "git" };
    let program = env::split_paths(&path)
        .filter(|dir| local_path(dir))
        .map(|dir| dir.join(exe))
        .find(|file| file.is_file())
        .context("Git not found on PATH. Install recent Git for Windows, then restart Crew.")?;
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    // No inherited Git overrides, user config, hooks, network fetches or optional index writes.
    cmd.env_clear().env("PATH", path);
    if let Some(parent) = root.parent() {
        cmd.env("GIT_CEILING_DIRECTORIES", parent);
    }
    for key in ["SystemRoot", "WINDIR"] {
        if let Some(value) = env::var_os(key) {
            cmd.env(key, value);
        }
    }
    // HEAD is a file (or .git itself is a file), never a valid parent for config or hooks.
    let disabled = root.join(".git").join("HEAD").join("disabled");
    cmd.env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", &disabled)
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .stdin(Stdio::null())
        .args(["--no-pager", "--no-optional-locks", "--no-lazy-fetch", "-C"])
        .arg(root)
        .arg("-c")
        .arg(format!("core.hooksPath={}", disabled.display()))
        .arg("-c")
        .arg(format!("core.excludesFile={}", disabled.display()))
        .arg("-c")
        .arg(format!("core.attributesFile={}", disabled.display()))
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
            "-c",
            "submodule.recurse=false",
            "-c",
            "status.submoduleSummary=false",
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
        ]);
    Ok(cmd)
}

fn output(root: &Path, args: &[&str]) -> Result<Output> {
    command(root)?
        .args(args)
        .output()
        .context("Cannot start Git for Windows")
}

fn checked(out: Output) -> Result<Vec<u8>> {
    if !out.status.success() {
        let error: String = String::from_utf8_lossy(&out.stderr)
            .chars()
            .take(500)
            .collect();
        bail!(
            "Git failed ({}): {}. Check the folder and use recent Git for Windows.",
            out.status,
            error.trim()
        );
    }
    Ok(out.stdout)
}

fn canonical(root: &Path) -> Result<PathBuf> {
    ensure!(local_path(root), "Select a local Git worktree.");
    let path = fs::canonicalize(root).context("Cannot resolve the worktree or Git directory")?;
    ensure!(local_path(&path), "Network paths are not supported.");
    Ok(path)
}

pub fn inspect(root: &Path) -> Result<Repository> {
    let expected = canonical(root)?;
    let marker = fs::symlink_metadata(root.join(".git"))
        .context("Select the worktree root, containing its own .git folder or file")?;
    ensure!(
        marker.is_dir() || marker.is_file(),
        "Expected a regular .git folder or file."
    );

    // A status operation may invoke custom clean/process drivers. Don't run those commands.
    let config = output(
        root,
        &[
            "config",
            "--no-includes",
            "--name-only",
            "--get-regexp",
            r"^(include\.path|includeif\..*\.path|filter\..*\.(clean|process)|diff\..*\.(command|textconv))$",
        ],
    )?;
    if config.status.success() {
        bail!(
            "Skipped status: this worktree configures an include or external filter/diff driver. Crew does not run repository commands."
        );
    } else if config.status.code() != Some(1) {
        checked(config)?;
    }

    let paths = checked(output(
        root,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-common-dir",
        ],
    )?)?;
    let mut paths = str::from_utf8(&paths)?.lines();
    let top = canonical(Path::new(
        paths.next().context("Missing Git worktree path")?,
    ))?;
    ensure!(
        top == expected,
        "Git reports a different root. Select the worktree root directly."
    );
    let common = canonical(Path::new(
        paths.next().context("Missing common Git directory")?,
    ))?;
    let status = checked(output(
        root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--renames",
            "--untracked-files=all",
            "--ignore-submodules=all",
        ],
    )?)?;
    ensure!(
        status.len() <= 16 * 1024 * 1024,
        "Git status exceeds 16 MiB. No partial results are shown."
    );
    parse(common, &status)
}

fn parse(common: PathBuf, bytes: &[u8]) -> Result<Repository> {
    let text = str::from_utf8(bytes).context("Git returned a non-UTF-8 path")?;
    let mut records = text.split_terminator('\0');
    let mut repo = Repository {
        common,
        branch: String::new(),
        head: String::new(),
        upstream: None,
        divergence: None,
        changes: Vec::new(),
        totals: Totals::default(),
    };
    while let Some(raw) = records.next() {
        if let Some(header) = raw.strip_prefix("# ") {
            if let Some((key, value)) = header.split_once(' ') {
                match key {
                    "branch.head" => repo.branch = value.to_owned(),
                    "branch.oid" => repo.head = value.to_owned(),
                    "branch.upstream" => repo.upstream = Some(value.to_owned()),
                    "branch.ab" => repo.divergence = Some(value.to_owned()),
                    _ => {}
                }
            }
            continue;
        }
        let (kind, code, path, from) = if let Some(path) = raw.strip_prefix("? ") {
            repo.totals.untracked += 1;
            (Kind::Untracked, "??", path, None)
        } else {
            // Porcelain v2 with -z keeps spaces, tabs and rename source paths unambiguous.
            let (kind, fields) = match raw.as_bytes().first() {
                Some(b'1') => (Kind::Tracked, 9),
                Some(b'2') => (Kind::Tracked, 10),
                Some(b'u') => (Kind::Conflict, 11),
                _ => bail!("Unexpected Git status record."),
            };
            let tokens: Vec<_> = raw.splitn(fields, ' ').collect();
            ensure!(
                tokens.len() == fields && tokens[1].len() == 2,
                "Incomplete Git status record."
            );
            let code = tokens[1];
            if kind == Kind::Conflict {
                repo.totals.conflicted += 1;
            } else {
                repo.totals.staged += usize::from(!code.starts_with('.'));
                repo.totals.unstaged += usize::from(!code.ends_with('.'));
            }
            let from = if fields == 10 {
                Some(records.next().context("Missing rename source")?.to_owned())
            } else {
                None
            };
            (kind, code, tokens[fields - 1], from)
        };
        ensure!(!path.is_empty(), "Missing Git path.");
        repo.changes.push(Change {
            kind,
            code: code.to_owned(),
            path: path.to_owned(),
            from,
        });
    }
    ensure!(
        !repo.branch.is_empty(),
        "Git did not report the current branch."
    );
    Ok(repo)
}
