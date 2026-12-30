#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod editor;
mod views;

use crew::{
    board::{Board, Job, local_path},
    report::Report,
};
use editor::Editor;
use pulse_ui::{self as ui, Shell, eframe, egui::*};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

const INTERVAL: Duration = Duration::from_secs(60);

fn main() {
    ui::run("Crew", |_, shell| {
        let mut app = Crew {
            path: shell.dir.join("board.json"),
            shell,
            board: Board::default(),
            report: Report::default(),
            load_error: None,
            nav: 0,
            view: views::View::default(),
            editor: None,
            checking: None,
            automatic: false,
            next_check: Instant::now() + INTERVAL,
        };
        app.restore();
        app
    });
}

enum Action {
    Add,
    Edit(usize),
    Remove(usize),
    Refresh(Option<usize>),
    Jump(usize, Option<String>),
    Retry,
}

enum Event {
    Started(usize),
    Complete(Report),
}

struct Work {
    rx: Receiver<Event>,
    total: usize,
    started: usize,
    current: Option<usize>,
}

struct Crew {
    shell: Shell,
    path: PathBuf,
    board: Board,
    report: Report,
    load_error: Option<String>,
    nav: usize,
    view: views::View,
    editor: Option<Editor>,
    checking: Option<Work>,
    automatic: bool,
    next_check: Instant,
}

impl Crew {
    fn restore(&mut self) {
        match Board::load(&self.path) {
            Ok(board) => {
                self.load_error = None;
                self.report = Report::idle(board.jobs.len());
                self.board = board;
            }
            Err(e) => self.load_error = Some(format!("{e:#}")),
        }
    }

    fn refresh(&mut self, ctx: &Context, only: Option<usize>) {
        if self.checking.is_some() || self.editor.is_some() || self.board.jobs.is_empty() {
            return;
        }
        let jobs = self.board.jobs.clone();
        let old = self.report.rows.clone();
        let total = if only.is_some() { 1 } else { jobs.len() };
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        match thread::Builder::new().spawn(move || {
            let report = Report::refresh(&jobs, old, only, |i| {
                let _ = tx.send(Event::Started(i));
                ctx.request_repaint();
            });
            let _ = tx.send(Event::Complete(report));
            ctx.request_repaint();
        }) {
            Ok(_) => {
                self.checking = Some(Work {
                    rx,
                    total,
                    started: 0,
                    current: None,
                })
            }
            Err(e) => {
                self.automatic = false;
                self.shell.notice(format!("Cannot start check: {e}"));
            }
        }
    }

    fn poll(&mut self) {
        while let Some(work) = &mut self.checking {
            match work.rx.try_recv() {
                Ok(Event::Started(index)) => {
                    work.started += 1;
                    work.current = Some(index);
                }
                Ok(Event::Complete(report)) => {
                    self.report = report;
                    self.checking = None;
                    self.next_check = Instant::now() + INTERVAL;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.checking = None;
                    self.automatic = false;
                    self.shell.notice("Check interrupted. Refresh to retry.");
                }
            }
        }
    }

    fn save(&mut self, ctx: &Context) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let index = editor.index;
        let remove = editor.remove;
        let mut next = self.board.clone();
        if remove {
            next.jobs.remove(index);
        } else {
            let mut job = editor.draft.clone();
            job.name = job.name.trim().to_owned();
            job.agent = job.agent.trim().to_owned();
            if index == next.jobs.len() {
                next.jobs.push(job);
            } else {
                next.jobs[index] = job;
            }
        }
        if let Err(e) = next.save(&self.path) {
            editor.error = Some(format!("{e:#}"));
            return;
        }
        self.board = next;
        self.editor = None;
        self.report.invalidate(index, remove);
        self.nav = 0;
        self.view = views::View::default();
        if remove {
            self.automatic &= !self.board.jobs.is_empty();
            self.shell
                .notice("Removed from the board. Source files were not changed.");
        } else {
            self.view.open(index, None);
            let job = &self.board.jobs[index];
            if job.worktree.is_some() || job.checklist.is_some() {
                self.refresh(ctx, Some(index));
            }
            self.shell.notice("Job saved to this PC.");
        }
    }

    fn drops(&mut self, ctx: &Context) {
        let mut paths = ui::dropped(ctx);
        if paths.is_empty() {
            return;
        }
        if paths.len() > 1
            || self.checking.is_some()
            || self.editor.as_ref().is_some_and(|d| d.remove)
        {
            self.shell
                .notice("Drop one folder or task file while the board is idle.");
            return;
        }
        let Some(path) = paths.pop().filter(|p| local_path(p)) else {
            self.shell.notice("Select a local folder or task file.");
            return;
        };
        let dialog = self
            .editor
            .get_or_insert_with(|| Editor::new(self.board.jobs.len(), Job::default(), false));
        if path.is_dir() {
            dialog.draft.choose_worktree(path);
        } else {
            if dialog.draft.name.is_empty()
                && let Some(stem) = path.file_stem()
            {
                dialog.draft.name = stem.to_string_lossy().into_owned();
            }
            dialog.draft.checklist = Some(path);
        }
    }

    fn dispatch(&mut self, ctx: &Context, action: Action) {
        match action {
            Action::Retry => self.restore(),
            Action::Add => {
                self.editor = Some(Editor::new(self.board.jobs.len(), Job::default(), false))
            }
            Action::Edit(i) | Action::Remove(i) => {
                self.editor = Some(Editor::new(
                    i,
                    self.board.jobs[i].clone(),
                    matches!(action, Action::Remove(_)),
                ));
            }
            Action::Refresh(index) => self.refresh(ctx, index),
            Action::Jump(i, path) => {
                self.view.open(i, path);
                self.nav = 0;
            }
        }
    }
}

