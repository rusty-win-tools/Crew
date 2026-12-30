use crate::board::local_path;
use anyhow::{Context, Result, ensure};
use std::{fs::File, io::Read, path::Path};

const MAX_TASK_FILE: u64 = 1024 * 1024;

#[derive(Debug)]
pub struct Task {
    pub line: usize,
    pub text: String,
    pub done: bool,
}

#[derive(Debug)]
pub struct Question {
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Checklist {
    pub tasks: Vec<Task>,
    pub done: usize,
    pub decisions: Vec<Question>,
}

fn bullet(s: &str) -> &str {
    if let Some(body) = s.strip_prefix(['-', '*', '+'])
        && body.starts_with(char::is_whitespace)
    {
        return body.trim_start();
    }
    let rest = s.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() < s.len()
        && let Some(body) = rest.strip_prefix(['.', ')'])
        && body.starts_with(char::is_whitespace)
    {
        return body.trim_start();
    }
    s
}

fn question(s: &str) -> Option<&str> {
    if let Some(body) = s.strip_prefix('?') {
        return Some(body.trim());
    }
    let (prefix, body) = s.split_once(':')?;
    (prefix.eq_ignore_ascii_case("decision") || prefix.eq_ignore_ascii_case("blocked"))
        .then(|| body.trim())
}

impl Checklist {
    pub fn read(path: &Path) -> Result<Self> {
        ensure!(local_path(path), "Select a local task file.");
        let file = File::open(path).context("Cannot open task file")?;
        ensure!(file.metadata()?.is_file(), "Select a regular task file.");
        let mut contents = String::new();
        file.take(MAX_TASK_FILE + 1)
            .read_to_string(&mut contents)
            .context("Cannot read task file as UTF-8")?;
        ensure!(
            contents.len() as u64 <= MAX_TASK_FILE,
            "Task file exceeds 1 MiB."
        );
        Ok(Self::parse(&contents))
    }

    fn parse(contents: &str) -> Self {
        let mut list = Self::default();
        let mut fence: Option<char> = None;
        for (number, raw) in contents.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = number + 1;
            let trimmed = raw.trim();
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                let marker = trimmed.chars().next();
                if fence.is_none() {
                    fence = marker;
                } else if fence == marker {
                    fence = None;
                }
                continue;
            }
            if fence.is_some() {
                continue;
            }
            let mut text = bullet(trimmed);
            let done = text.starts_with("[x]") || text.starts_with("[X]");
            if done || text.starts_with("[ ]") {
                text = text[3..].trim();
                list.tasks.push(Task {
                    line,
                    text: text.to_owned(),
                    done,
                });
                if done {
                    list.done += 1;
                    continue;
                }
            }
            if let Some(q) = question(text).filter(|q| !q.is_empty()) {
                list.decisions.push(Question {
                    line,
                    text: q.to_owned(),
                });
            }
        }
        list
    }
}
