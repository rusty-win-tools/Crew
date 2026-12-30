use crate::{
    board::{Job, Status},
    git::{self, Repository},
    tasks::Checklist,
};
use std::{collections::BTreeMap, sync::Arc, time::Instant};

#[derive(Default, Debug)]
pub struct Reading {
    pub checked: Option<Instant>,
    pub repo: Option<Repository>,
    pub checklist: Option<Checklist>,
    pub errors: Vec<String>,
    search: String,
}

impl Reading {
    fn inspect(job: &Job) -> Self {
        let mut result = Self::default();
        if let Some(path) = &job.worktree {
            match git::inspect(path) {
                Ok(repo) => {
                    result.index(&repo.branch);
                    result.index(&repo.head);
                    if let Some(upstream) = &repo.upstream {
                        result.index(upstream);
                    }
                    for change in &repo.changes {
                        for path in change.paths() {
                            result.index(path);
                        }
                    }
                    result.repo = Some(repo);
                }
                Err(e) => result.errors.push(format!("Worktree · {e:#}")),
            }
        }
        if let Some(path) = &job.checklist {
            match Checklist::read(path) {
                Ok(list) => {
                    for task in &list.tasks {
                        result.index(&task.text);
                    }
                    for q in &list.decisions {
                        result.index(&q.text);
                    }
                    result.checklist = Some(list);
                }
                Err(e) => result.errors.push(format!("Task file · {e:#}")),
            }
        }
        result.checked = Some(Instant::now());
        result
    }

    fn index(&mut self, s: &str) {
        self.search.push_str(&s.to_lowercase());
        self.search.push('\n');
    }

    pub fn progress(&self, job: &Job) -> u8 {
        self.checklist
            .as_ref()
            .filter(|list| !list.tasks.is_empty())
            .map_or(job.percent, |list| {
                (list.done * 100 / list.tasks.len()) as u8
            })
    }

    pub fn decisions(&self, job: &Job) -> usize {
        job.pending().count()
            + self
                .checklist
                .as_ref()
                .map_or(0, |list| list.decisions.len())
    }

    pub fn has_issue(&self) -> bool {
        !self.errors.is_empty() || self.repo.as_ref().is_some_and(|r| r.totals.conflicted > 0)
    }

    pub fn matches(&self, job: &Job, needle: &str) -> bool {
        let needle = needle.trim().to_lowercase();
        needle.is_empty()
            || self.search.contains(&needle)
            || [
                job.name.as_str(),
                job.agent_name(),
                job.status.label(),
                &job.notes,
                &job.questions,
            ]
            .iter()
            .any(|s| s.to_lowercase().contains(&needle))
            || job
                .worktree
                .iter()
                .chain(&job.checklist)
                .any(|p| p.to_string_lossy().to_lowercase().contains(&needle))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct SharedPath {
    pub path: String,
    pub jobs: Vec<usize>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Open,
    Decisions,
    Overlaps,
    Issues,
    Done,
}

impl Filter {
    pub const ALL: [Filter; 6] = [
        Self::All,
        Self::Open,
        Self::Decisions,
        Self::Overlaps,
        Self::Issues,
        Self::Done,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All jobs",
            Self::Open => "Not done",
            Self::Decisions => "Decisions",
            Self::Overlaps => "Overlaps",
            Self::Issues => "Errors / conflicts",
            Self::Done => "Done",
        }
    }
}

#[derive(Default)]
pub struct Report {
    pub rows: Vec<Arc<Reading>>,
    pub shared: Vec<SharedPath>,
    pub by_job: Vec<Vec<usize>>,
}

impl Report {
    pub fn idle(count: usize) -> Self {
        Self {
            rows: vec![Arc::default(); count],
            shared: Vec::new(),
            by_job: vec![Vec::new(); count],
        }
    }

    pub fn refresh(
        jobs: &[Job],
        mut rows: Vec<Arc<Reading>>,
        only: Option<usize>,
        mut started: impl FnMut(usize),
    ) -> Self {
        rows.resize_with(jobs.len(), Arc::default);
        for (i, job) in jobs.iter().enumerate() {
            if only.is_none_or(|index| index == i) {
                started(i);
                rows[i] = Arc::new(Reading::inspect(job));
            }
        }

        // Worktrees share an object database, not necessarily a branch or a folder name.
        // Count each participating job once, including both endpoints of a rename.
        let mut groups = BTreeMap::new();
        for (i, row) in rows.iter().enumerate() {
            if let Some(repo) = &row.repo {
                let family = groups.entry(&repo.common).or_insert_with(BTreeMap::new);
                for path in repo.changes.iter().flat_map(|c| c.paths()) {
                    let hit = family
                        .entry(path.to_lowercase())
                        .or_insert_with(|| SharedPath {
                            path: path.to_owned(),
                            jobs: Vec::new(),
                        });
                    if hit.jobs.last() != Some(&i) {
                        hit.jobs.push(i);
                    }
                }
            }
        }
        let shared = groups
            .into_values()
            .flat_map(BTreeMap::into_values)
            .filter(|hit| hit.jobs.len() > 1)
            .collect();
        let mut report = Self {
            rows,
            shared,
            by_job: Vec::new(),
        };
        report.reindex();
        report
    }

    fn reindex(&mut self) {
        self.by_job = vec![Vec::new(); self.rows.len()];
        for (index, path) in self.shared.iter().enumerate() {
            for &job in &path.jobs {
                self.by_job[job].push(index);
            }
        }
    }

    pub fn invalidate(&mut self, index: usize, remove: bool) {
        if remove {
            self.rows.remove(index);
        } else if index == self.rows.len() {
            self.rows.push(Arc::default());
        } else {
            self.rows[index] = Arc::default();
        }
        self.shared.retain_mut(|hit| {
            hit.jobs.retain(|&job| job != index);
            if remove {
                for job in &mut hit.jobs {
                    if *job > index {
                        *job -= 1;
                    }
                }
            }
            hit.jobs.len() > 1
        });
        self.reindex();
    }

    pub fn matches(&self, i: usize, job: &Job, filter: Filter, needle: &str) -> bool {
        let reading = &self.rows[i];
        let category = match filter {
            Filter::All => true,
            Filter::Open => job.status != Status::Done,
            Filter::Done => job.status == Status::Done,
            Filter::Decisions => reading.decisions(job) > 0,
            Filter::Overlaps => !self.by_job[i].is_empty(),
            Filter::Issues => reading.has_issue(),
        };
        category && reading.matches(job, needle)
    }
}
