<p align="center"><img src="docs/images/banner.svg" width="100%" alt="Rusty Crew: Track coding work and overlapping file changes"></p>
<h1 align="center"><img src="docs/images/icon.svg" width="40" height="40" align="middle" alt=""> Rusty Crew</h1>
<p align="center">
  <a href="https://github.com/rusty-win-tools/Crew/actions/workflows/windows.yml"><img src="https://github.com/rusty-win-tools/Crew/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows CI and release"></a>
  <a href="https://github.com/rusty-win-tools/Crew/actions/workflows/security.yml"><img src="https://github.com/rusty-win-tools/Crew/actions/workflows/security.yml/badge.svg?branch=main" alt="Repository security"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>
<p align="center"><a href="#windows-downloads">Install</a> &middot; <a href="#track-a-job">Track a job</a> &middot; <a href="#build">Build</a> &middot; <a href="https://github.com/rusty-win-tools/Crew/blob/main/docs/images/icon.ico?raw=true">Windows icon</a></p>

Crew is a local board for coding jobs on Windows x64 and ARM64. Name each agent or teammate yourself. Crew does not launch agents, inspect accounts or processes, read chat history, discover repositories in the background or send decisions anywhere.

## Windows downloads

Choose the download that matches **Settings > System > About > System type**. No GitHub account is required.

