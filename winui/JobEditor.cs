using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Windows.ApplicationModel.DataTransfer;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private static async Task<string[]> DropPathsAsync(DragEventArgs args)
    {
        var deferral = args.GetDeferral();
        try { return (await args.DataView.GetStorageItemsAsync()).Select(item => item.Path).ToArray(); }
        finally { deferral.Complete(); }
    }

    private async Task<(string Path, bool Folder)> ReviewSourceAsync(string[] paths, string? kind = null)
    {
        var result = await CallAsync(new { op = "reviewSource", paths, kind });
        return (result.GetProperty("path").ToString(), result.GetProperty("folder").GetBoolean());
    }

    private async Task EditJobAsync(int? index, string[]? inputs = null, int? decisionLine = null)
    {
        if (checking || committing || hostDialog) { Notify("Finish the source check before editing jobs."); return; }
        hostDialog = true;
        bool checkAfterSave = false;
        int? saved = null;
        try
        {
            if (opening?.IsCompletedSuccessfully != true) await LoadPageAsync(0, 0);
            JsonElement job = index == null ? default :
                (await CallAsync(new { op = "detail", index })).GetProperty("job");
            string? Field(string key) => job.ValueKind == JsonValueKind.Object ? job.GetProperty(key).GetString() : null;
            string? worktree = Field("worktree"), checklist = Field("checklist");
            if (inputs != null)
            {
                var source = await ReviewSourceAsync(inputs);
                if (source.Folder) worktree = source.Path;
                else checklist = source.Path;
            }
            string initialName = worktree != null ? Path.GetFileName(worktree) : Path.GetFileNameWithoutExtension(checklist) ?? "";
            var name = new TextBox { Header = "Job name", Text = Field("name") ?? initialName };
            var agent = new TextBox { Header = "Agent or teammate", Text = Field("agent") ?? "", PlaceholderText = "Optional" };
            var state = new ComboBox
            {
                Header = "Status", ItemsSource = statuses, SelectedIndex = Array.IndexOf(statuses, Field("status") ?? "Queued"),
                HorizontalAlignment = HorizontalAlignment.Stretch
            };
            var progress = new Slider
            {
                Minimum = 0, Maximum = 100, StepFrequency = 1, Value = index == null ? 0 : job.GetProperty("percent").GetInt32()
            };
            AutomationProperties.SetName(progress, "Manual progress");
            var percentage = RustyUi.Cell($"{progress.Value:0}%", true);
            progress.ValueChanged += (_, _) => percentage.Text = $"{progress.Value:0}%";
            var manual = Stack(RustyUi.Cells((RustyUi.Cell("Manual progress"), 2.5), (percentage, 1)), progress);
            manual.Spacing = 4;
            state.SelectionChanged += (_, _) => { if (state.SelectedItem?.ToString() == "Done") progress.Value = 100; };
            var notes = new TextBox
            {
                Header = "Notes and next step", AcceptsReturn = true, Text = Field("notes") ?? "",
                TextWrapping = TextWrapping.Wrap, MinHeight = 74, MaxHeight = 160
            };
            var questions = new TextBox
            {
                Header = "Pending decisions  ·  one per line", AcceptsReturn = true, Text = Field("questions") ?? "",
                PlaceholderText = "Remove a question when resolved.",
                TextWrapping = TextWrapping.Wrap, MinHeight = 74, MaxHeight = 160
            };
            var repository = Hint("");
            var taskFile = Hint("");
            repository.IsTextSelectionEnabled = taskFile.IsTextSelectionEnabled = true;
            var removeRepo = IconButton("\uE711", "Detach worktree without deleting it");
            var removeTask = IconButton("\uE711", "Detach task file without deleting it");
            var dialog = new ContentDialog
            {
                XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = index == null ? "New job" : "Edit job",
                CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Close
            };
            var warning = new InfoBar { Severity = InfoBarSeverity.Error, IsClosable = false };
            var fields = Scroll(Stack());
            bool validating = false;
            object? discardOffered = null;
            var original = Values();
            object Values() => new
            {
                name = name.Text, agent = agent.Text, status = state.SelectedItem?.ToString(), percent = (int)progress.Value,
                notes = notes.Text.ReplaceLineEndings("\n"), questions = questions.Text.ReplaceLineEndings("\n"),
                worktree, checklist
            };
            void EnableEditor(bool enabled)
            {
                fields.IsEnabled = enabled;
                dialog.IsPrimaryButtonEnabled = dialog.IsSecondaryButtonEnabled = enabled;
            }
            void Sources()
            {
                repository.Text = worktree ?? "No worktree";
                taskFile.Text = checklist ?? "No task list";
                removeRepo.Visibility = ShowIf(worktree != null);
                removeTask.Visibility = ShowIf(checklist != null);
                bool attached = worktree != null || checklist != null;
                dialog.PrimaryButtonText = attached ? "Save and check job" : "Save job";
                dialog.SecondaryButtonText = attached ? "Save only" : "";
            }
            void Error(Exception error)
            {
                warning.Message = error.Message;
                warning.Severity = InfoBarSeverity.Error;
                warning.IsOpen = true;
                discardOffered = null;
                dialog.CloseButtonText = "Cancel";
            }
            void Limit(TextBox field, int maximum)
            {
                field.BeforeTextChanging += (_, args) =>
                {
                    if (args.NewText.Length <= maximum || args.NewText.ReplaceLineEndings("\n").EnumerateRunes().Count() <= maximum) return;
                    args.Cancel = true;
                    Error(new InvalidDataException($"Edit not applied. Use up to {maximum:N0} characters for {field.Header}."));
                };
            }
            Limit(name, 140);
            Limit(agent, 100);
            Limit(notes, 4096);
            Limit(questions, 4096);
            async Task AttachAsync(Func<Task<string[]?>> select, string? kind = null)
            {
                if (validating || committing) return;
                validating = true;
                EnableEditor(false);
                try
                {
                    var paths = await select();
                    if (paths == null) return;
                    var source = await ReviewSourceAsync(paths, kind);
                    if (source.Folder) worktree = source.Path;
                    else checklist = source.Path;
                    if (string.IsNullOrWhiteSpace(name.Text))
                        name.Text = source.Folder ? Path.GetFileName(source.Path) : Path.GetFileNameWithoutExtension(source.Path);
                    warning.IsOpen = false;
                    Sources();
                }
                catch (Exception error) { Error(error); }
                finally { validating = false; EnableEditor(true); }
            }
            removeRepo.Click += (_, _) => { worktree = null; Sources(); };
            removeTask.Click += (_, _) => { checklist = null; Sources(); };
            var chooseRoot = ActionButton("Worktree…", () => AttachAsync(async () =>
                await OpenFolderAsync() is string path ? [path] : null, "folder"));
            var chooseFile = ActionButton("Task file…", () => AttachAsync(async () =>
                await OpenFileAsync(".md", ".markdown", ".txt") is string path ? [path] : null, "file"));
            Sources();
            var attachments = RustyUi.Inset(Stack(JobLabel("Optional read-only sources"),
                Hint("Drop one trusted Git root containing .git or UTF-8 task file (up to 1 MiB) at a time. Crew validates attachments locally."),
                Row(chooseRoot, repository, removeRepo), Row(chooseFile, taskFile, removeTask),
                Hint("Markdown checkboxes replace manual progress. Open “Decision:” or “Blocked:” items and lines starting with ? appear in Decisions.")));
            fields.Content = Stack(RustyUi.Pair(name, agent, 380, 1.2), RustyUi.Pair(state, manual, 380, .85),
                notes, questions, attachments,
                Hint("Save stores details and paths unencrypted. Avoid secrets. “Save only” pauses automatic checks. Git status runs only for requested checks."));
            fields.MaxHeight = Math.Max(175, Root.ActualHeight - 296);
            fields.AllowDrop = true;
            fields.DragOver += (_, args) =>
            {
                if (!validating && !committing && args.DataView.Contains(StandardDataFormats.StorageItems))
                {
                    args.AcceptedOperation = DataPackageOperation.Copy;
                    args.Handled = true;
                }
            };
            fields.Drop += async (_, args) =>
            {
                if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
                args.Handled = true;
                await AttachAsync(async () => await DropPathsAsync(args));
            };
            dialog.Content = Stack(warning, fields);
            dialog.Opened += (_, _) =>
            {
                if (decisionLine is not int line)
                {
                    name.Focus(FocusState.Programmatic);
                    if (index == null) name.SelectAll();
                    return;
                }
                questions.Focus(FocusState.Programmatic);
                string text = questions.Text;
                int start = 0;
                for (int i = 1; i < line; i++)
                {
                    int end = text.IndexOfAny(['\r', '\n'], start);
                    if (end == -1) return;
                    start = end + (text.AsSpan(end).StartsWith("\r\n") ? 2 : 1);
                }
                int next = text.IndexOfAny(['\r', '\n'], start);
                questions.Select(start, (next < 0 ? text.Length : next) - start);
                questions.StartBringIntoView();
            };
            dialog.Closing += (_, args) =>
            {
                if (validating || committing) args.Cancel = true;
                else if (args.Result == ContentDialogResult.None && !Values().Equals(discardOffered) && !original.Equals(Values()))
                {
                    args.Cancel = true;
                    discardOffered = Values();
                    warning.Severity = InfoBarSeverity.Warning;
                    warning.Message = "Unsaved edits. Save your changes or choose Discard to close without saving.";
                    warning.IsOpen = true;
                    dialog.CloseButtonText = "Discard";
                }
            };
            async Task CommitAsync(ContentDialogButtonClickEventArgs args, bool check)
            {
                if (validating || committing) { args.Cancel = true; return; }
                var deferral = args.GetDeferral();
                committing = true;
                EnableEditor(false);
                try
                {
                    var result = await CallAsync(new { op = "save", index, job = Values() });
                    saved = result.GetProperty("index").GetInt32();
                    jobCount = result.GetProperty("count").GetInt32();
                    checkAfterSave = check && (worktree != null || checklist != null);
                    if (!check) automatic.IsChecked = false;
                }
                catch (Exception error)
                {
                    args.Cancel = true;
                    Error(error);
                }
                finally { committing = false; EnableEditor(true); deferral.Complete(); }
            }
            dialog.PrimaryButtonClick += async (_, args) => await CommitAsync(args, true);
            dialog.SecondaryButtonClick += async (_, args) => await CommitAsync(args, false);
            await dialog.ShowAsync();
        }
        finally { hostDialog = false; }
        if (saved is int jobIndex)
        {
            decisionJob = null;
            decisionName = null;
            Jump(jobIndex);
            Notify("Job saved locally.", InfoBarSeverity.Success);
            if (checkAfterSave) await CheckAsync(jobIndex);
        }
    }

    private async Task RemoveJobAsync(int index, string name)
    {
        if (checking || committing) { Notify("Wait for the check to finish."); return; }
        if (!await ConfirmAsync("Remove this job?", $"Remove “{name}” from Crew? Only board metadata is removed. Nothing will change in the worktree or task file.", "Remove"))
            return;
        committing = true;
        try
        {
            await CallAsync(new { op = "remove", index });
            decisionJob = null;
            decisionName = null;
            selected = null;
            await LoadPageAsync(0, offsets[0]);
            Notify("Removed from the board. Source files are unchanged.");
        }
        finally { committing = false; }
    }

    private async Task HistoryAsync()
    {
        if (checking || committing || hostDialog) { Notify("Wait for the current action to finish."); return; }
        committing = true;
        try
        {
            var result = await CallAsync(new { op = "history" });
            automatic.IsChecked = false;
            decisionJob = null;
            decisionName = null;
            int count = result.GetProperty("count").GetInt32();
            int index = result.GetProperty("index").GetInt32();
            Jump(Math.Max(0, Math.Min(index, count - 1)));
            Notify("Board history applied. Sources were not checked or changed. Automatic checks are paused.");
        }
        finally { committing = false; }
    }
}
