use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

const MAX_BOARD: usize = 2 * 1024 * 1024;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    Queued,
    Active,
    Waiting,
    Done,
}

impl Status {
    pub const ALL: [Status; 4] = [Self::Queued, Self::Active, Self::Waiting, Self::Done];

    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Active => "Active",
            Self::Waiting => "Waiting",
            Self::Done => "Done",
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub name: String,
    pub agent: String,
    pub status: Status,
    pub percent: u8,
    pub worktree: Option<PathBuf>,
    pub checklist: Option<PathBuf>,
    pub notes: String,
    pub questions: String,
}

pub fn local_path(path: &Path) -> bool {
    if !path.is_absolute() || path.to_str().is_none() {
        return false;
    }
    #[cfg(windows)]
    {
        matches!(path.components().next(), Some(std::path::Component::Prefix(p))
            if matches!(p.kind(), std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    true
}

impl Job {
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.name.trim().is_empty(), "Give this job a name.");
        ensure!(self.percent <= 100, "Progress must be between 0 and 100.");
        for path in self.worktree.iter().chain(self.checklist.iter()) {
            ensure!(local_path(path), "Select absolute paths on a local disk.");
        }
        Ok(())
    }

    pub fn agent_name(&self) -> &str {
        if self.agent.trim().is_empty() {
            "Unassigned"
        } else {
            self.agent.trim()
        }
    }

    pub fn pending(&self) -> impl Iterator<Item = &str> {
        self.questions
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn choose_worktree(&mut self, path: PathBuf) {
        if self.name.trim().is_empty()
            && let Some(name) = path.file_name()
        {
            self.name = name.to_string_lossy().into_owned();
        }
        self.worktree = Some(path);
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Board {
    pub jobs: Vec<Job>,
}

impl Board {
    pub fn load(path: &Path) -> Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let mut data = Vec::new();
        file.take((MAX_BOARD + 1) as u64).read_to_end(&mut data)?;
        ensure!(data.len() <= MAX_BOARD, "Board exceeds 2 MiB.");
        let board: Self = serde_json::from_slice(&data).context("Invalid board data")?;
        for job in &board.jobs {
            job.validate()?;
        }
        Ok(board)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        for job in &self.jobs {
            job.validate()?;
        }
        let bytes = serde_json::to_vec_pretty(self)?;
        ensure!(
            bytes.len() <= MAX_BOARD,
            "Board exceeds 2 MiB. Shorten notes or remove completed jobs."
        );
        pulse_ui::save(path, bytes).context("Could not save the local board")
    }
}
