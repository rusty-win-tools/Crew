use crate::Action;
use crew::{
    board::Job,
    git::Kind,
    report::{Filter, Reading, Report},
};
use pulse_ui::{self as ui, Palette, TextFilter, egui::*};
use std::{path::Path, time::Duration};

pub struct Screen<'a> {
    pub t: Palette,
    pub jobs: &'a [Job],
    pub report: &'a Report,
    pub editable: bool,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Tab {
    #[default]
    Job,
    Paths,
    Tasks,
    Shared,
}

#[derive(Default)]
pub struct View {
    selected: usize,
    tab: Tab,
    filter: Filter,
    query: String,
    paths: String,
    open_only: bool,
    decisions: String,
    overlaps: String,
}

const TILE: f32 = 99.;

fn tile(ui: &mut Ui, screen: &Screen<'_>, index: usize, selected: bool) -> Response {
    let t = screen.t;
    let job = &screen.jobs[index];
    let reading = &screen.report.rows[index];
    let progress = reading.progress(job);
    let pending = reading.decisions(job);
    let shared = screen.report.by_job[index].len();
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), TILE), Sense::click());
    let background = if selected {
        t.hover
    } else if response.hovered() || response.has_focus() {
        t.surface
    } else {
        t.panel
    };
    let p = ui.painter();
    p.rect_filled(r, 10, background);
    if selected || response.has_focus() {
        p.rect_stroke(r, 10, Stroke::new(1_f32, t.accent), StrokeKind::Inside);
    }
    let mut flags = Vec::new();
    if reading.has_issue() {
        flags.push("Issue".to_owned());
    }
    if pending > 0 {
        flags.push(format!("{pending} pending"));
    }
    if shared > 0 {
        flags.push(format!("{shared} shared"));
    }
    let color = if reading.has_issue() {
        t.danger
    } else if flags.is_empty() {
        t.sub
    } else {
        t.warning
    };
    if let Some(repo) = &reading.repo {
        flags.push(format!("{} paths", repo.changes.len()));
    } else if flags.is_empty() {
        flags.push(
            if reading.checked.is_none() && (job.worktree.is_some() || job.checklist.is_some()) {
                "Not checked"
            } else if reading.checklist.is_some() {
                "Task file"
            } else {
                "Manual"
            }
            .to_owned(),
        );
    }
    let summary = flags.join("  ·  ");
    let agent = format!("{}  ·  {}", job.status.label(), job.agent_name());
    let line = |y: f32, reserve: f32| {
        Rect::from_min_size(
            r.min + vec2(12., y),
            vec2((r.width() - 24. - reserve).max(1.), 21.),
        )
    };
    ui::text(
        ui,
        line(8., 51.),
        &job.name,
        ui::bold(16.),
        t.ink,
        Align::Min,
    );
    ui::text(
        ui,
        line(8., 0.),
        &format!("{progress}%"),
        ui::bold(14.),
        t.accent,
        Align::Max,
    );
    ui::text(
        ui,
        line(32., 0.),
        &agent,
        FontId::proportional(14.),
        t.ink,
        Align::Min,
    );
    ui::text(
        ui,
        line(55., 0.),
        &summary,
        FontId::proportional(13.),
        color,
        Align::Min,
    );
    let track = Rect::from_min_size(r.min + vec2(12., 83.), vec2(r.width() - 24., 5.));
    p.rect_filled(track, 3, t.line);
    if progress > 0 {
        p.rect_filled(
            Rect::from_min_size(track.min, vec2(track.width() * progress as f32 / 100., 5.)),
            3,
            t.accent,
        );
    }
    let label = format!("{} · {agent} · {progress}% · {summary}", job.name);
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            selected,
            &label,
        )
    });
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
}

fn copy_path(ui: &mut Ui, t: Palette, path: &Path) {
    let text = path.display().to_string();
    ui.horizontal(|ui| {
        if ui::glyph_button(ui, "\u{e8c8}", "Copy full path").clicked() {
            ui.ctx().copy_text(text.clone());
        }
        ui.add(Label::new(ui::small(t, &text)).truncate())
            .on_hover_text(text);
    });
}

