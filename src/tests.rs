use crate::{
    board::{Board, Job, Status},
    git,
    report::{Filter, Report},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::Builder::new()
        .prefix("crew-fixture-")
        .tempdir_in(".")
        .unwrap();
    let root = std::path::absolute(dir.path()).unwrap();
    (dir, root)
}

fn fixture_git(root: &Path, args: &[&str]) {
    let out = git::command(root)
        .unwrap()
        .args([
            "-c",
            "user.name=Crew fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "Git fixture setup: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn repo(root: &Path) {
    fs::create_dir(root).unwrap();
    fixture_git(
        root,
        &["init", "--quiet", "--initial-branch=main", "--template="],
    );
    fs::write(root.join("old name.txt"), "original\n").unwrap();
    fs::write(root.join("lib.rs"), "original\n").unwrap();
    fixture_git(root, &["add", "--", "old name.txt", "lib.rs"]);
    fixture_git(root, &["commit", "--quiet", "-m", "fixture"]);
}

#[test]
fn linked_worktrees_include_rename_endpoints_but_not_unrelated_clones() {
    let (_dir, root) = fixture();
    let first = root.join("primary");
    let other = root.join("related λ");
    let independent = root.join("different");
    repo(&first);
    repo(&independent);
    fixture_git(
        &first,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "feature",
            other.to_str().unwrap(),
        ],
    );
    fixture_git(&first, &["mv", "--", "old name.txt", "new name.txt"]);
    for path in [&other, &independent] {
        fs::write(path.join("old name.txt"), "different\n").unwrap();
    }
    for path in [&first, &other, &independent] {
        fs::write(path.join("untracked λ.txt"), "new\n").unwrap();
    }
    fs::write(first.join("lib.rs"), "first only\n").unwrap();
    let index = first.join(".git").join("index");
    let before = fs::read(&index).unwrap();
    let jobs: Vec<_> = [first.clone(), other, independent]
        .into_iter()
        .map(|worktree| Job {
            name: worktree.display().to_string(),
            worktree: Some(worktree),
            ..Job::default()
        })
        .collect();
    let mut report = Report::refresh(&jobs, vec![], None, |_| {});
    for r in &report.rows {
        assert!(r.errors.is_empty(), "{:?}", r.errors);
    }
    let main = report.rows[0].repo.as_ref().unwrap();
    assert_eq!(main.branch, "main");
    assert_eq!(main.totals.staged, 1);
    assert_eq!(main.totals.unstaged, 1);
    assert_eq!(main.totals.untracked, 1);
    assert!(
        main.changes
            .iter()
            .any(|c| c.from.as_deref() == Some("old name.txt") && c.path == "new name.txt")
    );
    assert_eq!(report.rows[1].repo.as_ref().unwrap().branch, "feature");
    assert_eq!(report.shared.len(), 2);
    assert_eq!(report.shared[0].path, "old name.txt");
    assert!(report.shared.iter().all(|p| p.jobs == [0, 1]));
    assert!(report.matches(1, &jobs[1], Filter::Overlaps, "FEATURE"));
    assert!(!report.matches(2, &jobs[2], Filter::Overlaps, ""));
    assert_eq!(fs::read(index).unwrap(), before);
    assert_eq!(
        fs::read_to_string(first.join("lib.rs")).unwrap(),
        "first only\n"
    );
    report.invalidate(0, true);
    assert!(report.shared.is_empty());
    assert!(report.by_job.iter().all(Vec::is_empty));
}

#[test]
fn inspection_never_falls_back_to_parent_or_runs_repository_drivers() {
    let (_dir, root) = fixture();
    let path = root.join("selected");
    repo(&path);
    let nested = path.join("not a worktree");
    fs::create_dir(&nested).unwrap();
    assert!(git::inspect(&nested).is_err());
    assert!(git::inspect(&path).unwrap().changes.is_empty());
    fixture_git(
        &path,
        &[
            "config",
            "--local",
            "filter.fixture.clean",
            "disabled-fixture",
        ],
    );
    assert!(
        git::inspect(&path)
            .unwrap_err()
            .to_string()
            .contains("external")
    );
}

#[test]
fn saved_board_is_inert_until_checked_and_reflects_only_chosen_task_file() {
    let (_dir, root) = fixture();
    let path = root.join("board.json");
    let task = root.join("plan.md");
    fs::write(root.join("unselected.md"), "Decision: unrelated\n").unwrap();
    fs::write(&task, "\u{feff}- [X] Ready\n1. [ ] Decision: Ship it?\n* [ ] Test\n- [x] ? Done\n```\n- [ ] not a task\n```\nBlocked: choose a target").unwrap();
    let job = Job {
        name: "Ship β".into(),
        agent: "Pair 1".into(),
        status: Status::Waiting,
        percent: 17,
        checklist: Some(task.clone()),
        questions: "Which branch?\n\n".into(),
        ..Job::default()
    };
    let board = Board {
        jobs: vec![job.clone()],
    };
    board.save(&path).unwrap();
    let loaded = Board::load(&path).unwrap();
    assert_eq!(loaded, board);
    let idle = Report::idle(loaded.jobs.len());
    assert!(idle.rows[0].checked.is_none());
    assert_eq!(idle.rows[0].progress(&job), 17);
    assert_eq!(idle.rows[0].decisions(&job), 1);
    let report = Report::refresh(&loaded.jobs, idle.rows, None, |_| {});
    let reading = &report.rows[0];
    assert_eq!(reading.progress(&job), 50);
    assert_eq!(reading.decisions(&job), 3);
    let list = reading.checklist.as_ref().unwrap();
    assert_eq!(list.decisions[0].line, 2);
    assert_eq!(list.decisions[1].text, "choose a target");
    assert!(report.matches(0, &job, Filter::Decisions, "CHOOSE"));
    assert!(!report.matches(0, &job, Filter::All, "unrelated"));
    assert!(
        !fs::read_to_string(&path)
            .unwrap()
            .contains("choose a target")
    );
    fs::write(&task, "- [x] Decision: Ship it?\n").unwrap();
    let updated = Report::refresh(&loaded.jobs, report.rows, Some(0), |_| {});
    assert_eq!(updated.rows[0].progress(&job), 100);
    assert_eq!(updated.rows[0].decisions(&job), 1);
    fs::remove_file(task).unwrap();
    let missing = Report::refresh(&loaded.jobs, updated.rows, None, |_| {});
    assert!(missing.matches(0, &job, Filter::Issues, "pair"));
    assert_eq!(missing.rows[0].progress(&job), 17);
    let mut edited = loaded;
    edited.jobs[0].questions.clear();
    edited.jobs[0].status = Status::Done;
    edited.jobs[0].checklist = None;
    edited.save(&path).unwrap();
    let restored = Board::load(&path).unwrap();
    assert!(missing.matches(0, &restored.jobs[0], Filter::Done, "Ship"));
    assert_eq!(missing.rows[0].decisions(&restored.jobs[0]), 0);
}

#[test]
fn invalid_input_cannot_replace_good_metadata_or_masquerade_as_an_empty_board() {
    let (_dir, root) = fixture();
    let path = root.join("board.json");
    let mut board = Board::load(&path).unwrap();
    board.jobs.push(Job {
        name: "Valid".into(),
        ..Job::default()
    });
    board.save(&path).unwrap();
    board.jobs[0].worktree = Some(PathBuf::from("relative"));
    assert!(board.save(&path).is_err());
    assert!(Board::load(&path).unwrap().jobs[0].worktree.is_none());
    fs::write(&path, "not JSON").unwrap();
    assert!(Board::load(&path).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "not JSON");
}