| Your PC | Installer | Portable |
| --- | --- | --- |
| Intel or AMD (x64) | [Install x64](https://github.com/rusty-win-tools/Crew/releases/latest/download/Crew-windows-x64.msi) | [x64 ZIP](https://github.com/rusty-win-tools/Crew/releases/latest/download/Crew-windows-x64.zip) |
| Windows on Arm (ARM64) | [Install ARM64](https://github.com/rusty-win-tools/Crew/releases/latest/download/Crew-windows-arm64.msi) | [ARM64 ZIP](https://github.com/rusty-win-tools/Crew/releases/latest/download/Crew-windows-arm64.zip) |

- **Installer:** Close the app before updating. Run the MSI, then open **Rusty Crew** from Start. It installs for your account only. Uninstall in **Settings > Apps** without removing your data or portable copies.
- **Portable:** Extract the **entire ZIP** into a new folder and run `Crew.exe`. Keep `rusty-crew-engine.exe`, the runtime, resources and subfolders together.

Both formats contain the WinUI 3 app, its local Rust engine, .NET and the Windows App SDK.
`Crew.exe` alone is not a portable copy. To check the download in PowerShell, run
`Get-FileHash .\Crew-windows-x64.msi -Algorithm SHA256`, replacing the filename with your MSI or ZIP.
Compare the hash with the entry in [SHA256SUMS.txt](https://github.com/rusty-win-tools/Crew/releases/latest/download/SHA256SUMS.txt) from the same release.

## Track a job

1. Choose **New job**, or drop one worktree folder or task file. Set a name, optional agent label, status, manual progress, notes and pending questions (one per line).
2. Optionally attach a trusted Git worktree **root** containing `.git`, an explicit UTF-8 task file, or both. **Save and check job** checks just that job. Jobs without sources are manual. **Edit** changes board metadata; **Remove** requires confirmation and never deletes source files.
3. Use **Refresh all** to take fresh snapshots of the saved sources, or **Check** on one job. **Refresh every minute** is opt-in for this session only. On restart the board loads metadata without checking saved paths.
4. Search by job, agent, status, branch, file, task or note. Narrow the list to open or completed work, decisions, overlaps or errors/conflicts. The selected job shows progress, latest Git status, task lines and shared paths. The copy button copies a path; it does not open or execute it.
5. Use **Decisions** to find pending questions. Edit a board question to resolve it, or update its source file outside Crew and refresh. **Overlaps** links each affected job to its changed path. Refresh all before comparing worktrees checked at different times.

### Task file format

Attach a Markdown or plain-text file up to 1 MiB. For example:

```text
- [x] Add the parser
- [ ] Update the preview
- [ ] Decision: Keep the old export format?
? Who will validate the ARM64 build?
```

Progress above is 1/3. Bare, bulleted or numbered `[ ]` and `[x]`/`[X]` lines count, except in fenced code blocks. An open item or standalone line starting with `?`, `Decision:` or `Blocked:` contributes a decision. Completed decisions drop out. With no checkboxes, or when the file cannot be read, the job uses its manual percentage. Job status is always your own label, not an inferred agent state. Crew never edits task files.

### Git and privacy

- For repo checks, install recent Git for Windows (2.46+ recommended) with `git.exe` on `PATH`, then restart Crew. Manual jobs and task files do not require Git. If Git reports a different worktree root or an access problem, choose the correct root and check its permissions. Crew does not override Git's ownership checks.
- Checks run local `git config` queries, `git rev-parse` and NUL-delimited `git status --porcelain=v2 --branch`. They disable optional index writes, hooks, filesystem monitors, prompts, network protocols and lazy fetching. Repositories with local config includes or external filter/diff drivers are skipped rather than running their commands. Global and system Git config are disabled, so output can differ from your usual terminal.
- Status includes staged, unstaged, unmerged and untracked paths, not ignored files, submodule changes or already-committed branch diffs. The first status character describes the index, the second the working tree. `.` means unchanged, `M` modified, `A` added, `D` deleted, `R` renamed and `??` untracked. Non-UTF-8 paths and status over 16 MiB produce an error, not a partial list.
- Paths are compared case-insensitively only for jobs with the same canonical common Git directory, including linked worktrees. Both ends of renames participate. Different clones do not match. Overlap is a coordination hint, not a merge-conflict prediction or proof of which agent edited a file.
- `%LOCALAPPDATA%\Rusty\Crew.WinUI\board.json` stores the job metadata and selected paths in plain text. Avoid putting secrets in notes. The same folder holds appearance settings and a session lock. Git and task snapshots stay in memory. If the board is invalid, Crew refuses to overwrite it; restore or move it and use **Retry**.

| Shortcut | Action |
| --- | --- |
| Ctrl+N | Add a job |
| Ctrl+F | Focus the current page's search |
| F5 | Refresh every saved job |
| Esc | Cancel a dialog |
| Ctrl+B | Toggle compact sidebar |

## App updates

**App updates > Check for updates** compares this copy with the latest stable release on GitHub.
Turn on **Check automatically** for daily checks while the app is open and an in-app notice for each new version.
Checks are optional and off by default. They request only this app's public release address, never upload
your files or install anything. Check preferences and results are saved locally.

## Worksets and offline guide

Open **Worksets** from the sidebar or press **Ctrl+Alt+J**. Search page names,
saved worksets and the built-in guide. Press Enter to open the first matching page.
Choose **Build**, add pages in the order you use them, rearrange the steps and
save a named workset. Reopen it under **Saved** and choose a step to go there.
Press **Ctrl+Alt+J** again to pick up at the next step. A step changes the view;
it never automatically runs a command. Up to 24 worksets are stored locally in
`worksets.txt` alongside appearance settings.

To reuse inputs, drop them into the app first. **Attach last drop** adds up to
64 local paths to a draft. Saving records the paths in plain text, not the files
or unsaved changes. Review the list and use **Open inputs in this view** to send
it through the normal drop handler. Existing format and item limits still apply.
Removing a workset never removes source files.

From Hub or a shortcut, `Crew.exe --handoff "C:\Example\input"` routes local
paths through the same import flow at startup. Use supported input types only.

## WinUI 3 and local builds

The Windows downloads use WinUI 3 and a local Rust engine. Settings and
Worksets live in `%LOCALAPPDATA%\Rusty\Crew.WinUI`, separate from the classic app.

For a framework-dependent build, use the .NET 10 SDK, Windows App Runtime 2, stable Rust
for MSVC, Visual C++ tools and the Windows SDK:

```powershell
dotnet build .\winui\RustyCrew.csproj -c Release -r win-x64 -p:Platform=x64
cargo test --locked --release --manifest-path .\winui\engine\Cargo.toml
```

Open `Crew.exe` in the build output. Keep `rusty-crew-engine.exe` and
the other output files beside it. Press **Ctrl+Alt+J** for Worksets and help.

For a self-contained build, run `.\release.ps1` from the repository root.
It checks the Rust engine, publishes the WinUI project and verifies the ZIP
under `dist`. The root Cargo project also contains the classic interface.
GitHub Actions builds x64 and ARM64, checks the installers against the ZIPs,
and publishes both formats and checksums only for the PR merge at the tip of `main`.

## Build

Use stable Rust for Windows MSVC, Visual Studio C++ build tools, the Windows SDK and recent Git for Windows. For an ARM64 cross-build install the corresponding MSVC tools and Rust target.

```powershell
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
.\release.ps1
.\release.ps1 -Architecture arm64
```

Tests create and remove isolated fixtures inside the project directory. Git setup writes only those disposable repositories, using a fixture identity. Tests cover linked worktrees, renames, unrelated repositories, read-only status, task progress, pending questions, filtering and board storage.

### Build the Windows installer

From the repository root in PowerShell 7.3 or later, with the .NET 10 SDK:

```powershell
.\release.ps1 -Architecture x64
.\installer\build.ps1 -Architecture x64
```

Use `arm64` in both commands for Windows on Arm. The installer script restores WiX 5.0.2
in a temporary folder and checks every installed file against the ZIP before writing
the MSI to `dist`.
