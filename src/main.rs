use std::path::Path;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    match handoff(Path::new(".")) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("relay: {message}");
            ExitCode::FAILURE
        }
    }
}

/// A `git` command that runs in `dir`.
///
/// `GIT_DIR` and `GIT_WORK_TREE` are removed so they can't point Git at a
/// different repository from the one containing `dir`.
fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE");
    command
}

/// The branch checked out in `dir`, or `None` if HEAD is detached.
fn current_branch(dir: &Path) -> Result<Option<String>, String> {
    let output = git(dir)
        .args(["branch", "--show-current"])
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("could not read the Git branch: {}", stderr.trim()));
    }

    // Git prints nothing when HEAD is detached.
    let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok((!name.is_empty()).then_some(name))
}

/// The commit at HEAD.
#[derive(Debug, PartialEq)]
struct Commit {
    short_hash: String,
    subject: String,
}

/// The commit checked out in `dir`, or `None` if there are no commits yet.
fn current_commit(dir: &Path) -> Result<Option<Commit>, String> {
    let run = |args: &[&str]| {
        git(dir)
            .args(args)
            .output()
            .map_err(|error| format!("could not run git: {error}"))
    };
    let failure = |stderr: &[u8]| {
        let stderr = String::from_utf8_lossy(stderr);
        format!("could not read the Git commit: {}", stderr.trim())
    };

    // With `--quiet`, exit code 1 means HEAD doesn't name a commit yet.
    let head = run(&["rev-parse", "--verify", "--quiet", "HEAD"])?;
    if head.status.code() == Some(1) {
        return Ok(None);
    }
    if !head.status.success() {
        return Err(failure(&head.stderr));
    }

    let log = run(&[
        "log",
        "-1",
        // `log.showSignature` would otherwise add lines to the output.
        "--no-show-signature",
        "--format=%h%x00%s",
        "HEAD",
        "--",
    ])?;
    if !log.status.success() {
        return Err(failure(&log.stderr));
    }

    let text = String::from_utf8_lossy(&log.stdout);
    let (short_hash, subject) = text
        .trim_end_matches(['\r', '\n'])
        .split_once('\0')
        .ok_or("could not read the Git commit: unexpected output from git log")?;

    Ok(Some(Commit {
        short_hash: short_hash.to_string(),
        subject: subject.to_string(),
    }))
}

/// `text` as a Markdown inline code span, even if it contains backticks.
fn code_span(text: &str) -> String {
    if text.contains('`') {
        let fence = "`".repeat(text.matches('`').count() + 1);
        format!("{fence} {text} {fence}")
    } else {
        format!("`{text}`")
    }
}

/// The handoff for the repository containing `dir`.
fn handoff(dir: &Path) -> Result<String, String> {
    let branch = current_branch(dir)?;
    let commit = current_commit(dir)?;
    Ok(render(branch.as_deref(), commit.as_ref()))
}

