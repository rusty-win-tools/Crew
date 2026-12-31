#[path = "sources.rs"]
mod sources;

use anyhow::{Context, Result, bail, ensure};
use rusty_crew_engine::{
    board::{Board, Job, Status},
    git::Kind,
    report::{Filter, Report},
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

#[derive(Default)]
pub struct Engine {
    session: Option<Session>,
}

impl Engine {
    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        if self.session.is_none() {
            ensure!(
                request["op"] == "open",
                "Board session ended. Reopen Crew to reload your jobs."
            );
            self.session = Some(Session::open(crate::data_dir()?.join("board.json"))?);
        }
        self.session.as_mut().unwrap().handle(request)
    }
}

enum Event {
    Started(usize),
    Complete(Report),
}

struct Check {
    events: Receiver<Event>,
    current: Option<usize>,
    total: usize,
    started: usize,
}

struct Session {
    path: PathBuf,
    board: Board,
    report: Report,
    check: Option<Check>,
    history: Option<History>,
}

struct History {
    board: Board,
    index: usize,
    action: &'static str,
    redo: bool,
}

fn has_sources(job: &Job) -> bool {
    job.checklist.is_some() || job.worktree.is_some()
}

fn query(request: &Value) -> String {
    request["query"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase()
}

struct Page {
    offset: usize,
    count: usize,
    rows: Vec<Value>,
}

impl Page {
    const SIZE: usize = 30;

    fn new(request: &Value) -> Self {
        Self {
            offset: request["offset"].as_u64().unwrap_or_default() as usize,
            count: 0,
            rows: Vec::new(),
        }
    }

    fn add(&mut self, row: impl FnOnce() -> Value) {
        if self.count >= self.offset && self.rows.len() < Self::SIZE {
            self.rows.push(row());
        }
        self.count += 1;
    }

    fn finish(self) -> Value {
        json!({"rows":self.rows, "total":self.count, "size":Self::SIZE})
    }
}

impl Session {
    fn open(path: PathBuf) -> Result<Self> {
        let board = Board::load(&path).context(
            "Board unavailable. Your file was not replaced. Restore or move board.json and retry.",
        )?;
        for job in &board.jobs {
            Self::validate_paths(job)?;
        }
        let report = Report::idle(board.jobs.len());
        Ok(Self {
            path,
            board,
            report,
            check: None,
            history: None,
        })
    }

    fn validate_paths(job: &Job) -> Result<()> {
        ensure!(
            job.worktree
                .iter()
                .chain(&job.checklist)
                .all(|p| crate::store::local(p)),
            "Choose a worktree and task file on local drives."
        );
        if let Some(file) = &job.checklist {
            sources::task_extension(file)?;
        }
        Ok(())
    }

    fn index(&self, request: &Value) -> Result<usize> {
        let index: usize = serde_json::from_value(request["index"].clone())?;
        ensure!(index < self.board.jobs.len(), "Choose a job on this board.");
        Ok(index)
    }

    fn handle(&mut self, request: &Value) -> Result<Value> {
        match request["op"].as_str().unwrap_or_default() {
            "open" => Ok(json!({
                "filters":Filter::ALL.map(Filter::label),
                "statuses":Status::ALL.map(Status::label)
            })),
            "reviewSource" => sources::review(request),
            "save" | "remove" => self.save(request),
            "history" => self.history(),
            "board" => self.board_page(request),
            "detail" => Ok(self.detail(self.index(request)?)),
            "decisions" | "overlaps" => {
                if !request["index"].is_null() {
                    self.index(request)?;
                }
                Ok(if request["op"] == "decisions" {
                    self.decisions(request)
                } else {
                    self.overlaps(request)
                })
            }
            "paths" | "tasks" => Ok(self.items(request, self.index(request)?)),
            "check" => {
                let only = if request["index"].is_null() {
                    None
                } else {
                    Some(self.index(request)?)
                };
                self.start(only)?;
                self.poll()
            }
            "poll" => self.poll(),
            _ => bail!("Unknown Crew action."),
        }
    }

    fn save(&mut self, request: &Value) -> Result<Value> {
        ensure!(
            self.check.is_none(),
            "Wait for the current check to finish."
        );
        let mut next = self.board.clone();
        let removing = request["op"] == "remove";
        let index = if !removing && request["index"].is_null() {
            next.jobs.len()
        } else {
            self.index(request)?
        };
        if removing {
            next.jobs.remove(index);
        } else {
            let mut job: Job = serde_json::from_value(request["job"].clone())?;
            job.name = job.name.trim().to_owned();
            job.agent = job.agent.trim().to_owned();
            Self::validate_paths(&job)?;
            let current = self.board.jobs.get(index);
            if let Some(root) = &job.worktree
                && current.and_then(|old| old.worktree.as_ref()) != Some(root)
            {
                sources::worktree(root)?;
            }
            if let Some(file) = &job.checklist
                && current.and_then(|old| old.checklist.as_ref()) != Some(file)
            {
                sources::task_file(file)?;
            }
            ensure!(
                job.name.chars().count() <= 140
                    && job.agent.chars().count() <= 100
                    && job.notes.chars().count() <= 4096
                    && job.questions.chars().count() <= 4096,
                "Shorten the job name, agent, notes or decisions."
            );
            if index == next.jobs.len() {
                next.jobs.push(job);
            } else {
                next.jobs[index] = job;
            }
        }
        let action = if removing {
            "removal"
        } else if index == self.board.jobs.len() {
            "addition"
        } else {
            "edit"
        };
        if next != self.board {
            let board = self.replace(next, index)?;
            self.history = Some(History {
                board,
                index,
                action,
                redo: false,
            });
        }
        Ok(json!({"index":index, "count":self.board.jobs.len()}))
    }

    fn replace(&mut self, next: Board, index: usize) -> Result<Board> {
        ensure!(
            Board::load(&self.path)? == self.board,
            "The board changed in another window. Reopen Crew before saving."
        );
        next.save(&self.path)?;
        if next.jobs.len() < self.board.jobs.len() {
            self.report.invalidate(index, true);
        } else if next.jobs.len() > self.board.jobs.len() {
            self.report.rows.insert(index, Arc::default());
            self.report.by_job.insert(index, Vec::new());
            for shared in &mut self.report.shared {
                for job in &mut shared.jobs {
                    if *job >= index {
                        *job += 1;
                    }
                }
            }
        } else if self.board.jobs[index].worktree != next.jobs[index].worktree
            || self.board.jobs[index].checklist != next.jobs[index].checklist
        {
            self.report.invalidate(index, false);
        }
        Ok(std::mem::replace(&mut self.board, next))
    }

    fn history(&mut self) -> Result<Value> {
        ensure!(self.check.is_none(), "Wait for the check to finish.");
        let saved = self.history.as_ref().context("No board change to undo.")?;
        let index = saved.index;
        let action = saved.action;
        let redo = !saved.redo;
        let next = saved.board.clone();
        let board = self.replace(next, index)?;
        self.history = Some(History {
            board,
            index,
            action,
            redo,
        });
        Ok(json!({"index":index,"count":self.board.jobs.len()}))
    }

    fn start(&mut self, only: Option<usize>) -> Result<()> {
        ensure!(self.check.is_none(), "Already checking sources.");
        ensure!(!self.board.jobs.is_empty(), "Add a job first.");
        let mut jobs = self.board.jobs.clone();
        let old = self.report.rows.clone();
        let total = if only.is_some() { 1 } else { jobs.len() };
        let (sender, events) = mpsc::channel();
        thread::Builder::new()
            .name("crew-sources".into())
            .spawn(move || {
                let mut skipped = Vec::new();
                for (index, job) in jobs.iter_mut().enumerate() {
                    if only.is_some_and(|requested| requested != index) {
                        continue;
                    }
                    if let Some(path) = &job.worktree
                        && let Err(e) = sources::worktree(path)
                    {
                        skipped.push((index, format!("Worktree · {e:#}")));
                        job.worktree = None;
                    }
                    if let Some(path) = &job.checklist
                        && let Err(e) = sources::task_file(path)
                    {
                        skipped.push((index, format!("Task file · {e:#}")));
                        job.checklist = None;
                    }
                }
                let mut report = Report::refresh(&jobs, old, only, |index| {
                    let _ = sender.send(Event::Started(index));
                });
                for (index, message) in skipped {
                    if let Some(row) = Arc::get_mut(&mut report.rows[index]) {
                        row.errors.push(message);
                    }
                }
                let _ = sender.send(Event::Complete(report));
            })?;
        self.check = Some(Check {
            events,
            current: None,
            total,
            started: 0,
        });
        Ok(())
    }

    fn poll(&mut self) -> Result<Value> {
        while let Some(work) = &mut self.check {
            match work.events.try_recv() {
                Ok(Event::Started(index)) => {
                    work.started += 1;
                    work.current = Some(index);
                }
                Ok(Event::Complete(result)) => {
                    self.report = result;
                    self.check = None;
                }
                Err(TryRecvError::Empty) => {
                    return Ok(json!({
                        "busy":true, "started":work.started, "total":work.total,
                        "name":work.current.map(|i| &self.board.jobs[i].name)
                    }));
                }
                Err(TryRecvError::Disconnected) => {
                    self.check = None;
                    bail!("Source check interrupted. Refresh to retry.");
                }
            }
        }
        Ok(json!({"busy":false}))
    }

    fn board_page(&self, request: &Value) -> Result<Value> {
        let mut page = Page::new(request);
        let filter = Filter::ALL
            .into_iter()
            .find(|f| f.label() == request["filter"])
            .context("Choose a board filter.")?;
        let query = query(request);
        let mut decisions = 0;
        let mut unchecked = 0;
        for (i, job) in self.board.jobs.iter().enumerate() {
            let reading = &self.report.rows[i];
            let pending = reading.decisions(job);
            decisions += pending;
            let stale = has_sources(job) && reading.checked.is_none();
            unchecked += usize::from(stale);
            if self.report.matches(i, job, filter, &query) {
                page.add(|| json!({
                    "index":i,"name":job.name, "agent":job.agent_name(),"status":job.status.label(),
                    "percent":reading.progress(job),"pending":pending,"shared":self.report.by_job[i].len(),
                    "issues":reading.has_issue(),"unchecked":stale,
                    "paths":reading.repo.as_ref().map(|r|r.changes.len()), "tasks":reading.checklist.is_some()
                }));
            }
        }
        Ok(json!({
            "page":page.finish(), "count":self.board.jobs.len(), "decisions":decisions,
            "overlaps":self.report.shared.len(), "unchecked":unchecked,
            "history":self.history.as_ref().map(|h| format!("{} {}", if h.redo {"Redo"} else {"Undo"}, h.action))
        }))
    }

    fn detail(&self, index: usize) -> Value {
        let job = &self.board.jobs[index];
        let reading = &self.report.rows[index];
        let repo = reading.repo.as_ref().map(|repo| {
            json!({
                "branch": repo.branch, "head":repo.head, "upstream":repo.upstream,
                "divergence":repo.divergence, "staged":repo.totals.staged,
                "unstaged":repo.totals.unstaged, "untracked":repo.totals.untracked,
                "conflicts":repo.totals.conflicted, "paths":repo.changes.len()
            })
        });
        let checklist = reading.checklist.as_ref().map(|list| {
            json!({
                "done":list.done,"total":list.tasks.len()
            })
        });
        let questions: Vec<_> = job
            .pending()
            .map(|q| json!({"text":q}))
            .chain(
                reading
                    .checklist
                    .iter()
                    .flat_map(|list| &list.decisions)
                    .map(|q| json!({"line":q.line,"text":q.text})),
            )
            .take(5)
            .collect();
        json!({
            "job":job, "repo":repo, "checklist":checklist,
            "age":reading.checked.map(|a| a.elapsed().as_secs()),
            "pending":reading.decisions(job), "percent":reading.progress(job),
            "questions":questions,
            "shared":self.report.by_job[index].len(), "errors":reading.errors
        })
    }

    fn decisions(&self, request: &Value) -> Value {
        let mut page = Page::new(request);
        let query = query(request);
        for (index, job) in self.board.jobs.iter().enumerate() {
            if request["index"]
                .as_u64()
                .is_some_and(|other| other as usize != index)
            {
                continue;
            }
            let board = job
                .questions
                .lines()
                .enumerate()
                .map(|(i, text)| (Some(i + 1), None, text.trim()))
                .filter(|(_, _, text)| !text.is_empty());
            let file = self.report.rows[index]
                .checklist
                .iter()
                .flat_map(|list| &list.decisions)
                .map(|q| (None, Some(q.line), q.text.as_str()));
            let matches = job.name.to_lowercase().contains(&query)
                || job.agent_name().to_lowercase().contains(&query);
            for (board_line, line, text) in board.chain(file) {
                if matches || text.to_lowercase().contains(&query) {
                    page.add(|| {
                        json!({
                            "index":index,"job":job.name,"agent":job.agent_name(),
                            "line":line,"boardLine":board_line,"text":text
                        })
                    });
                }
            }
        }
        page.finish()
    }

    fn overlaps(&self, request: &Value) -> Value {
        let mut page = Page::new(request);
        let query = query(request);
        let owner = request["index"].as_u64().map(|i| i as usize);
        for shared in &self.report.shared {
            if owner.is_some_and(|index| !shared.jobs.contains(&index)) {
                continue;
            }
            let path_match = shared.path.to_lowercase().contains(&query);
            for &index in &shared.jobs {
                let job = &self.board.jobs[index];
                if Some(index) != owner
                    && (path_match
                        || job.name.to_lowercase().contains(&query)
                        || job.agent_name().to_lowercase().contains(&query))
                {
                    let branch = self.report.rows[index].repo.as_ref().map(|r| &r.branch);
                    page.add(|| {
                        json!({
                            "index":index, "job":job.name, "agent":job.agent_name(),
                            "path":shared.path, "count":shared.jobs.len(), "branch":branch
                        })
                    });
                }
            }
        }
        page.finish()
    }

    fn items(&self, request: &Value, index: usize) -> Value {
        let mut page = Page::new(request);
        let query = query(request);
        let reading = &self.report.rows[index];
        if request["op"] == "tasks" {
            for task in reading.checklist.iter().flat_map(|list| &list.tasks) {
                if (!task.done || request["openOnly"] != true)
                    && task.text.to_lowercase().contains(&query)
                {
                    page.add(|| json!({"line":task.line,"text":task.text,"done":task.done}));
                }
            }
        } else {
            for change in reading.repo.iter().flat_map(|repo| &repo.changes) {
                let kind = match change.kind {
                    Kind::Tracked => "Tracked",
                    Kind::Untracked => "Untracked",
                    Kind::Conflict => "Unmerged",
                };
                let included = match request["change"].as_str() {
                    Some("Staged") => change.kind == Kind::Tracked && !change.code.starts_with('.'),
                    Some("Unstaged") => change.kind == Kind::Tracked && !change.code.ends_with('.'),
                    None | Some("All changes") => true,
                    Some(filter) => filter == kind,
                };
                if included
                    && change
                        .paths()
                        .any(|path| path.to_lowercase().contains(&query))
                {
                    page.add(
                        || json!({"path":change.path, "label":change.label(), "code":change.code, "kind":kind}),
                    );
                }
            }
        }
        page.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_crew_engine::{
        git::{Change, Repository, Totals},
        report::Reading,
    };
    use std::{
        fs,
        time::{Duration, Instant},
    };

    fn session(label: &str) -> Session {
        let path = PathBuf::from("src").join(format!(".{label}-{}.json", std::process::id()));
        assert!(!path.exists());
        Session::open(path).unwrap()
    }

    #[test]
    fn source_review_checks_a_single_local_input_without_saving_or_running_git() {
        let mut app = session("attach");
        let root = std::path::absolute(app.path.with_extension("worktree")).unwrap();
        fs::create_dir(&root).unwrap();
        let list = root.join("tasks.MD");
        let invalid = root.join("wrong.rs");
        fs::write(&list, "- [ ] Review").unwrap();
        fs::write(&invalid, "Not a task extension").unwrap();
        for paths in [
            json!([]),
            json!([root]),
            json!([invalid]),
            json!([list, root]),
            json!([r"\\server\share\abc.md"]),
        ] {
            assert!(
                app.handle(&json!({"op":"reviewSource","paths":paths}))
                    .is_err()
            );
        }
        fs::create_dir(root.join(".git")).unwrap();
        assert_eq!(
            app.handle(&json!({"op":"reviewSource","paths":[root]}))
                .unwrap()["folder"],
            true
        );
        let request = json!({"op":"reviewSource","paths":[list]});
        assert_eq!(app.handle(&request).unwrap()["folder"], false);
        assert!(
            app.handle(&json!({"op":"reviewSource","paths":[list],"kind":"folder"}))
                .is_err()
        );
        for bad in [vec![0xff], vec![0; 4], vec![b'a'; 1024 * 1024 + 1]] {
            fs::write(&list, bad).unwrap();
            assert!(app.handle(&request).is_err());
        }
        let job = Job {
            name: "Invalid".into(),
            checklist: Some(list.clone()),
            ..Default::default()
        };
        assert!(app.handle(&json!({"op":"save","job":job})).is_err());
        assert!(!app.path.exists() && app.board.jobs.is_empty() && app.check.is_none());
        fs::remove_file(list).unwrap();
        fs::remove_file(invalid).unwrap();
        fs::remove_dir(root.join(".git")).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn filtered_decisions_preserve_the_exact_editable_line_and_source_job() {
        let mut app = session("decisions");
        for name in ["First", "Second"] {
            let job = Job {
                name: name.into(),
                questions: "Other\r\n  Release? \r\n\r\n  Release? \r\n".into(),
                ..Job::default()
            };
            app.handle(&json!({"op":"save","job":job})).unwrap();
        }
        let matches = app.decisions(&json!({"query":"release","index":1}));
        assert_eq!(matches["total"], 2);
        let rows = &matches["rows"];
        assert_eq!(rows[0]["boardLine"], 2);
        assert_eq!(rows[1]["boardLine"], 4);
        assert_eq!(rows[1]["index"], 1);
        assert!(rows[1]["line"].is_null());
        fs::remove_file(app.path).unwrap();
    }

    #[test]
    fn task_files_only_change_progress_on_request_and_are_never_edited() {
        let mut app = session("tasks");
        let file = std::path::absolute(app.path.with_extension("md")).unwrap();
        let contents = "- [x] First task\n- [ ] Decision: Adopt the format?\n```\n- [x] Example\n```\n? Review date?";
        fs::write(&file, contents).unwrap();
        let job = Job {
            name: "Parser".into(),
            percent: 17,
            questions: "Choose a reviewer".into(),
            checklist: Some(file.clone()),
            ..Job::default()
        };
        app.handle(&json!({"op":"save","job":job})).unwrap();
        let mut app = Session::open(app.path).unwrap();
        let board = app
            .handle(&json!({"op":"board","filter":"All jobs"}))
            .unwrap();
        assert_eq!(board["unchecked"], 1);
        assert_eq!(board["page"]["rows"][0]["percent"], 17);
        assert_eq!(board["decisions"], 1);
        app.start(Some(0)).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while app.poll().unwrap()["busy"] == true {
            assert!(Instant::now() < until);
            thread::yield_now();
        }
        assert_eq!(app.detail(0)["percent"], 50);
        assert_eq!(app.decisions(&json!({}))["total"], 3);
        assert_eq!(
            app.decisions(&json!({"query":"FORMAT"}))["rows"][0]["line"],
            2
        );
        assert_eq!(
            app.items(&json!({"op":"tasks","openOnly":true}), 0)["total"],
            1
        );
        assert_eq!(app.detail(0)["questions"][1]["line"], 2);
        let mut changed = job;
        changed.notes = "New note".into();
        app.handle(&json!({"op":"save","index":0,"job":changed}))
            .unwrap();
        assert_eq!(app.detail(0)["percent"], 50);
        app.handle(&json!({"op":"history"})).unwrap();
        assert_eq!(app.detail(0)["job"]["notes"], "");
        assert_eq!(app.detail(0)["percent"], 50);
        app.handle(&json!({"op":"history"})).unwrap();
        assert_eq!(app.detail(0)["job"]["notes"], "New note");
        app.handle(&json!({"op":"remove","index":0})).unwrap();
        assert!(app.board.jobs.is_empty());
        app.handle(&json!({"op":"history"})).unwrap();
        assert_eq!(app.detail(0)["percent"], 17);
        assert!(app.check.is_none() && app.detail(0)["age"].is_null());
        assert_eq!(fs::read_to_string(&file).unwrap(), contents);
        fs::remove_file(file).unwrap();
        fs::remove_file(app.path).unwrap();
    }

    fn reading(root: &str, path: &str, from: Option<&str>) -> Arc<Reading> {
        let mut reading = Reading::default();
        reading.repo = Some(Repository {
            common: root.into(),
            branch: "topic".into(),
            head: "local".into(),
            divergence: None,
            upstream: None,
            totals: Totals::default(),
            changes: vec![Change {
                kind: Kind::Tracked,
                code: "M.".into(),
                path: path.into(),
                from: from.map(str::to_owned),
            }],
        });
        Arc::new(reading)
    }

    #[test]
    fn synthetic_worktrees_link_both_rename_ends_but_not_separate_clones() {
        let mut app = session("links");
        for name in ["Manual", "A", "B", "Clone"] {
            let job = Job {
                name: name.into(),
                ..Job::default()
            };
            app.handle(&json!({"op":"save","job":job})).unwrap();
        }
        let readings = vec![
            Arc::default(),
            reading("root", "new.rs", Some("Old.rs")),
            reading("root", "old.rs", None),
            reading("clone", "new.rs", None),
        ];
        app.report = Report::refresh(&app.board.jobs, readings, Some(0), |_| {});
        let overlaps = app.overlaps(&json!({"query":"old.rs"}));
        assert_eq!(overlaps["total"], 2);
        assert_eq!(overlaps["rows"][1]["job"], "B");
        let linked = app.overlaps(&json!({"index":2}));
        assert_eq!(linked["total"], 1);
        assert_eq!(linked["rows"][0]["branch"], "topic");
        assert_eq!(linked["rows"][0]["index"], 1);
        assert_eq!(
            app.items(&json!({"op":"paths","change":"Staged"}), 1)["total"],
            1
        );
        assert_eq!(
            app.items(&json!({"op":"paths","change":"Unstaged"}), 1)["total"],
            0
        );
        assert_eq!(
            app.items(&json!({"op":"paths","query":"old.rs"}), 1)["rows"][0]["path"],
            "new.rs"
        );
        app.handle(&json!({"op":"remove","index":0})).unwrap();
        assert_eq!(app.overlaps(&json!({"index":0}))["rows"][0]["job"], "B");
        app.handle(&json!({"op":"history"})).unwrap();
        assert_eq!(app.overlaps(&json!({"index":1}))["rows"][0]["job"], "B");
        app.handle(&json!({"op":"remove","index":1})).unwrap();
        assert_eq!(app.overlaps(&json!({}))["total"], 0);
        fs::remove_file(app.path).unwrap();
    }

    #[test]
    fn conflicting_writes_and_network_paths_are_rejected_without_inspecting_sources() {
        let mut app = session("conflict");
        let mut second = Session::open(app.path.clone()).unwrap();
        let mut job = Job {
            name: "Offline".into(),
            ..Job::default()
        };
        app.handle(&json!({"op":"save","job":job})).unwrap();
        assert!(second.handle(&json!({"op":"save","job":job})).is_err());
        job.worktree = Some(r"\\server\folder".into());
        assert!(app.handle(&json!({"op":"save","job":job})).is_err());
        assert_eq!(Board::load(&app.path).unwrap().jobs.len(), 1);
        fs::remove_file(app.path).unwrap();
    }
}
