use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs::{self, File, Metadata},
    io::Read,
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf},
};
use windows_sys::Win32::{
    Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW},
    System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE},
};

fn local_metadata(path: &Path) -> Result<Metadata> {
    ensure!(crate::store::local(path), "Choose a full local drive path.");
    let root = [
        u16::from(path.to_string_lossy().as_bytes()[0]),
        b':' as u16,
        b'\\' as u16,
        0,
    ];
    ensure!(
        matches!(
            unsafe { GetDriveTypeW(root.as_ptr()) },
            DRIVE_FIXED | DRIVE_REMOVABLE
        ),
        "Choose a fixed or removable local drive."
    );
    let mut part = PathBuf::new();
    let mut located = None;
    for component in path.components() {
        ensure!(
            !matches!(component, Component::ParentDir),
            "Choose a full path without parent segments."
        );
        part.push(component);
        if matches!(component, Component::Normal(_)) {
            let info = fs::symlink_metadata(&part).context("Source unavailable.")?;
            ensure!(
                info.file_attributes() & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_REPARSE_POINT)
                    == 0,
                "Choose a local copy, not a link or online-only file."
            );
            located = Some(info);
        }
    }
    located.context("Choose a folder or task file, not the drive root.")
}

fn text(path: &Path, limit: u64) -> Result<String> {
    let mut contents = String::new();
    File::open(path)?
        .take(limit + 1)
        .read_to_string(&mut contents)
        .context("Expected UTF-8 text.")?;
    ensure!(
        contents.len() as u64 <= limit && !contents.contains('\0'),
        "Choose plain UTF-8 text within the size limit."
    );
    Ok(contents)
}

pub fn task_extension(path: &Path) -> Result<()> {
    ensure!(
        path.extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| matches!(s.to_ascii_lowercase().as_str(), "md" | "markdown" | "txt")),
        "Choose a UTF-8 .md, .markdown or .txt task file."
    );
    Ok(())
}

pub fn task_file(path: &Path) -> Result<()> {
    task_extension(path)?;
    let info = local_metadata(path)?;
    ensure!(info.is_file(), "Choose a regular task file.");
    const LIMIT: u64 = 1024 * 1024;
    ensure!(info.len() <= LIMIT, "Task file exceeds 1 MiB.");
    text(path, LIMIT)?;
    Ok(())
}

fn git_directory(root: &Path, value: &str) -> Result<PathBuf> {
    let target = Path::new(value.trim());
    ensure!(
        !target.as_os_str().is_empty() && !value.trim().contains(['\r', '\n']),
        "Invalid Git directory reference."
    );
    let path = root.join(target);
    ensure!(
        crate::store::local(&path),
        "Expected a local Git directory."
    );
    let path = std::path::absolute(path)?;
    ensure!(local_metadata(&path)?.is_dir(), "Missing Git directory.");
    Ok(path)
}

pub fn worktree(path: &Path) -> Result<()> {
    ensure!(local_metadata(path)?.is_dir(), "Select a worktree folder.");
    let dotgit = path.join(".git");
    let marker = local_metadata(&dotgit)
        .context("Select a worktree root containing a .git folder or file.")?;
    let directory = if marker.is_file() {
        let file = text(&dotgit, 4096)?;
        git_directory(
            path,
            file.strip_prefix("gitdir: ")
                .context("Invalid .git file.")?,
        )?
    } else {
        ensure!(marker.is_dir(), "Expected a .git folder or file.");
        dotgit
    };
    let common = directory.join("commondir");
    match fs::symlink_metadata(&common) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
        Ok(_) => {
            ensure!(
                local_metadata(&common)?.is_file(),
                "Invalid Git common directory file."
            );
            git_directory(&directory, &text(&common, 4096)?)?;
        }
    }
    Ok(())
}

pub fn review(request: &Value) -> Result<Value> {
    let paths: Vec<PathBuf> = serde_json::from_value(request["paths"].clone())?;
    let [path] = paths.as_slice() else {
        anyhow::bail!("Choose one Git worktree folder or task file at a time.");
    };
    let folder = local_metadata(path)?.is_dir();
    let expected = request["kind"].as_str();
    if folder {
        ensure!(expected != Some("file"), "Choose a regular task file.");
        worktree(path)?;
    } else {
        ensure!(expected != Some("folder"), "Choose a worktree folder.");
        task_file(path)?;
    }
    Ok(json!({"path":path, "folder":folder}))
}
