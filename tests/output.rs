//! Output and error messages, tested by running the program.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

/// A temp directory holding a repository in `repo`, deleted when dropped.
struct Fixture {
    root: PathBuf,
    repo: PathBuf,
}

impl Fixture {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let name = format!("relay-output-{label}-{}-{nanos}", std::process::id());
        let root = std::env::temp_dir().join(name);
        let repo = root.join("repo");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&repo).unwrap();
        let fixture = Self { root, repo };
        let status = isolated("git", &fixture.repo)
            .args(["init", "--quiet", "--initial-branch", "main"])
            .status()
            .unwrap();
        assert!(status.success());
        fixture
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Best effort: a leftover temp directory shouldn't fail a test.
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// `program` run in `dir`, unaffected by any repository named in the environment.
fn isolated(program: &str, dir: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    command
}

fn relay(dir: &Path, args: &[&str]) -> Output {
    isolated(env!("CARGO_BIN_EXE_relay"), dir)
        .args(args)
        .output()
        .unwrap()
}

/// Asserts that relay failed with `code`, printed nothing to stdout, and
/// returns what it printed to stderr.
fn failure(output: Output, code: i32) -> String {
    assert_eq!(output.status.code(), Some(code));
    assert_eq!(output.stdout, b"");
    String::from_utf8(output.stderr).unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn saves_exactly_what_would_be_printed() {
    let fixture = Fixture::new("same");
    fs::write(fixture.repo.join("caf\u{e9}"), "new\n").unwrap();
    let notes = ["--goal", "ship \u{2713}", "--next", "review"];

    let printed = relay(&fixture.repo, &notes);
    assert!(printed.status.success());
    // A relative path, inside the repository that's being described.
    let saved = relay(&fixture.repo, &[&notes[..], &["--output", "h.md"]].concat());

    assert!(saved.status.success());
    assert_eq!(saved.stdout, b"");
    assert_eq!(saved.stderr, b"");
    assert!(fs::metadata(fixture.repo.join("h.md")).unwrap().is_file());
    assert_eq!(fs::read(fixture.repo.join("h.md")).unwrap(), printed.stdout);
    assert!(
        String::from_utf8(printed.stdout)
            .unwrap()
            .contains("ship \u{2713}")
    );
}

#[test]
fn leaves_an_existing_file_or_directory_alone() {
    let fixture = Fixture::new("existing");
    fs::write(fixture.repo.join("h.md"), "keep me").unwrap();
    fs::create_dir(fixture.repo.join("folder")).unwrap();

    let error = failure(relay(&fixture.repo, &["--output", "h.md"]), 1);
    assert_eq!(
        error,
        "relay: h.md already exists, so it was left unchanged\n"
    );
    assert_eq!(fs::read(fixture.repo.join("h.md")).unwrap(), b"keep me");

    let error = failure(relay(&fixture.repo, &["--output", "folder"]), 1);
    assert!(error.starts_with("relay: "), "{error}");
    assert!(names(&fixture.repo.join("folder")).is_empty());
}

// Regression test: Windows reports a directory as "access denied" or "path not
// found", which relay once passed on.
#[test]
fn says_that_an_output_directory_already_exists() {
    let fixture = Fixture::new("directory");
    let src = fixture.repo.join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("keep"), "keep me").unwrap();

    for path in ["src", "src/", "."] {
        let error = failure(relay(&fixture.repo, &["--output", path]), 1);
        assert_eq!(
            error,
            format!("relay: {path} already exists, so it was left unchanged\n")
        );
    }
    assert_eq!(names(&fixture.repo), [".git", "src"]);
    assert_eq!(names(&src), ["keep"]);
    assert_eq!(fs::read(src.join("keep")).unwrap(), b"keep me");
}

// A junction is a link to Rust, not a directory, even though it leads to one.
// Unlike a symlink, any account can make one.
#[cfg(windows)]
#[test]
fn says_that_an_output_junction_already_exists() {
    let fixture = Fixture::new("junction");
    let target = fixture.root.join("target");
    fs::create_dir(&target).unwrap();
    let status = isolated("cmd", &fixture.repo)
        .args(["/c", "mklink", "/J", "junction", r"..\target"])
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());

    // The second time round, the junction leads nowhere.
    for _ in 0..2 {
        let error = failure(relay(&fixture.repo, &["--output", "junction"]), 1);
        assert_eq!(
            error,
            "relay: junction already exists, so it was left unchanged\n"
        );
        let link = fixture.repo.join("junction");
        assert!(fs::symlink_metadata(link).unwrap().is_symlink());
        if target.exists() {
            assert!(names(&target).is_empty());
            fs::remove_dir(&target).unwrap();
        }
    }
    assert!(!target.exists());
}

/// Makes a symlink to a file, or returns `false` if this account may not.
fn symlink(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    let result = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let result = std::os::windows::fs::symlink_file(target, link);
    match result {
        Ok(()) => true,
        // Windows needs Developer Mode or an administrator (error 1314).
        Err(error) if cfg!(windows) && error.raw_os_error() == Some(1314) => {
            eprintln!("skipped: this account can't create symlinks");
            false
        }
        Err(error) => panic!("could not create a symlink: {error}"),
    }
}

