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
    private readonly StackPanel snapshotRows = new() { Spacing = 4 };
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
        summaryView.Padding = snapshotView.Padding = new(0, 0, 8, 6);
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
        var tools = Stack(snapshotSource, Row(RustyUi.Toolbar(openOnly, changes), snapshotSearch, reset),
            Pager(back, snapshotStatus, forward), snapshotGuide);
        tools.Spacing = 4;
        inspector.Children.Add(tools);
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
        AutomationProperties.SetName(copy, $"Copy path: {path}");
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

    private static Border WorktreeCounts(JsonElement snapshot)
    {
        StackPanel Total(string label, string key)
        {
            var count = RustyUi.Cell($"{snapshot.GetProperty(key).GetInt32():N0}", true);
            var column = Stack(RustyUi.Cell(label, true, true), count);
            column.Spacing = 3;
            AutomationProperties.SetName(count, $"{label}: {count.Text}");
            return column;
        }
        return RustyUi.Inset(RustyUi.Tiles(new[]
        {
            Total("Staged", "staged"), Total("Unstaged", "unstaged"),
            Total("Untracked", "untracked"), Total("Unmerged", "conflicts")
        }, 78));
    }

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
        var actions = RustyUi.Toolbar(ActionButton("Edit", () => EditJobAsync(index)), ActionButton("Remove", () => RemoveJobAsync(index, name)));
        if (file != null || root != null) actions.Children.Insert(0, ActionButton("Check", () => CheckAsync(index), true));
        var title = Label(name);
        title.TextWrapping = TextWrapping.Wrap;
        title.MaxLines = 2;
        ToolTipService.SetToolTip(title, name);
        actions.HorizontalAlignment = HorizontalAlignment.Right;
        detailHeader.Children.Add(RustyUi.Pair(title, actions, 470, 1.05));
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
        var owner = Hint(string.IsNullOrWhiteSpace(agent) ? "Unassigned" : agent);
        owner.VerticalAlignment = VerticalAlignment.Center;
        var top = Stack(Row(RustyUi.Badge(job.GetProperty("status").ToString()), owner,
            RustyUi.Cell($"{percent}%", true)), Meter(percent, name), Hint(source));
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
                var origin = RustyUi.Cell(from, true, true);
                origin.VerticalAlignment = VerticalAlignment.Top;
                pending.Children.Add(RustyUi.Cells((origin, 1), (Prose(question.GetProperty("text").ToString()), 4)));
            }
            pending.Children.Add(ActionButton("All decisions for this job", () =>
            {
                JobDecisions(index, name);
                return Task.CompletedTask;
            }));
            overview.Children.Add(Card(pending));
        }
        var sources = new List<Border>();
        if (root != null)
        {
            var repository = Stack(Row(Heading("Worktree"), new Grid(), CopyPath(root)), Hint(root));
            var snapshot = result.GetProperty("repo");
            if (snapshot.ValueKind == JsonValueKind.Object)
            {
                repository.Children.Add(Prose($"{snapshot.GetProperty("branch")}  ·  {snapshot.GetProperty("head")}"));
                if (snapshot.GetProperty("upstream").GetString() is string upstream)
                    repository.Children.Add(Hint($"Upstream: {upstream}  {snapshot.GetProperty("divergence")}"));
                repository.Children.Add(WorktreeCounts(snapshot));
                int changes = snapshot.GetProperty("paths").GetInt32();
                var links = RustyUi.Toolbar();
                if (changes > 0) links.Children.Add(SectionLink(1, $"Inspect {changes} changes"));
                else repository.Children.Add(Hint("Clean. No changed paths reported."));
                if (result.GetProperty("shared").GetInt32() > 0)
                    links.Children.Add(SectionLink(3, $"{result.GetProperty("shared")} shared paths"));
                if (links.Children.Count > 0) repository.Children.Add(links);
            }
            sources.Add(Card(repository));
        }
        if (file != null)
        {
            var tasks = Stack(Row(Heading("Task file"), new Grid(), CopyPath(file)), Hint(file));
            if (list.ValueKind == JsonValueKind.Object)
            {
                if (list.GetProperty("total").GetInt32() == 0) tasks.Children.Add(Hint("No checkboxes found. Using manual progress."));
                else tasks.Children.Add(SectionLink(2, $"Inspect {list.GetProperty("total")} tasks"));
            }
            sources.Add(Card(tasks));
        }
        if (sources.Count > 0) overview.Children.Add(RustyUi.Tiles(sources, 358, 2));
        await SwitchSectionAsync(detailTab, detailOffset);
    }

    private void Feed(int page, JsonElement rows)
    {
        bool decisions = page == 1;
        var stack = feeds[page];
        stack.Children.Clear();
        if (decisions && decisionName != null)
            stack.Children.Add(RustyUi.Inset(Row(new Grid(), JobLabel(decisionName),
                ActionButton("Show all jobs", () => ResetFiltersAsync(1)))));
        stack.Children.Add(Hint(decisions
            ? "Resolve a board question by editing its job. Edit task-file questions outside Crew, then refresh."
            : "Only jobs sharing a Git common directory are compared. Refresh all for a consistent view. Overlap is not proof of a conflict."));
        if (rows.GetArrayLength() == 0)
        {
            stack.Children.Add(RustyUi.Empty(decisions ? "\uE946" : "\uE8C9",
                decisions ? "No matching decisions" : "No matching shared paths",
                "Clear your search or refresh trusted sources. Saved paths are not checked at startup."));
            return;
        }
        if (!decisions)
        {
            stack.Children.Add(SharedPaths(rows));
            return;
        }
        var questions = new List<Border>();
        foreach (var item in rows.EnumerateArray())
        {
            int index = item.GetProperty("index").GetInt32();
            string name = item.GetProperty("job").ToString();
            var open = ActionButton("Open job", () => { Jump(index); return Task.CompletedTask; });
            AutomationProperties.SetName(open, $"Open job: {name}");
            var line = item.GetProperty("line");
            string source = $"Task file  ·  line {line}";
            var actions = RustyUi.Toolbar(open);
            if (line.ValueKind == JsonValueKind.Null)
            {
                int boardLine = item.GetProperty("boardLine").GetInt32();
                source = $"Board  ·  line {boardLine}";
                var edit = ActionButton("Edit question", () => EditJobAsync(index, decisionLine: boardLine));
                AutomationProperties.SetName(edit, $"Edit question in {name}, line {boardLine}");
                actions.Children.Add(edit);
            }
            var agent = Hint(item.GetProperty("agent").ToString());
            agent.VerticalAlignment = VerticalAlignment.Center;
            questions.Add(Card(Stack(JobLabel(name), Row(RustyUi.Badge(source), agent, new Grid()),
                Prose(item.GetProperty("text").ToString()), actions)));
        }
        stack.Children.Add(RustyUi.Tiles(questions, 338, 3));
    }

    private static Grid TableLine(params (FrameworkElement Cell, double? Width)[] columns)
    {
        var row = RustyUi.Cells(columns.Select(column => (column.Cell, 1d)).ToArray());
        for (int i = 0; i < columns.Length; i++)
            if (columns[i].Width is double width) row.ColumnDefinitions[i].Width = new(width);
        row.Padding = new(8, 6, 8, 6);
        return row;
    }

    private static Border TableHead(Grid row)
    {
        var header = RustyUi.Inset(row);
        header.Padding = new(0);
        return header;
    }

    private StackPanel SharedPaths(JsonElement rows)
    {
        static Grid Line(FrameworkElement copy, FrameworkElement identity, FrameworkElement count, FrameworkElement action) =>
            TableLine((copy, 34), (identity, null), (count, 48), (action, 108));
        var table = Stack(TableHead(Line(new Grid(), RustyUi.Cell("Path and job", muted: true),
            RustyUi.Cell("Jobs", true, true), new Grid())));
        table.Spacing = 4;
        foreach (var item in rows.EnumerateArray())
        {
            int index = item.GetProperty("index").GetInt32();
            string path = item.GetProperty("path").ToString();
            var open = ActionButton("Inspect path", () => { Jump(index, path); return Task.CompletedTask; });
            open.Content = new TextBlock { Text = "Inspect path", TextWrapping = TextWrapping.Wrap };
            AutomationProperties.SetName(open, $"Inspect {path} in {item.GetProperty("job")}");
            var identity = Stack(Prose(path), Hint($"{item.GetProperty("job")}  ·  {item.GetProperty("agent")}  ·  {item.GetProperty("branch")}"));
            identity.Spacing = 3;
            table.Children.Add(Line(CopyPath(path), identity, RustyUi.Cell(item.GetProperty("count").ToString(), true), open));
        }
        return table;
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
        snapshotGuide.Visibility = ShowIf(total > 0);
        snapshotRows.Children.Clear();
        snapshotView.ChangeView(null, 0, null, true);
        var rows = page.GetProperty("rows");
        if (total == 0)
        {
            bool hasSnapshot = currentDetail.GetProperty(tab == 2 ? "checklist" : "repo").ValueKind == JsonValueKind.Object;
            bool filtered = !string.IsNullOrWhiteSpace(snapshotSearch.Text) ||
                (tab == 1 && changes.SelectedIndex > 0) || (tab == 2 && openOnly.IsChecked == true);
            string title = tab switch { 1 => "No changed paths", 2 => "No tasks", _ => "No shared paths" };
            snapshotRows.Children.Add(RustyUi.Empty(tab == 2 ? "\uE9D5" : "\uE8B7",
                hasSnapshot ? title : "No snapshot yet",
                !hasSnapshot ? "Use Check to read this job’s sources. See Job for any errors."
                    : filtered ? "Clear the search and filters to see the full snapshot."
                    : tab == 2 ? "No checkboxes were found in this task file. Progress is manual."
                    : tab == 1 ? "The last Git check reported no changes."
                    : "Refresh all to compare other jobs in this repository."));
            return;
        }
        if (tab == 3)
        {
            snapshotRows.Children.Add(SharedPaths(rows));
            return;
        }
        Grid Line(FrameworkElement first, FrameworkElement middle, FrameworkElement last) => tab == 2
            ? TableLine((first, 60), (middle, 54), (last, null))
            : TableLine((first, 44), (middle, null), (last, 34));
        snapshotRows.Children.Add(TableHead(tab == 2
            ? Line(RustyUi.Cell("Line", true, true), RustyUi.Cell("State", muted: true), RustyUi.Cell("Task", muted: true))
            : Line(RustyUi.Cell("Code", muted: true), RustyUi.Cell("Changed path", muted: true), new Grid())));
        foreach (var row in rows.EnumerateArray())
        {
            if (tab == 2)
            {
                bool done = row.GetProperty("done").GetBoolean();
                snapshotRows.Children.Add(Line(RustyUi.Cell(row.GetProperty("line").ToString(), true, true),
                    RustyUi.Cell(done ? "Done" : "Open", muted: done), Prose(row.GetProperty("text").ToString())));
            }
            else
            {
                string path = row.GetProperty("path").ToString();
                var code = RustyUi.Cell(row.GetProperty("code").ToString());
                code.FontFamily = new Microsoft.UI.Xaml.Media.FontFamily("Consolas");
                string kind = row.GetProperty("kind").ToString();
                ToolTipService.SetToolTip(code, kind);
                AutomationProperties.SetName(code, $"{kind}: {code.Text}");
                snapshotRows.Children.Add(Line(code, Prose(row.GetProperty("label").ToString()), CopyPath(path)));
            }
        }
    }
}
