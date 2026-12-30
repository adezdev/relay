use std::path::Path;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    match current_branch(Path::new(".")) {
        Ok(branch) => {
            print!("{}", render(branch.as_deref()));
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

/// The handoff to fill in when switching AI coding assistants.
fn render(branch: Option<&str>) -> String {
    let state = match branch {
        Some(name) => {
            if name.contains('`') {
                let fence = "`".repeat(name.matches('`').count() + 1);
                format!("Branch: {fence} {name} {fence}")
            } else {
                format!("Branch: `{name}`")
            }
        }
        None => "Branch: none (detached HEAD)".to_string(),
    };

    format!(
        "\
# Handoff

## Goal

## Current state

{state}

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

    /// A repository with one empty commit on `branch`.
    fn repo(label: &str, branch: &str) -> TempDir {
        let dir = TempDir::new(label);
        run_git(&dir.0, &["init", "--quiet", "--initial-branch", branch]);
        run_git(
            &dir.0,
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
                "initial",
            ],
        );
        dir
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
            render(Some("main")),
            "# Handoff\n\n## Goal\n\n## Current state\n\nBranch: `main`\n\n## Next steps\n\n## Notes\n"
        );
    }

    #[test]
    fn renders_detached_head_under_current_state() {
        assert!(
            render(None).contains("## Current state\n\nBranch: none (detached HEAD)\n\n## Next")
        );
    }
}