impl eframe::App for Crew {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.poll();
        if ctx.input(|i| i.viewport().close_requested())
            && (self.checking.is_some() || self.editor.is_some())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.shell
                .notice("Finish the check or close the editor before exiting.");
        }
        if self.load_error.is_none() {
            self.drops(ctx);
        }
        let busy = self.checking.is_some();
        let editable = !busy && self.editor.is_none() && self.load_error.is_none();
        let mut action = None;
        if editable {
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::N)) {
                action = Some(Action::Add);
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F5))
                || (self.automatic && Instant::now() >= self.next_check)
            {
                action = Some(Action::Refresh(None));
            }
            if self.automatic {
                ctx.request_repaint_after(
                    self.next_check.saturating_duration_since(Instant::now()),
                );
            }
        }
        self.shell.nav(
            ctx,
            &mut self.nav,
            &[
                ("\u{e80a}", "Board"),
                ("\u{e946}", "Decisions"),
                ("\u{e8c9}", "Overlaps"),
            ],
            "Ctrl+N   New job\nCtrl+F   Filter\nF5   Refresh all",
        );
        let t = self.shell.t;
        ui::body(t).show(ctx, |ui| {
            if let Some(problem) = &self.load_error {
                ui.heading("Board unavailable");
                ui.colored_label(t.danger, problem);
                ui.label("The saved board has not been overwritten. Restore or move this file and retry:");
                ui.monospace(self.path.display().to_string());
                if ui::primary(ui, t, "Retry").clicked() { action = Some(Action::Retry); }
                return;
            }
            ui::header(ui, ["Mission board", "Pending decisions", "Shared paths"][self.nav], |ui| {
                ui.add_enabled_ui(editable, |ui| {
                    if ui::primary(ui, t, "New job").on_hover_text("Ctrl+N").clicked() {
                        action = Some(Action::Add);
                    }
                    if ui.add_enabled(!self.board.jobs.is_empty(), Button::new("Refresh all"))
                        .on_hover_text("Check every saved worktree and task file (F5)").clicked() {
                        action = Some(Action::Refresh(None));
                    }
                });
            });
            if self.board.jobs.is_empty() {
                ui.add_space(22.);
                ui::empty(ui, t, "\u{e8f1}", "Choose the jobs to follow",
                    "Add a job or drop a Git worktree folder or UTF-8 task file. Name the agent, track progress and flag decisions. Crew only checks sources you explicitly save.");
                ui.vertical_centered(|ui| {
                    if ui::primary(ui, t, "Add your first job").clicked() { action = Some(Action::Add); }
                });
                return;
            }
            if let Some(work) = &self.checking {
                ui.horizontal(|ui| {
                    ui.spinner();
                    let name = work.current.map_or("", |i| self.board.jobs[i].name.as_str());
                    ui.add(Label::new(format!("Checking {}/{}  ·  {name}", work.started, work.total)).truncate());
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    let decisions: usize = self.report.rows.iter().zip(&self.board.jobs).map(|(r,j)| r.decisions(j)).sum();
                    ui::badge(ui, t, &format!("{} jobs", self.board.jobs.len()));
                    ui.label(ui::small(t, format!("{decisions} decisions   ·   {} shared paths", self.report.shared.len())));
                    if ui.checkbox(&mut self.automatic, "Refresh every minute")
                        .on_hover_text("Check saved sources now and once a minute during this session").changed()
                        && self.automatic {
                        action = Some(Action::Refresh(None));
                    }
                });
                let unchecked = self.report.rows.iter().zip(&self.board.jobs)
                    .filter(|(r, j)| r.checked.is_none() && (j.worktree.is_some() || j.checklist.is_some())).count();
                if unchecked > 0 {
                    ui.colored_label(t.warning, format!("{unchecked} jobs not checked this session. Refresh all to read saved sources."));
                }
            }
            let screen = views::Screen {
                t, jobs: &self.board.jobs, report: &self.report, editable,
            };
            match self.nav {
                0 => self.view.board(ui, &screen, &mut action),
                1 => self.view.decisions(ui, &screen, &mut action),
                _ => self.view.overlaps(ui, &screen, &mut action),
            }
        });
        if let Some(action) = action
            && self.editor.is_none()
        {
            self.dispatch(ctx, action);
        }
        if let Some(editor) = &mut self.editor {
            match editor.show(ctx, t, self.board.jobs.len()) {
                Some(true) => self.save(ctx),
                Some(false) => self.editor = None,
                None => {}
            }
        }
        self.shell.finish(ctx);
    }
}
