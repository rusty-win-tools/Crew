use crew::board::{Job, Status};
use pulse_ui::{self as ui, Palette, egui::*};
use std::path::Path;

pub struct Editor {
    pub index: usize,
    pub draft: Job,
    pub remove: bool,
    pub error: Option<String>,
}

fn path_label(ui: &mut Ui, t: Palette, path: &Path) -> bool {
    let value = path.display().to_string();
    ui.horizontal(|ui| {
        let clear =
            ui::glyph_button(ui, "\u{e711}", "Detach from this job; do not delete").clicked();
        ui.add(Label::new(ui::small(t, &value)).truncate())
            .on_hover_text(value);
        clear
    })
    .inner
}

impl Editor {
    pub fn new(index: usize, draft: Job, remove: bool) -> Self {
        Self {
            index,
            draft,
            remove,
            error: None,
        }
    }

    pub fn show(&mut self, ctx: &Context, t: Palette, count: usize) -> Option<bool> {
        let mut choice = None;
        let modal = Modal::new("job-editor".into()).frame(ui::card(t)).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 100.).clamp(340., 566.));
            if self.remove {
                ui.label(ui::section("Remove this job from Crew?"));
                ui.add(Label::new(RichText::new(&self.draft.name).strong()).wrap());
                ui.label("This removes its saved board metadata only. No agent, worktree or task file will be changed.");
            } else {
                ui.label(ui::section(if self.index == count { "New job" } else { "Edit job" }));
                ScrollArea::vertical().id_salt(("form", self.index))
                    .max_height((ctx.content_rect().height() - 195.).max(176.)).show(ui, |ui| self.form(ui, t));
            }
            if let Some(message) = &self.error {
                ui.add(Label::new(RichText::new(message).color(t.danger)).truncate()).on_hover_text(message);
            }
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() { choice = Some(false); }
                if self.remove {
                    if ui.button(RichText::new("Remove job").color(t.danger)).clicked() {
                        choice = Some(true);
                    }
                } else {
                    let has_sources = self.draft.worktree.is_some() || self.draft.checklist.is_some();
                    if ui::primary(ui, t, if has_sources { "Save and check job" } else { "Save job" }).clicked() {
                        choice = Some(true);
                    }
                }
            });
        });
        choice.or_else(|| modal.should_close().then_some(false))
    }

    fn form(&mut self, ui: &mut Ui, t: Palette) {
        let job = &mut self.draft;
        ui.columns(2, |cols| {
            cols[0].label("Job name");
            cols[0].add(
                TextEdit::singleline(&mut job.name)
                    .desired_width(f32::INFINITY)
                    .hint_text("What is being built?")
                    .char_limit(140),
            );
            cols[1].label("Agent or teammate");
            cols[1].add(
                TextEdit::singleline(&mut job.agent)
                    .desired_width(f32::INFINITY)
                    .hint_text("Optional label")
                    .char_limit(100),
            );
        });
        ui.horizontal_wrapped(|ui| {
            for status in Status::ALL {
                if ui
                    .selectable_value(&mut job.status, status, status.label())
                    .changed()
                    && status == Status::Done
                {
                    job.percent = 100;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Manual progress");
            ui.add(Slider::new(&mut job.percent, 0..=100).suffix("%"));
        });
        ui.label("Notes / next step");
        ui.add(
            TextEdit::multiline(&mut job.notes)
                .char_limit(4096)
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        ui.label("Pending decisions · one per line");
        ui.add(
            TextEdit::multiline(&mut job.questions)
                .char_limit(4096)
                .hint_text("Remove a question here when it’s resolved.")
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        ui.separator();
        ui.label(ui::section("Optional read-only sources"));
        ui.label(ui::small(t, "Choose a trusted worktree root and/or an explicit file. Crew checks only this job when saved. Drop either here to attach it."));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Git worktree…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose the folder containing .git")
                    .pick_folder()
            {
                job.choose_worktree(path);
            }
            if ui.button("Task file…").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose a UTF-8 task file")
                    .add_filter("Task lists", &["md", "txt", "markdown"])
                    .add_filter("All files", &["*"])
                    .pick_file()
            {
                job.checklist = Some(path);
            }
        });
        if let Some(path) = &job.worktree {
            ui.label("Worktree folder");
            if path_label(ui, t, path) {
                job.worktree = None;
            }
        }
        if let Some(path) = &job.checklist {
            ui.label("Task file");
            if path_label(ui, t, path) {
                job.checklist = None;
            }
            ui.label(ui::small(t, "Use Markdown checkboxes: - [ ] open or - [x] done. Their ratio replaces manual progress. Use - [ ] Decision: … or ? … for pending questions."));
        }
    }
}