fn overview(ui: &mut Ui, screen: &Screen<'_>, i: usize, tab: &mut Tab) {
    let t = screen.t;
    let job = &screen.jobs[i];
    let reading = &screen.report.rows[i];
    let list = reading.checklist.as_ref();
    ScrollArea::vertical()
        .id_salt(("summary", i))
        .show(ui, |ui| {
            for error in &reading.errors {
                ui.add(Label::new(RichText::new(error).color(t.danger)).wrap());
            }
            ui::panel(ui, t, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui::badge(ui, t, job.status.label());
                    ui.label(RichText::new(job.agent_name()).strong());
                });
                let pct = reading.progress(job);
                let source = list.filter(|l| !l.tasks.is_empty()).map_or_else(
                    || "manual progress".to_owned(),
                    |l| format!("{} / {} tasks complete", l.done, l.tasks.len()),
                );
                ui.label(format!("{pct}%   ·   {source}"));
                ui::meter(ui, t, pct as f32 / 100., t.accent);
                if !job.notes.is_empty() {
                    ui.add(Label::new(&job.notes).wrap());
                }
            });
            let questions = reading.decisions(job);
            if questions > 0 {
                ui::panel(ui, t, |ui| {
                    ui.label(ui::section(format!("Pending decisions  ·  {questions}")));
                    let manual = job.pending().map(|q| format!("Board   ·   {q}"));
                    let file = list
                        .into_iter()
                        .flat_map(|l| &l.decisions)
                        .map(|q| format!("Line {}   ·   {}", q.line, q.text));
                    for question in manual.chain(file).take(5) {
                        ui.add(Label::new(RichText::new(question).color(t.warning)).wrap());
                    }
                    if questions > 5 {
                        ui.label(ui::small(t, "See Decisions for the rest."));
                    }
                });
            }
            if let Some(root) = &job.worktree {
                ui::panel(ui, t, |ui| {
                    ui.label(ui::section("Worktree"));
                    copy_path(ui, t, root);
                    if let Some(repo) = &reading.repo {
                        ui::property(ui, t, "Branch", &repo.branch);
                        ui::property(ui, t, "HEAD", &repo.head);
                        if let Some(upstream) = &repo.upstream {
                            ui::property(
                                ui,
                                t,
                                "Upstream",
                                &format!(
                                    "{upstream}   {}",
                                    repo.divergence.as_deref().unwrap_or("")
                                ),
                            );
                        }
                        let counts = &repo.totals;
                        if counts.conflicted > 0 {
                            ui.colored_label(
                                t.danger,
                                format!("{} unmerged paths", counts.conflicted),
                            );
                        }
                        if repo.changes.is_empty() {
                            ui.label(ui::small(t, "Clean · no changed paths reported"));
                        } else {
                            ui.label(ui::small(
                                t,
                                format!(
                                    "{} staged   ·   {} unstaged   ·   {} untracked",
                                    counts.staged, counts.unstaged, counts.untracked
                                ),
                            ));
                            if ui
                                .button(format!("Inspect {} changes", repo.changes.len()))
                                .clicked()
                            {
                                *tab = Tab::Paths;
                            }
                        }
                        let shared = screen.report.by_job[i].len();
                        if shared > 0
                            && ui
                                .button(
                                    RichText::new(format!("{shared} shared paths"))
                                        .color(t.warning),
                                )
                                .clicked()
                        {
                            *tab = Tab::Shared;
                        }
                    } else if reading.checked.is_none() {
                        ui.label(ui::small(t, "Check this job to read Git status."));
                    }
                });
            }
            if let Some(path) = &job.checklist {
                ui::panel(ui, t, |ui| {
                    ui.label(ui::section("Task file"));
                    copy_path(ui, t, path);
                    if let Some(list) = list {
                        if list.tasks.is_empty() {
                            ui.label(ui::small(t, "No checkboxes found. Using manual progress."));
                        } else if ui
                            .button(format!("Inspect {} tasks", list.tasks.len()))
                            .clicked()
                        {
                            *tab = Tab::Tasks;
                        }
                    } else if reading.checked.is_none() {
                        ui.label(ui::small(t, "Check this job to read the list."));
                    }
                });
            }
            if job.worktree.is_none() && job.checklist.is_none() {
                ui.label(ui::small(
                    t,
                    "Manual job. Use Edit to attach a Git worktree or task file.",
                ));
            }
        });
}