/// The handoff to fill in when switching AI coding assistants.
fn render(branch: Option<&str>, commit: Option<&Commit>) -> String {
    let branch = match branch {
        Some(name) => format!("Branch: {}", code_span(name)),
        None => "Branch: none (detached HEAD)".to_string(),
    };

    let commit = match commit {
        Some(Commit {
            short_hash,
            subject,
        }) if subject.is_empty() => format!("Commit: {}", code_span(short_hash)),
        Some(Commit {
            short_hash,
            subject,
        }) => format!("Commit: {} {}", code_span(short_hash), code_span(subject)),
        None => "Commit: No commits yet".to_string(),
    };

    // The blank line keeps Markdown from joining the two into one line.
    format!(
        "\
# Handoff

## Goal

## Current state

{branch}

{commit}

## Next steps

## Notes
"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// A new, empty directory that is deleted when dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let name = format!("relay-test-{label}-{}-{nanos}", std::process::id());
            let path = std::env::temp_dir().join(name);
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // Best effort: a leftover temp directory shouldn't fail a test.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn run_git(dir: &Path, args: &[&str]) {
        let status = git(dir).args(args).status().unwrap();
        assert!(status.success(), "git {args:?} failed");
    }

    /// A newly initialized repository on `branch`, with no commits.
    fn empty_repo(label: &str, branch: &str) -> TempDir {
        let dir = TempDir::new(label);
        run_git(&dir.0, &["init", "--quiet", "--initial-branch", branch]);
        dir
    }

    fn commit(dir: &Path, subject: &str) {
        run_git(
            dir,
            &[
                // Don't depend on the machine's identity or signing setup.
                "-c",
                "user.name=relay test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                subject,
            ],
        );
    }

    /// A repository with one empty commit on `branch`.
    fn repo(label: &str, branch: &str) -> TempDir {
        let dir = empty_repo(label, branch);
        commit(&dir.0, "initial");
        dir
    }

    fn short_head(dir: &Path) -> String {
        let output = git(dir)
            .args(["rev-parse", "--short", "HEAD"])
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }

    /// The whole handoff with `state` under "Current state".
    fn expected(state: &str) -> String {
        format!(
            "# Handoff\n\n## Goal\n\n## Current state\n\n{state}\n\n## Next steps\n\n## Notes\n"
        )
    }

    #[test]
    fn hands_off_the_latest_commit() {
        let dir = repo("committed", "main");
        commit(&dir.0, "Add the second thing");
        let hash = short_head(&dir.0);

        assert_eq!(
            handoff(&dir.0),
            Ok(expected(&format!(
                "Branch: `main`\n\nCommit: `{hash}` `Add the second thing`"
            )))
        );
    }

    #[test]
    fn hands_off_the_checked_out_commit_when_detached() {
        let dir = repo("detached-handoff", "main");
        let hash = short_head(&dir.0);
        commit(&dir.0, "later");
        // Detach at the older commit, so the branch tip would be the wrong answer.
        run_git(&dir.0, &["checkout", "--quiet", "--detach", "HEAD~1"]);

        assert_eq!(
            handoff(&dir.0),
            Ok(expected(&format!(
                "Branch: none (detached HEAD)\n\nCommit: `{hash}` `initial`"
            )))
        );
    }

    #[test]
    fn hands_off_a_repository_with_no_commits() {
        let dir = empty_repo("unborn", "main");

        assert_eq!(
            handoff(&dir.0),
            Ok(expected("Branch: `main`\n\nCommit: No commits yet"))
        );
    }

    #[test]
    fn fails_when_head_points_to_a_missing_commit() {
        let dir = repo("missing", "main");
        fs::write(
            dir.0.join(".git/refs/heads/main"),
            "1111111111111111111111111111111111111111\n",
        )
        .unwrap();

        let error = handoff(&dir.0).unwrap_err();

        assert!(error.starts_with("could not read the Git commit:"));
    }

    // Regression test: a backtick in a branch name must not end the code span.
    #[test]
    fn escapes_backticks_in_branch_names() {
        let dir = empty_repo("backtick", "fix/`quoted`");

        assert_eq!(
            handoff(&dir.0),
            Ok(expected(
                "Branch: ``` fix/`quoted` ```\n\nCommit: No commits yet"
            ))
        );
    }

    #[test]
    fn keeps_markdown_in_commit_subjects_literal() {
        let dir = empty_repo("subject", "main");
        commit(&dir.0, "Escape `code` <!-- here");

        let text = handoff(&dir.0).unwrap();

        assert!(text.contains("``` Escape `code` <!-- here ```\n\n## Next steps"));
    }

    #[test]
    fn reports_the_current_branch() {
        let dir = repo("branch", "feature/handoff");

        assert_eq!(
            current_branch(&dir.0),
            Ok(Some("feature/handoff".to_string()))
        );
    }

    #[test]
    fn reports_detached_head_as_no_branch() {
        let dir = repo("detached", "main");
        run_git(&dir.0, &["checkout", "--quiet", "--detach"]);

        assert_eq!(current_branch(&dir.0), Ok(None));
    }

    // Assumes the system temp directory is not itself inside a Git repository.
    #[test]
    fn fails_outside_a_repository() {
        let dir = TempDir::new("no-repo");

        let error = current_branch(&dir.0).unwrap_err();

        assert!(error.starts_with("could not read the Git branch:"));
    }

    #[test]
    fn renders_the_branch_under_current_state() {
        assert_eq!(
            render(Some("main"), None),
            expected("Branch: `main`\n\nCommit: No commits yet")
        );
    }

    #[test]
    fn renders_detached_head_under_current_state() {
        assert!(
            render(None, None).contains("## Current state\n\nBranch: none (detached HEAD)\n\n")
        );
    }
}
