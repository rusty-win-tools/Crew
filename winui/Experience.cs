using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly TextBox[] queries = [new(), new(), new()];
    private readonly TextBlock[] ranges = [Hint(""), Hint(""), Hint("")];
    private readonly TextBlock[] summaries = [Hint("Opening board…"), Hint(""), Hint("")];
    private readonly Button[] previous = new Button[3], next = new Button[3];
    private readonly StackPanel[] feeds = [new(), new(), new()];
    private readonly int[] offsets = new int[3], requests = new int[3], sizes = [30, 30, 30];
    private readonly ListView jobList = new() { SelectionMode = ListViewSelectionMode.Single };
    private readonly Border boardPanes = new();
    private readonly Border boardMessage = new() { Visibility = Visibility.Collapsed };
    private readonly StackPanel overview = new() { Spacing = 10 };
    private readonly ComboBox filter = new() { PlaceholderText = "All jobs", MinWidth = 152 };
    private readonly CheckBox automatic = new() { Content = "Refresh every minute" };
    private readonly Button history = new() { Visibility = Visibility.Collapsed };
    private readonly DispatcherTimer typing = new() { Interval = TimeSpan.FromMilliseconds(220) };
    private readonly DispatcherTimer poll = new() { Interval = TimeSpan.FromMilliseconds(400) };
    private readonly DispatcherTimer minute = new() { Interval = TimeSpan.FromMinutes(1) };
    private Task? opening;
    private string[] statuses = [];
    private string boardInfo = "";
    private int? selected, decisionJob;
    private string? decisionName, jumpPath;
    private int selectedGeneration, jobCount;
    private bool checking, filling, committing;

    private void BuildPages()
    {
        ReceivePathsAsync = paths => EditJobAsync(null, paths);
        PageSurface.AllowDrop = true;
        PageSurface.DragOver += (_, args) =>
        {
            if (!checking && !committing && !hostDialog && args.DataView.Contains(StandardDataFormats.StorageItems))
                args.AcceptedOperation = DataPackageOperation.Copy;
        };
        PageSurface.Drop += async (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            args.Handled = true;
            await GuardAsync(async () => await EditJobAsync(null, await DropPathsAsync(args)));
        };
        history.Click += async (_, _) => await GuardAsync(HistoryAsync);
        CanClosePreviewAsync = () =>
        {
            if (checking || committing) Notify("Wait for the active check or save to finish before closing.");
            return Task.FromResult(!checking && !committing);
        };
        string[] titles = ["Board", "Decisions", "Overlaps"];
        string[] icons = ["\uE8F1", "\uE946", "\uE8C9"];
        string[] prompts = ["Search jobs, agents, paths or tasks", "Search questions, jobs or agents", "Search shared paths, jobs or agents"];
        for (int i = 0; i < titles.Length; i++)
        {
            int page = i;
            queries[i].PlaceholderText = prompts[i];
            queries[i].MaxLength = 300;
            AutomationProperties.SetName(queries[i], prompts[i]);
            queries[i].TextChanged += (_, _) =>
            {
                if (filling) return;
                offsets[page] = 0;
                typing.Stop();
                typing.Start();
            };
            previous[i] = IconButton("\uE76B", "Previous page");
            next[i] = IconButton("\uE76C", "Next page");
            previous[i].Click += async (_, _) => await GuardAsync(() => LoadPageAsync(page, Math.Max(0, offsets[page] - sizes[page])));
            next[i].Click += async (_, _) => await GuardAsync(() => LoadPageAsync(page, offsets[page] + sizes[page]));
            feeds[i].Spacing = 10;
            var actions = RustyUi.Toolbar(ActionButton("Refresh all", () => CheckAsync(null)),
                ActionButton("New job", () => EditJobAsync(null), true));
            AddPage(titles[i], icons[i], MakePage(i), () => LoadPageAsync(page, offsets[page]), actions);
        }
        AutomationProperties.SetName(filter, "Job status or issue filter");
        AutomationProperties.SetName(jobList, "Tracked jobs");
        filter.SelectionChanged += async (_, _) =>
        {
            if (!filling) await GuardAsync(() => LoadPageAsync(0, 0));
        };
        jobList.SelectionChanged += async (_, _) =>
        {
            if (!filling && jobList.SelectedItem is ListViewItem { Tag: int index })
                await GuardAsync(() => SelectAsync(index));
        };
        typing.Tick += async (_, _) =>
        {
            typing.Stop();
            await GuardAsync(() => LoadPageAsync(hostIndex, offsets[hostIndex]));
        };
        poll.Tick += async (_, _) =>
        {
            poll.Stop();
            await GuardAsync(() => CheckAsync(null, true));
        };
        minute.Tick += async (_, _) =>
        {
            if (!hostDialog && !checking && !committing && automatic.IsChecked == true && jobCount > 0)
                await GuardAsync(() => CheckAsync(null));
        };
        automatic.Checked += async (_, _) => await GuardAsync(async () =>
        {
            if (jobCount == 0 || !await ConfirmAsync("Refresh saved sources?", "Read all saved worktrees and task files now, then every minute for this session only.", "Start checks"))
            {
                automatic.IsChecked = false;
                return;
            }
            minute.Start();
            await CheckAsync(null);
        });
        automatic.Unchecked += (_, _) => minute.Stop();
        detailTyping.Tick += async (_, _) =>
        {
            detailTyping.Stop();
            await GuardAsync(() => InspectPageAsync(0));
        };
        AddAccelerator(VirtualKey.N, VirtualKeyModifiers.Control, async () => await GuardAsync(() => EditJobAsync(null)));
        AddAccelerator(VirtualKey.F, VirtualKeyModifiers.Control, () => queries[hostIndex].Focus(FocusState.Keyboard));
        AddAccelerator(VirtualKey.F5, VirtualKeyModifiers.None, async () => await GuardAsync(() => CheckAsync(null)));
    }

    private static StackPanel Stack(params UIElement[] items)
    {
        var panel = new StackPanel { Spacing = 10 };
        foreach (var item in items) panel.Children.Add(item);
        return panel;
    }

    private static Grid Pager(Button back, TextBlock label, Button forward)
    {
        label.TextAlignment = TextAlignment.Center;
        label.VerticalAlignment = VerticalAlignment.Center;
        return Row(back, label, forward);
    }

    private static TextBlock JobLabel(string text)
    {
        var label = Label(text);
        label.TextWrapping = TextWrapping.Wrap;
        label.TextTrimming = TextTrimming.None;
        return label;
    }

    private static ScrollViewer Scroll(UIElement content) => new()
    {
        Content = content, VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
        HorizontalScrollMode = ScrollMode.Disabled, Padding = new(0, 0, 10, 8)
    };

    private static TextBlock Hint(string text)
    {
        var note = Caption(text);
        note.TextTrimming = TextTrimming.None;
        note.TextWrapping = TextWrapping.Wrap;
        return note;
    }

    private static TextBlock Prose(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };

    private static ProgressBar Meter(int value, string name)
    {
        var bar = new ProgressBar { Minimum = 0, Maximum = 100, Value = value };
        AutomationProperties.SetName(bar, $"{name} progress");
        return bar;
    }

    private Grid MakePage(int page)
    {
        var reset = IconButton("\uE711", "Clear search and reset filters");
        reset.Click += async (_, _) => await GuardAsync(() => ResetFiltersAsync(page));
        previous[page].IsEnabled = next[page].IsEnabled = false;
        var search = Row(page == 0 ? filter : new Grid(), queries[page], reset);
        var tools = RustyUi.Pair(search, Pager(previous[page], ranges[page], next[page]), 560, 2.5);
        summaries[page].VerticalAlignment = VerticalAlignment.Center;
        var top = Stack(page == 0 ? RustyUi.Pair(summaries[0], RustyUi.Toolbar(automatic, history), 670, 1.26)
            : summaries[page], tools);
        top.Spacing = 6;
        var grid = new Grid { RowSpacing = 12 };
        grid.RowDefinitions.Add(new() { Height = GridLength.Auto });
        grid.RowDefinitions.Add(new());
        grid.Children.Add(top);
        var body = page == 0 ? BoardWorkspace() : Scroll(feeds[page]);
        Grid.SetRow(body, 1);
        grid.Children.Add(body);
        return grid;
    }

    private ScrollViewer BoardWorkspace()
    {
        const double breakpoint = 690;
        var jobs = Card(jobList);
        jobs.Padding = new(4);
        jobs.VerticalAlignment = VerticalAlignment.Top;
        var details = BuildDetails();
        var pair = RustyUi.Pair(jobs, details, breakpoint, .52);
        boardPanes.Child = pair;
        var body = Scroll(Stack(boardPanes, boardMessage));
        void Fit()
        {
            bool stacked = pair.ActualWidth < breakpoint;
            double available = body.ActualHeight - 10;
            jobList.MaxHeight = stacked ? 204 : Math.Max(220, available - 10);
            details.Height = stacked ? double.NaN : Math.Max(400, available);
        }
        body.SizeChanged += (_, _) => Fit();
        pair.SizeChanged += (_, _) => Fit();
        return body;
    }

    private void ShowBoardMessage(UIElement message)
    {
        boardPanes.Visibility = Visibility.Collapsed;
        boardMessage.Child = message;
        boardMessage.Visibility = Visibility.Visible;
    }

    private async Task ResetFiltersAsync(int page)
    {
        typing.Stop();
        filling = true;
        try
        {
            if (page == 0 && filter.Items.Count > 0) filter.SelectedIndex = 0;
            if (page == 1) { decisionJob = null; decisionName = null; }
            queries[page].Text = "";
        }
        finally { filling = false; }
        await LoadPageAsync(page, 0);
    }

    private async Task OpenBoardAsync()
    {
        var config = await CallAsync(new { op = "open" });
        filling = true;
        try
        {
            filter.ItemsSource = config.GetProperty("filters").EnumerateArray().Select(f => f.ToString()).ToArray();
            filter.SelectedIndex = 0;
            statuses = config.GetProperty("statuses").EnumerateArray().Select(s => s.ToString()).ToArray();
        }
        finally { filling = false; }
    }

    private async Task LoadPageAsync(int page, int offset)
    {
        int generation = ++requests[page];
        opening ??= OpenBoardAsync();
        try { await opening; }
        catch
        {
            opening = null;
            Status("Could not load saved jobs.");
            var message = Stack(RustyUi.Empty("\uE7BA", "Board unavailable",
                "Your board has not been replaced. Restore or move the file, then retry."),
                ActionButton("Retry", () => LoadPageAsync(page, 0)));
            if (page == 0) ShowBoardMessage(message);
            else
            {
                feeds[page].Children.Clear();
                feeds[page].Children.Add(message);
            }
            throw;
        }
        string op = page switch { 0 => "board", 1 => "decisions", _ => "overlaps" };
        var data = await CallAsync(new
        {
            op, filter = filter.SelectedItem?.ToString(), query = queries[page].Text, offset,
            index = page == 1 ? decisionJob : null
        });
        if (generation != requests[page]) return;
        var result = page == 0 ? data.GetProperty("page") : data;
        int total = result.GetProperty("total").GetInt32();
        sizes[page] = result.GetProperty("size").GetInt32();
        if (offset > 0 && offset >= total) { await LoadPageAsync(page, 0); return; }
        offsets[page] = offset;
        var rows = result.GetProperty("rows");
        ranges[page].Text = total == 0 ? "No matches" : $"{offset + 1}–{offset + rows.GetArrayLength()} of {total}";
        previous[page].IsEnabled = offset > 0;
        next[page].IsEnabled = offset + sizes[page] < total;
        if (page != 0)
        {
            Feed(page, rows);
            return;
        }
        jobCount = data.GetProperty("count").GetInt32();
        history.Content = data.GetProperty("history").GetString();
        history.Visibility = ShowIf(history.Content != null);
        automatic.IsEnabled = jobCount > 0;
        if (jobCount == 0) automatic.IsChecked = false;
        int uncheckedCount = data.GetProperty("unchecked").GetInt32();
        boardInfo = $"{jobCount} jobs  ·  {data.GetProperty("decisions")} decisions  ·  {data.GetProperty("overlaps")} shared paths" +
            (uncheckedCount > 0 ? $"  ·  {uncheckedCount} not checked this session" : "");
        if (!checking) Status(boardInfo);
        await DisplayJobsAsync(rows);
    }

    private void Status(string message)
    {
        foreach (var line in summaries) line.Text = message;
    }

    private async Task DisplayJobsAsync(JsonElement rows)
    {
        selectedGeneration++;
        filling = true;
        try
        {
            jobList.Items.Clear();
            int position = 0;
            foreach (var row in rows.EnumerateArray())
            {
                int index = row.GetProperty("index").GetInt32();
                if (selected == index) position = jobList.Items.Count;
                int pct = row.GetProperty("percent").GetInt32();
                string title = row.GetProperty("name").ToString();
                string owner = $"{row.GetProperty("status")}  ·  {row.GetProperty("agent")}";
                var parts = new List<string>();
                if (row.GetProperty("issues").GetBoolean()) parts.Add("Issue");
                if (row.GetProperty("pending").GetInt32() > 0) parts.Add($"{row.GetProperty("pending")} pending");
                if (row.GetProperty("shared").GetInt32() > 0) parts.Add($"{row.GetProperty("shared")} shared");
                if (row.GetProperty("paths").ValueKind == JsonValueKind.Number) parts.Add($"{row.GetProperty("paths")} paths");
                if (row.GetProperty("unchecked").GetBoolean()) parts.Add("Not checked");
                if (parts.Count == 0) parts.Add(row.GetProperty("tasks").GetBoolean() ? "Task file" : "Manual");
                string flags = string.Join("  ·  ", parts);
                var name = RustyUi.Cell(title);
                name.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
                var tile = Stack(RustyUi.Cells((name, 3.6), (RustyUi.Cell($"{pct}%", true), 1)),
                    RustyUi.Cell(owner, muted: true), Meter(pct, title), Hint(flags));
                tile.Spacing = 5;
                var item = new ListViewItem
                {
                    Content = tile, Tag = index, Style = StyleFor("ResultItem")
                };
                AutomationProperties.SetName(item, $"{title}, {owner}, {pct}%, {flags}");
                ToolTipService.SetToolTip(item, $"{title}\n{owner}\n{flags}");
                jobList.Items.Add(item);
            }
            if (jobList.Items.Count > 0) jobList.SelectedIndex = position;
        }
        finally { filling = false; }
        if (jobList.SelectedItem is ListViewItem { Tag: int job })
        {
            boardMessage.Visibility = Visibility.Collapsed;
            boardMessage.Child = null;
            boardPanes.Visibility = Visibility.Visible;
            jobList.ScrollIntoView(jobList.SelectedItem);
            await SelectAsync(job);
            return;
        }
        selected = null;
        ClearDetails();
        ShowBoardMessage(Stack(RustyUi.Empty(jobCount == 0 ? "\uE8F1" : "\uE721",
            jobCount == 0 ? "Track your first job" : "No matching jobs",
            jobCount == 0 ? "Name a teammate or agent. Drop a trusted Git worktree or a UTF-8 task list to validate and attach it. Git runs only on approved checks."
                : "Clear the search or choose All jobs to see the full board."),
            jobCount == 0 ? ActionButton("New job", () => EditJobAsync(null), true) :
                ActionButton("Reset filters", () => ResetFiltersAsync(0))));
    }

    private async Task CheckAsync(int? index, bool polling = false)
    {
        if (!polling && (checking || committing || hostDialog)) return;
        if (!polling && jobCount == 0) { Notify("Add a job before checking sources."); return; }
        checking = true;
        try
        {
            var progress = await CallAsync(new { op = polling ? "poll" : "check", index });
            if (progress.GetProperty("busy").GetBoolean())
            {
                Status($"Checking {progress.GetProperty("started")} of {progress.GetProperty("total")}  ·  {progress.GetProperty("name")}");
                if (!hostClosing) poll.Start();
                return;
            }
            checking = false;
            await LoadPageAsync(0, offsets[0]);
            if (hostIndex != 0) await LoadPageAsync(hostIndex, offsets[hostIndex]);
            if (automatic.IsChecked == true) { minute.Stop(); minute.Start(); }
        }
        catch
        {
            checking = false;
            automatic.IsChecked = false;
            Status("Check failed. Previous snapshots are retained.");
            throw;
        }
    }

    private void Jump(int index, string? path = null)
    {
        filling = true;
        filter.SelectedIndex = 0;
        queries[0].Text = "";
        filling = false;
        selected = index;
        jumpPath = path;
        ResetDetailSelection();
        offsets[0] = index / sizes[0] * sizes[0];
        GoTo(0);
    }

    private void JobDecisions(int index, string name)
    {
        filling = true;
        decisionJob = index;
        decisionName = name;
        queries[1].Text = "";
        filling = false;
        offsets[1] = 0;
        GoTo(1);
    }

    partial void OnPreviewClosed()
    {
        typing.Stop();
        detailTyping.Stop();
        poll.Stop();
        minute.Stop();
    }
}