fn paths(ui: &mut Ui, t: Palette, reading: &Reading, query: &mut String) {
    let Some(repo) = &reading.repo else {
        ui.label("No Git snapshot. Check this job, or see Job for source errors.");
        return;
    };
    if repo.changes.is_empty() {
        ui.label("Clean · no changed paths reported.");
        return;
    }
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 70.).max(64.);
        ui.add(
            TextEdit::singleline(query)
                .hint_text("Find a changed path")
                .desired_width(width),
        );
        if ui::glyph_button(ui, "\u{e711}", "Clear path filter").clicked() {
            query.clear();
        }
    });
    ui.label(ui::small(
        t,
        "Left: index   ·   Right: working tree   ·   . unchanged   ·   ?? untracked",
    ));
    let mut filter = TextFilter::new(query.trim());
    let matches: Vec<_> = repo
        .changes
        .iter()
        .filter(|c| c.paths().any(|p| filter.matches(p)))
        .collect();
    if matches.is_empty() {
        ui.label("No matching changes.");
    }
    ScrollArea::vertical().id_salt("paths").show_rows(
        ui,
        ui::CONTROL,
        matches.len(),
        |ui, rows| {
            for n in rows {
                let item = matches[n];
                let color = match item.kind {
                    Kind::Conflict => t.danger,
                    Kind::Untracked => t.warning,
                    Kind::Tracked => t.accent,
                };
                ui.horizontal(|ui| {
                    if ui::glyph_button(ui, "\u{e8c8}", "Copy current relative path").clicked() {
                        ui.ctx().copy_text(item.path.clone());
                    }
                    ui.label(RichText::new(&item.code).monospace().color(color));
                    let name = item.label();
                    ui.add(Label::new(&name).truncate()).on_hover_text(name);
                });
            }
        },
    );
}

fn tasks(ui: &mut Ui, t: Palette, job: &Job, reading: &Reading, open_only: &mut bool) {
    let Some(list) = &reading.checklist else {
        ui.label("No task snapshot. Check this job, or see Job for source errors.");
        return;
    };
    if let Some(path) = &job.checklist {
        copy_path(ui, t, path);
    }
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(open_only, "Open only");
        ui.label(ui::small(
            t,
            format!("{} of {} done", list.done, list.tasks.len()),
        ));
    });
    let items: Vec<_> = list
        .tasks
        .iter()
        .filter(|task| !*open_only || !task.done)
        .collect();
    if items.is_empty() {
        ui.label("No matching checkboxes.");
    }
    ScrollArea::vertical()
        .id_salt("tasks")
        .show_rows(ui, 28., items.len(), |ui, rows| {
            for i in rows {
                let item = items[i];
                ui.horizontal(|ui| {
                    ui.label(ui::small(t, format!("L{}", item.line)));
                    ui.label(
                        RichText::new(if item.done { "Done" } else { "Open" })
                            .color(if item.done { t.accent } else { t.sub }),
                    );
                    ui.add(Label::new(&item.text).truncate())
                        .on_hover_text(&item.text);
                });
            }
        });
}