#[test]
fn does_not_write_through_a_symlink() {
    let fixture = Fixture::new("symlink");
    let target = fixture.root.join("target");
    let missing = fixture.root.join("missing");
    fs::write(&target, "keep me").unwrap();
    if !symlink(&target, &fixture.repo.join("live"))
        || !symlink(&missing, &fixture.repo.join("dangling"))
    {
        return;
    }

    for link in ["live", "dangling"] {
        let error = failure(relay(&fixture.repo, &["--output", link]), 1);
        assert!(error.contains("already exists"), "{error}");
        let metadata = fs::symlink_metadata(fixture.repo.join(link)).unwrap();
        assert!(metadata.is_symlink());
    }
    assert_eq!(fs::read(&target).unwrap(), b"keep me");
    assert!(!missing.exists());
}

// Only destinations that are harmless to open, in case the check ever fails.
#[cfg(windows)]
#[test]
fn refuses_windows_devices() {
    let fixture = Fixture::new("devices");

    for path in ["NUL", "NUL.txt", r"\\.\relay-test-no-such-device"] {
        let error = failure(relay(&fixture.repo, &["--output", path]), 1);
        assert_eq!(
            error,
            format!("relay: {path} names a Windows device, not a file, so nothing was written\n")
        );
    }
    assert_eq!(names(&fixture.repo), [".git"]);
}

#[cfg(unix)]
#[test]
fn treats_windows_device_names_as_ordinary_files_on_unix() {
    let fixture = Fixture::new("unix-names");

    let output = relay(&fixture.repo, &["--output", "NUL.txt"]);

    assert!(output.status.success());
    assert!(
        fs::metadata(fixture.repo.join("NUL.txt"))
            .unwrap()
            .is_file()
    );
}

#[test]
fn does_not_create_missing_parent_directories() {
    let fixture = Fixture::new("parents");

    let error = failure(relay(&fixture.repo, &["--output", "no/such/h.md"]), 1);

    assert!(
        error.starts_with("relay: could not create no/such/h.md: "),
        "{error}"
    );
    assert_eq!(names(&fixture.repo), [".git"]);
}

#[test]
fn creates_no_file_outside_a_repository() {
    let fixture = Fixture::new("no-repo");

    // `root` holds the repository but isn't inside one.
    let error = failure(relay(&fixture.root, &["--output", "h.md"]), 1);

    assert!(error.contains("could not read the Git branch"), "{error}");
    assert_eq!(names(&fixture.root), ["repo"]);
}

#[test]
fn creates_no_file_for_invalid_arguments() {
    let fixture = Fixture::new("arguments");

    for args in [
        &["--output"][..],
        &["--output", ""],
        &["--output", "a", "--output", "b"],
        &["--output", "a", "--nope"],
        &["--output=a"],
    ] {
        let error = failure(relay(&fixture.repo, args), 2);
        assert!(error.contains("Run `relay --help` for usage."), "{error}");
    }
    assert_eq!(names(&fixture.repo), [".git"]);
}

#[test]
fn help_describes_output_and_writes_nothing() {
    let fixture = Fixture::new("help");

    let help = relay(&fixture.repo, &["--output", "h.md", "--help"]);

    assert!(help.status.success());
    let text = String::from_utf8(help.stdout).unwrap();
    assert!(text.contains("  --output <path>  Save the handoff to a new file"));
    assert_eq!(names(&fixture.repo), [".git"]);
}

#[test]
fn exits_cleanly_if_stdout_cannot_be_written() {
    let fixture = Fixture::new("closed-stdout");

    for args in [&[][..], &["--help"], &["--version"]] {
        // With the reading end already closed, every write fails.
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let output = isolated(env!("CARGO_BIN_EXE_relay"), &fixture.repo)
            .args(args)
            .stdout(writer)
            .output()
            .unwrap();

        let error = failure(output, 1);
        assert!(
            error.starts_with("relay: could not write to standard output: "),
            "{error}"
        );
        assert!(!error.contains("panicked"), "{error}");
    }
}

// Git allows these in branch names, though not ASCII control characters.
#[test]
fn escapes_control_characters_in_branch_names() {
    let fixture = Fixture::new("branch-controls");
    let status = isolated("git", &fixture.repo)
        .args(["symbolic-ref", "HEAD", "refs/heads/a\u{9b}\u{202e}b"])
        .status()
        .unwrap();
    assert!(status.success());

    let output = relay(&fixture.repo, &[]);

    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains(r"Branch: `a\u{9b}\u{202e}b`"), "{text}");
    assert!(!text.contains(['\u{9b}', '\u{202e}']));
}

// Git repeats a bad setting in its error message, without removing these.
#[test]
fn escapes_control_characters_in_git_errors() {
    let fixture = Fixture::new("error-controls");
    let config = fixture.repo.join(".git/config");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str("[core]\n\tfilemode = \"\u{9b}\u{202e}\"\n");
    fs::write(&config, text).unwrap();

    let error = failure(relay(&fixture.repo, &[]), 1);

    assert!(error.contains(r"\u{9b}\u{202e}"), "{error}");
    assert!(!error.contains(['\u{9b}', '\u{202e}']), "{error}");
}
