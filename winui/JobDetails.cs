using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Windows.ApplicationModel.DataTransfer;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly StackPanel detailHeader = new() { Spacing = 6 };
    private readonly SelectorBar sections = new();
    private readonly StackPanel snapshotRows = new() { Spacing = 12 };
    private readonly TextBox snapshotSearch = new() { MaxLength = 4096 };
    private readonly CheckBox openOnly = new() { Content = "Open only" };
    private readonly ComboBox changes = new()
    {
        ItemsSource = new[] { "All changes", "Staged", "Unstaged", "Tracked", "Untracked", "Unmerged" },
        SelectedIndex = 0, MinWidth = 114
    };
    private readonly TextBlock snapshotStatus = Hint(""), snapshotGuide = Hint("");
    private readonly ContentControl snapshotSource = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly Button back = IconButton("\uE76B", "Previous snapshot page"), forward = IconButton("\uE76C", "Next snapshot page");
    private readonly DispatcherTimer detailTyping = new() { Interval = TimeSpan.FromMilliseconds(220) };
    private readonly ScrollViewer summaryView = new() { HorizontalScrollMode = ScrollMode.Disabled };
    private readonly ScrollViewer snapshotView = new() { HorizontalScrollMode = ScrollMode.Disabled };
    private readonly Grid inspector = new() { RowSpacing = 6, Visibility = Visibility.Collapsed };
    private int detailTab, detailOffset, detailSize = 30, detailRequest;
    private bool settingDetails;
    private JsonElement currentDetail;

    private FrameworkElement BuildDetails()
    {
        AutomationProperties.SetName(sections, "Job details");
        AutomationProperties.SetName(changes, "Changed path status");
        summaryView.Content = overview;
        snapshotView.Content = snapshotRows;
        sections.SelectionChanged += async (_, _) =>
        {
            if (!settingDetails && sections.SelectedItem?.Tag is int tab && tab != detailTab)
                await GuardAsync(() => SwitchSectionAsync(tab, 0));
        };
        snapshotSearch.TextChanged += (_, _) =>
        {
            if (settingDetails) return;
            detailRequest++;
            detailTyping.Stop();
            detailTyping.Start();
        };
        openOnly.Click += async (_, _) => await GuardAsync(() => InspectPageAsync(0));
        changes.SelectionChanged += async (_, _) =>
        {
            if (!settingDetails) await GuardAsync(() => InspectPageAsync(0));
        };
        back.Click += async (_, _) => await GuardAsync(() => InspectPageAsync(Math.Max(0, detailOffset - detailSize)));
        forward.Click += async (_, _) => await GuardAsync(() => InspectPageAsync(detailOffset + detailSize));
        var reset = IconButton("\uE711", "Clear detail search and filters");
        reset.Click += async (_, _) => await GuardAsync(async () =>
        {
            settingDetails = true;
            snapshotSearch.Text = "";
            openOnly.IsChecked = false;
            changes.SelectedIndex = 0;
            settingDetails = false;
            await InspectPageAsync(0);
        });
        inspector.RowDefinitions.Add(new() { Height = GridLength.Auto });
        inspector.RowDefinitions.Add(new());
        inspector.Children.Add(Stack(snapshotSource, Row(Bar(openOnly, changes), snapshotSearch, reset), Row(back, snapshotStatus, forward), snapshotGuide));
        Grid.SetRow(snapshotView, 1);
        inspector.Children.Add(snapshotView);
        var grid = new Grid { RowSpacing = 6 };
        grid.RowDefinitions.Add(new() { Height = GridLength.Auto });
        grid.RowDefinitions.Add(new());
        grid.Children.Add(detailHeader);
        Grid.SetRow(summaryView, 1);
        Grid.SetRow(inspector, 1);
        grid.Children.Add(summaryView);
        grid.Children.Add(inspector);
        return grid;
    }

    private void ResetDetailSelection()
    {
        detailTyping.Stop();
        detailRequest++;
        detailTab = detailOffset = 0;
        settingDetails = true;
        snapshotSearch.Text = "";
        changes.SelectedIndex = 0;
        settingDetails = false;
    }

    private void ClearDetails()
    {
        ResetDetailSelection();
        currentDetail = default;
        detailHeader.Children.Clear();
        overview.Children.Clear();
        snapshotRows.Children.Clear();
        inspector.Visibility = Visibility.Collapsed;
        summaryView.Visibility = Visibility.Visible;
    }

    private Button CopyPath(string path)
    {
        var copy = IconButton("\uE8C8", "Copy path");
        copy.Click += async (_, _) => await GuardAsync(() =>
        {
            var data = new DataPackage();
            data.SetText(path);
            Clipboard.SetContent(data);
            Notify("Path copied.");
            return Task.CompletedTask;
        });
        return copy;
    }

    private Button SectionLink(int tab, string label) => ActionButton(label, () =>
    {
        sections.SelectedItem = sections.Items.First(item => item.Tag is int id && id == tab);
        return Task.CompletedTask;
    });

    private async Task SelectAsync(int index)
    {
        int generation = ++selectedGeneration;
        if (selected != index) ResetDetailSelection();
        selected = index;
        detailRequest++;
        detailHeader.Children.Clear();
        overview.Children.Clear();
        snapshotRows.Children.Clear();
        inspector.Visibility = Visibility.Collapsed;
        summaryView.Visibility = Visibility.Visible;
        overview.Children.Add(Hint("Opening job…"));
        var result = await CallAsync(new { op = "detail", index });
        if (generation != selectedGeneration) return;
        currentDetail = result;
        overview.Children.Clear();
        var job = result.GetProperty("job");
        string name = job.GetProperty("name").ToString();
        string agent = job.GetProperty("agent").ToString();
        string? file = job.GetProperty("checklist").GetString(), root = job.GetProperty("worktree").GetString();
        var list = result.GetProperty("checklist");
        int percent = result.GetProperty("percent").GetInt32();
        string source = list.ValueKind == JsonValueKind.Object && list.GetProperty("total").GetInt32() != 0
            ? $"{list.GetProperty("done")} / {list.GetProperty("total")} tasks complete" : "Manual progress";
        var actions = Bar(ActionButton("Edit", () => EditJobAsync(index)), ActionButton("Remove", () => RemoveJobAsync(index, name)));
        if (file != null || root != null) actions.Children.Insert(0, ActionButton("Check", () => CheckAsync(index), true));
        var title = Label(name);
        ToolTipService.SetToolTip(title, name);
        detailHeader.Children.Add(Row(new Grid(), title, actions));
        settingDetails = true;
        try
        {
            sections.Items.Clear();
            sections.Items.Add(new SelectorBarItem { Text = "Job", Tag = 0 });
            if (root != null) sections.Items.Add(new SelectorBarItem { Text = "Paths", Tag = 1 });
            if (file != null) sections.Items.Add(new SelectorBarItem { Text = "Tasks", Tag = 2 });
            if (root != null) sections.Items.Add(new SelectorBarItem { Text = "Shared", Tag = 3 });
            if (jumpPath != null && root != null)
            {
                detailTab = 1;
                snapshotSearch.Text = jumpPath;
            }
            jumpPath = null;
            sections.SelectedItem = sections.Items.FirstOrDefault(item => item.Tag is int id && id == detailTab) ?? sections.Items[0];
            detailTab = (int)sections.SelectedItem.Tag;
            if (sections.Items.Count > 1) detailHeader.Children.Add(sections);
        }
        finally { settingDetails = false; }
        var top = Stack(Hint($"{job.GetProperty("status")}  ·  {(agent.Length == 0 ? "Unassigned" : agent)}"),
            Meter(percent), Hint($"{percent}%  ·  {source}"));
        if (job.GetProperty("notes").ToString() is { Length: > 0 } notes) top.Children.Add(Prose(notes));
        if (file == null && root == null) top.Children.Add(Hint("Manual job. Edit to attach read-only sources."));
        else
        {
            var age = result.GetProperty("age");
            top.Children.Add(Hint(age.ValueKind == JsonValueKind.Null ? "No snapshot yet. Check this job to read its sources."
                : $"Snapshot taken {DateTimeOffset.Now.AddSeconds(-age.GetDouble()):g}"));
        }
        overview.Children.Add(Card(top));
        foreach (var error in result.GetProperty("errors").EnumerateArray())
            overview.Children.Add(new InfoBar { Message = error.ToString(), Severity = InfoBarSeverity.Error, IsOpen = true, IsClosable = false });
        int decisions = result.GetProperty("pending").GetInt32();
        if (decisions > 0)
        {
            var pending = Stack(Heading($"Pending decisions  ·  {decisions}"));
            foreach (var question in result.GetProperty("questions").EnumerateArray())
            {
                string from = question.TryGetProperty("line", out var line) ? $"Line {line}" : "Board";
                pending.Children.Add(Prose($"{from}  ·  {question.GetProperty("text")}"));
            }
            pending.Children.Add(ActionButton("All decisions for this job", () =>
            {
                JobDecisions(index, name);
                return Task.CompletedTask;
            }));
            overview.Children.Add(Card(pending));
        }
        if (root != null)
        {
            var repository = Stack(Heading("Worktree"), Row(CopyPath(root), Hint(root), new Grid()));
            var snapshot = result.GetProperty("repo");
            if (snapshot.ValueKind == JsonValueKind.Object)
            {
                repository.Children.Add(Prose($"{snapshot.GetProperty("branch")}  ·  {snapshot.GetProperty("head")}"));
                if (snapshot.GetProperty("upstream").GetString() is string upstream)
                    repository.Children.Add(Hint($"Upstream: {upstream}  {snapshot.GetProperty("divergence")}"));
                repository.Children.Add(Hint($"{snapshot.GetProperty("staged")} staged  ·  {snapshot.GetProperty("unstaged")} unstaged  ·  " +
                    $"{snapshot.GetProperty("untracked")} untracked  ·  {snapshot.GetProperty("conflicts")} unmerged"));
                int changes = snapshot.GetProperty("paths").GetInt32();
                if (changes > 0) repository.Children.Add(SectionLink(1, $"Inspect {changes} changes"));
                else repository.Children.Add(Hint("Clean. No changed paths reported."));
                if (result.GetProperty("shared").GetInt32() > 0)
                    repository.Children.Add(SectionLink(3, $"{result.GetProperty("shared")} shared paths"));
            }
            overview.Children.Add(Card(repository));
        }
        if (file != null)
        {
            var tasks = Stack(Heading("Task file"), Row(CopyPath(file), Hint(file), new Grid()));
            if (list.ValueKind == JsonValueKind.Object)
            {
                if (list.GetProperty("total").GetInt32() == 0) tasks.Children.Add(Hint("No checkboxes found. Using manual progress."));
                else tasks.Children.Add(SectionLink(2, $"Inspect {list.GetProperty("total")} tasks"));
            }
            overview.Children.Add(Card(tasks));
        }
        await SwitchSectionAsync(detailTab, detailOffset);
    }

    private void Feed(int page, JsonElement rows)
    {
        bool decisions = page == 1;
        var stack = feeds[page];
        stack.Children.Clear();
        stack.Children.Add(Hint(decisions
            ? "Resolve a board question by editing its job. Edit task-file questions outside Crew, then refresh."
            : "Only jobs sharing a Git common directory are compared. Refresh all for a consistent view. Overlap is not proof of a conflict."));
        if (rows.GetArrayLength() == 0)
            stack.Children.Add(Card(Stack(Heading(decisions ? "No matching decisions" : "No matching shared paths"),
                Hint("Clear your search or refresh trusted sources. Saved paths are not checked at startup."))));
        foreach (var item in rows.EnumerateArray())
        {
            int index = item.GetProperty("index").GetInt32();
            string title = $"{item.GetProperty("job")}  ·  {item.GetProperty("agent")}";
            var open = ActionButton("Open job", () => { Jump(index); return Task.CompletedTask; });
            if (decisions)
            {
                var line = item.GetProperty("line");
                bool manual = line.ValueKind == JsonValueKind.Null;
                var actions = Bar(open);
                if (manual)
                {
                    int boardLine = item.GetProperty("boardLine").GetInt32();
                    actions.Children.Add(ActionButton("Edit question", () => EditJobAsync(index, decisionLine: boardLine)));
                }
                stack.Children.Add(Card(Stack(Label(title), Prose(item.GetProperty("text").ToString()),
                    Row(actions, Hint(manual ? "Board" : $"Task file  ·  line {line}"), new Grid()))));
            }
            else
            {
                stack.Children.Add(SharedPath(item));
            }
        }
    }

    private Border SharedPath(JsonElement item)
    {
        int index = item.GetProperty("index").GetInt32();
        string path = item.GetProperty("path").ToString();
        var open = ActionButton("Inspect path", () =>
        {
            Jump(index, path);
            return Task.CompletedTask;
        });
        return Card(Stack(Row(CopyPath(path), Prose(path), open),
            Hint($"{item.GetProperty("job")}  ·  {item.GetProperty("agent")}  ·  {item.GetProperty("branch")}  ·  Shared by {item.GetProperty("count")} jobs")));
    }

    private async Task SwitchSectionAsync(int tab, int start)
    {
        detailTyping.Stop();
        detailRequest++;
        settingDetails = true;
        try
        {
            if (detailTab != tab)
            {
                snapshotSearch.Text = "";
                changes.SelectedIndex = 0;
            }
            detailTab = tab;
            summaryView.Visibility = ShowIf(tab == 0);
            inspector.Visibility = ShowIf(tab != 0);
            if (tab == 0)
            {
                summaryView.ChangeView(null, 0, null, true);
                return;
            }
            changes.Visibility = ShowIf(tab == 1);
            openOnly.Visibility = ShowIf(tab == 2);
            string? path = currentDetail.GetProperty("job").GetProperty(tab == 2 ? "checklist" : "worktree").GetString();
            snapshotSource.Visibility = ShowIf(path != null);
            if (path != null)
            {
                var sourcePath = Caption(path);
                ToolTipService.SetToolTip(sourcePath, path);
                snapshotSource.Content = Row(CopyPath(path), sourcePath, new Grid());
            }
            snapshotSearch.PlaceholderText = tab switch
            {
                1 => "Filter changed paths", 2 => "Filter tasks", _ => "Path, job or agent"
            };
            AutomationProperties.SetName(snapshotSearch, snapshotSearch.PlaceholderText);
            var source = currentDetail.GetProperty(tab == 2 ? "checklist" : "repo");
            snapshotGuide.Text = source.ValueKind == JsonValueKind.Null
                ? "No snapshot. Check this job, or see Job for source errors."
                : tab switch
            {
                1 => "Left: index. Right: working tree. A dot means unchanged; ?? means untracked.",
                2 => $"{source.GetProperty("done")} of {source.GetProperty("total")} complete. Edit the original outside Crew, then refresh.",
                _ => "Other jobs sharing paths in this Git repository. Refresh all before comparing."
            };
        }
        finally { settingDetails = false; }
        await InspectPageAsync(start);
    }

    private async Task InspectPageAsync(int start)
    {
        if (selected is not int index || detailTab == 0 || hostClosing) return;
        detailTyping.Stop();
        int generation = ++detailRequest;
        int tab = detailTab;
        snapshotStatus.Text = "Reading snapshot…";
        var page = await CallAsync(new
        {
            op = tab switch { 1 => "paths", 2 => "tasks", _ => "overlaps" }, index, offset = start,
            query = snapshotSearch.Text, openOnly = openOnly.IsChecked == true, change = changes.SelectedItem?.ToString()
        });
        if (detailRequest != generation) return;
        int total = page.GetProperty("total").GetInt32();
        if (start > 0 && start >= total) { await InspectPageAsync(0); return; }
        detailOffset = start;
        detailSize = page.GetProperty("size").GetInt32();
        back.IsEnabled = start > 0;
        forward.IsEnabled = start + detailSize < total;
        snapshotStatus.Text = total == 0 ? "No matches" : $"{start + 1}–{Math.Min(start + detailSize, total)} of {total}";
        snapshotRows.Children.Clear();
        snapshotView.ChangeView(null, 0, null, true);
        foreach (var row in page.GetProperty("rows").EnumerateArray())
        {
            if (tab == 2)
            {
                string state = row.GetProperty("done").GetBoolean() ? "Done" : "Open";
                snapshotRows.Children.Add(Stack(Caption($"Line {row.GetProperty("line")}  ·  {state}"), Prose(row.GetProperty("text").ToString())));
            }
            else if (tab == 1)
            {
                string path = row.GetProperty("path").ToString();
                var code = Label(row.GetProperty("code").ToString());
                ToolTipService.SetToolTip(code, row.GetProperty("kind").ToString());
                snapshotRows.Children.Add(Row(code, Prose(row.GetProperty("label").ToString()), CopyPath(path)));
            }
            else snapshotRows.Children.Add(SharedPath(row));
        }
    }
}