fn shared(
    ui: &mut Ui,
    screen: &Screen<'_>,
    job: Option<usize>,
    query: &str,
    action: &mut Option<Action>,
) {
    let mut filter = TextFilter::new(query.trim());
    let mut rows = Vec::new();
    for hit in &screen.report.shared {
        if job.is_some_and(|i| !hit.jobs.contains(&i)) {
            continue;
        }
        let path_matches = filter.matches(&hit.path);
        for &index in &hit.jobs {
            let owner = &screen.jobs[index];
            if job != Some(index)
                && (path_matches
                    || filter.matches(&owner.name)
                    || filter.matches(owner.agent_name()))
            {
                rows.push((hit, index));
            }
        }
    }
    if rows.is_empty() {
        ui::empty(
            ui,
            screen.t,
            "\u{e8c9}",
            "No matching overlaps",
            "Refresh related jobs to compare the paths currently changed in each worktree.",
        );
        return;
    }
    ui.label(ui::small(
        screen.t,
        "Select an entry to inspect that job’s matching changes.",
    ));
    ScrollArea::vertical()
        .id_salt(("overlap-list", job))
        .show_rows(ui, 62., rows.len(), |ui, range| {
            for row in range {
                let (hit, index) = rows[row];
                let job = &screen.jobs[index];
                let branch = screen.report.rows[index]
                    .repo
                    .as_ref()
                    .map_or("", |r| &r.branch);
                let info = format!("{}  ·  {}  ·  {branch}", job.name, job.agent_name());
                if ui::item(ui, screen.t, &hit.path, &info, false)
                    .on_hover_text(format!("{}\n{info}", hit.path))
                    .clicked()
                {
                    *action = Some(Action::Jump(index, Some(hit.path.clone())));
                }
            }
        });
}

impl View {
    pub fn open(&mut self, index: usize, path: Option<String>) {
        self.query.clear();
        self.filter = Filter::All;
        self.selected = index;
        self.tab = if path.is_some() { Tab::Paths } else { Tab::Job };
        self.paths = path.unwrap_or_default();
    }

    fn detail(&mut self, ui: &mut Ui, screen: &Screen<'_>, action: &mut Option<Action>) {
        let i = self.selected;
        let job = &screen.jobs[i];
        let reading = &screen.report.rows[i];
        let t = screen.t;
        ui.add(Label::new(ui::section(&job.name)).truncate())
            .on_hover_text(&job.name);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(screen.editable, Button::new("Edit"))
                .clicked()
            {
                *action = Some(Action::Edit(i));
            }
            if (job.worktree.is_some() || job.checklist.is_some())
                && ui
                    .add_enabled(screen.editable, Button::new("Check"))
                    .on_hover_text("Refresh only this job")
                    .clicked()
            {
                *action = Some(Action::Refresh(Some(i)));
            }
            if ui
                .add_enabled(screen.editable, Button::new("Remove…"))
                .clicked()
            {
                *action = Some(Action::Remove(i));
            }
            if let Some(instant) = reading.checked {
                let minutes = instant.elapsed().as_secs() / 60;
                ui.label(ui::small(
                    t,
                    if minutes == 0 {
                        "Just checked".to_owned()
                    } else {
                        format!("{minutes} min ago")
                    },
                ));
                ui.ctx().request_repaint_after(Duration::from_secs(30));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Job, "Job");
            if job.worktree.is_some() {
                ui.selectable_value(&mut self.tab, Tab::Paths, "Paths");
            }
            if job.checklist.is_some() {
                ui.selectable_value(&mut self.tab, Tab::Tasks, "Tasks");
            }
            if job.worktree.is_some() {
                ui.selectable_value(&mut self.tab, Tab::Shared, "Shared");
            }
        });
        ui.separator();
        ui.push_id(i, |ui| match self.tab {
            Tab::Job => overview(ui, screen, i, &mut self.tab),
            Tab::Paths => paths(ui, t, reading, &mut self.paths),
            Tab::Tasks => tasks(ui, t, job, reading, &mut self.open_only),
            Tab::Shared => shared(ui, screen, Some(i), "", action),
        });
    }

    pub fn board(&mut self, ui: &mut Ui, screen: &Screen<'_>, action: &mut Option<Action>) {
        ui.horizontal(|ui| {
            ui::search(
                ui,
                &mut self.query,
                "Job, agent, branch, path or task",
                ui.available_width() - 238.,
            );
            if ui::glyph_button(ui, "\u{e711}", "Clear search").clicked() {
                self.query.clear();
            }
            ComboBox::from_id_salt("filter")
                .width(158.)
                .selected_text(self.filter.label())
                .show_ui(ui, |ui| {
                    for filter in Filter::ALL {
                        ui.selectable_value(&mut self.filter, filter, filter.label());
                    }
                });
        });
        let matches = screen
            .jobs
            .iter()
            .enumerate()
            .filter_map(|(i, job)| {
                screen
                    .report
                    .matches(i, job, self.filter, &self.query)
                    .then_some(i)
            })
            .collect::<Vec<_>>();
        if matches.is_empty() {
            ui::empty(
                ui,
                screen.t,
                "\u{e721}",
                "No matching jobs",
                "Try a shorter search or choose another filter.",
            );
            if ui.button("Reset filters").clicked() {
                self.filter = Filter::All;
                self.query.clear();
            }
            return;
        }
        if !matches.contains(&self.selected) {
            self.selected = matches[0];
            self.tab = Tab::Job;
            self.paths.clear();
        }
        ui.allocate_ui_with_layout(
            ui.available_size(),
            Layout::left_to_right(Align::Min),
            |ui| {
                let width = (ui.available_width() * 0.355).clamp(215., 360.);
                let height = ui.available_height();
                let layout = Layout::top_down(Align::Min);
                ui.allocate_ui_with_layout(vec2(width, height), layout, |ui| {
                    ui.set_width(width);
                    ScrollArea::vertical().id_salt("board").show_rows(
                        ui,
                        TILE,
                        matches.len(),
                        |ui, range| {
                            for n in range {
                                let i = matches[n];
                                if tile(ui, screen, i, self.selected == i).clicked() {
                                    self.selected = i;
                                    self.tab = Tab::Job;
                                    self.paths.clear();
                                }
                            }
                        },
                    );
                });
                ui.separator();
                let width = ui.available_width().max(220.);
                ui.allocate_ui_with_layout(vec2(width, height), layout, |ui| {
                    ui.set_width(width);
                    self.detail(ui, screen, action);
                });
            },
        );
    }

    pub fn decisions(&mut self, ui: &mut Ui, screen: &Screen<'_>, action: &mut Option<Action>) {
        let t = screen.t;
        ui::filter_bar(
            ui,
            t,
            &mut self.decisions,
            "Find a question, job or agent",
            "Pending",
        );
        ui.label(ui::small(t, "Open a job to edit board questions. Resolve file questions in the source, then refresh."));
        let mut filter = TextFilter::new(self.decisions.trim());
        let mut pending = Vec::new();
        for (i, job) in screen.jobs.iter().enumerate() {
            let base = filter.matches(&job.name) || filter.matches(job.agent_name());
            for text in job.pending().filter(|text| base || filter.matches(text)) {
                pending.push((i, None, text));
            }
            if let Some(list) = &screen.report.rows[i].checklist {
                for q in &list.decisions {
                    if base || filter.matches(&q.text) {
                        pending.push((i, Some(q.line), q.text.as_str()));
                    }
                }
            }
        }
        if pending.is_empty() {
            ui::empty(
                ui,
                t,
                "\u{e946}",
                "No matching decisions",
                "Add a question in Edit, or mark an unchecked task with “Decision:” in an attached file.",
            );
            return;
        }
        ScrollArea::vertical().id_salt("questions").show_rows(
            ui,
            62.,
            pending.len(),
            |ui, rows| {
                for n in rows {
                    let (i, line, text) = pending[n];
                    let job = &screen.jobs[i];
                    let source = line
                        .map_or_else(|| "Board".to_owned(), |n| format!("Task file · line {n}"));
                    let info = format!("{}   ·   {}   ·   {source}", job.name, job.agent_name());
                    if ui::item(ui, t, text, &info, false)
                        .on_hover_text(format!("{text}\n{info}"))
                        .clicked()
                    {
                        *action = Some(Action::Jump(i, None));
                    }
                }
            },
        );
    }

    pub fn overlaps(&mut self, ui: &mut Ui, screen: &Screen<'_>, action: &mut Option<Action>) {
        ui::filter_bar(
            ui,
            screen.t,
            &mut self.overlaps,
            "Filter paths, jobs or agents",
            "Same repository",
        );
        ui.label(ui::small(screen.t, "Latest snapshots · matching paths in jobs sharing a Git directory. These are possible collisions, not necessarily merge conflicts."));
        shared(ui, screen, None, &self.overlaps, action);
    }
}
