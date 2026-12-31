use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const HELP: &str = "\
Print a handoff for the Git repository in the current directory.

Usage: relay [OPTIONS]

Options:
  --goal <text>    Fill in the Goal section
  --next <text>    Add an item to Next steps (repeatable)
  --output <path>  Save the handoff to a new file instead of printing it
  --help           Print this help
  --version        Print the version
";

/// What the user wrote for the handoff, already made printable.
#[derive(Debug, Default, PartialEq)]
struct Notes {
    goal: Option<String>,
    next: Vec<String>,
}

/// What the command line asks for.
#[derive(Debug, PartialEq)]
enum Request {
    /// Print the handoff, or save it to `output` if that's given.
    Handoff {
        notes: Notes,
        output: Option<PathBuf>,
    },
    Help,
    Version,
}

/// Parses the arguments after the program name, from left to right. `--help`
/// and `--version` take effect as soon as they're reached.
fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Request, String> {
    let mut args = args.into_iter();
    let mut notes = Notes::default();
    let mut output = None;
    while let Some(arg) = args.next() {
        // A value that looks like an option means the real value was left out.
        let mut value = |option: &str| {
            let value = args
                .next()
                .filter(|value| !value.as_encoded_bytes().starts_with(b"--"))
                .ok_or_else(|| format!("{option} needs a value"))?;
            if value.to_string_lossy().trim().is_empty() {
                return Err(format!("{option} needs a value that isn't blank"));
            }
            Ok(value)
        };
        let text = |value: OsString| printable(value.as_encoded_bytes());

        match arg.to_str() {
            Some("--help") => return Ok(Request::Help),
            Some("--version") => return Ok(Request::Version),
            Some("--goal") => {
                if notes.goal.replace(text(value("--goal")?)).is_some() {
                    return Err("--goal can only be given once".to_string());
                }
            }
            Some("--next") => notes.next.push(text(value("--next")?)),
            Some("--output") => {
                // The path is used as given, so it isn't made printable here.
                if output.replace(PathBuf::from(value("--output")?)).is_some() {
                    return Err("--output can only be given once".to_string());
                }
            }
            _ => {
                let kind = if arg.as_encoded_bytes().starts_with(b"-") {
                    "unknown option"
                } else {
                    "unexpected argument"
                };
                let arg = printable(arg.as_encoded_bytes());
                return Err(format!("{kind}: {arg}"));
            }
        }
    }
    Ok(Request::Handoff { notes, output })
}

fn main() -> ExitCode {
    let request = match parse_args(std::env::args_os().skip(1)) {
        Ok(request) => request,
        Err(message) => {
            report(&format!("{message}\nRun `relay --help` for usage."));
            // The usual exit code for a command line that can't be understood.
            return ExitCode::from(2);
        }
    };

    let output = match request {
        Request::Help => Ok(HELP.to_string()),
        Request::Version => Ok(format!("relay {}\n", env!("CARGO_PKG_VERSION"))),
        Request::Handoff { notes, output } => {
            handoff(Path::new("."), &notes).and_then(|text| match output {
                // Nothing is printed once the handoff is in the file.
                Some(path) => save(&path, &text).map(|()| String::new()),
                None => Ok(text),
            })
        }
    };
    let written = output.and_then(|text| {
        // Unlike `print!`, this doesn't panic if stdout is closed.
        let mut stdout = io::stdout().lock();
        stdout
            .write_all(text.as_bytes())
            .and_then(|()| stdout.flush())
            .map_err(|error| format!("could not write to standard output: {error}"))
    });
    match written {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            report(&message);
            ExitCode::FAILURE
        }
    }
}

/// Prints an error to stderr. If that fails too there's nowhere left to say so,
/// and the exit code still reports the failure.
fn report(message: &str) {
    let _ = writeln!(io::stderr(), "relay: {message}");
}

/// Writes `text` to a new file at `path`, failing if anything is already there,
/// including a symlink that leads nowhere. Parent directories aren't created.
/// Windows devices are refused without being opened.
fn save(path: &Path, text: &str) -> Result<(), String> {
    if names_device(path) {
        return Err(format!(
            "{} names a Windows device, not a file, so nothing was written",
            shown(path)
        ));
    }
    // `create_new` checks and creates in one step, so nothing can slip between.
    let file = File::create_new(path).map_err(|error| {
        // Windows doesn't report a directory in the way as `AlreadyExists`. This
        // look only chooses the message: `create_new` has already refused.
        if error.kind() == io::ErrorKind::AlreadyExists || path.symlink_metadata().is_ok() {
            format!("{} already exists, so it was left unchanged", shown(path))
        } else {
            format!("could not create {}: {error}", shown(path))
        }
    })?;
    write_new(file, path, text.as_bytes())
}

/// Whether `path` leads to a Windows device, such as `NUL` or `\\.\COM1`,
/// judging by the path alone.
#[cfg(windows)]
fn names_device(path: &Path) -> bool {
    use std::path::{Component, Prefix};

    // Reserved names. Some versions of Windows also reserve them when an
    // extension follows, so `NUL.txt` is refused too.
    let reserved = path.file_name().is_some_and(|name| {
        let name = name.to_string_lossy();
        let stem = name.split(['.', ':']).next().unwrap_or_default();
        let stem = stem.trim_end_matches(' ').to_ascii_uppercase();
        let numbered = stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"));
        matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || numbered.is_some_and(|number| {
                let mut digits = number.chars();
                matches!(digits.next(), Some('0'..='9' | '¹' | '²' | '³'))
                    && digits.next().is_none()
            })
    });
    // The prefix of an NT path, which Windows would pass through untouched.
    if reserved || path.as_os_str().as_encoded_bytes().starts_with(br"\??\") {
        return true;
    }

    // Ask how Windows itself reads the path. This doesn't open anything.
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let Some(Component::Prefix(prefix)) = full.components().next() else {
        return false;
    };
    // A share with one of these names holds pipes or mailslots, not files.
    let special = |share: &std::ffi::OsStr| {
        share.eq_ignore_ascii_case("pipe") || share.eq_ignore_ascii_case("mailslot")
    };
    match prefix.kind() {
        Prefix::DeviceNS(_) => true,
        // `\\?\` also reaches ordinary volumes by their ID.
        Prefix::Verbatim(name) => !name.as_encoded_bytes().starts_with(b"Volume{"),
        Prefix::UNC(_, share) | Prefix::VerbatimUNC(_, share) => special(share),
        Prefix::Disk(_) | Prefix::VerbatimDisk(_) => false,
    }
}

/// Only Windows has device names to guard against: elsewhere `create_new`
/// already refuses a device, because it exists.
#[cfg(not(windows))]
fn names_device(_: &Path) -> bool {
    false
}

/// Fills the file just created at `path`. A failure leaves the file in place:
/// removing it by path could remove something that has since replaced it.
fn write_new(mut file: impl Write, path: &Path, contents: &[u8]) -> Result<(), String> {
    let Err(error) = file.write_all(contents).and_then(|()| file.flush()) else {
        return Ok(());
    };
    Err(format!(
        "could not write {}: {error}\nThe file may be incomplete. Inspect it before using or removing it.",
        shown(path)
    ))
}

/// `path` made printable for a message.
fn shown(path: &Path) -> String {
    // On Windows `\` separates directories, so it isn't doubled like one in a name.
    path.as_os_str()
        .as_encoded_bytes()
        .split(|&byte| cfg!(windows) && byte == b'\\')
        .map(printable)
        .collect::<Vec<_>>()
        .join("\\")
}

/// A `git` command that runs in `dir`.
///
/// `GIT_DIR`, `GIT_WORK_TREE`, and `GIT_INDEX_FILE` are removed so they can't
/// point Git at a different repository or index from those of `dir`.
fn git(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    command
}

/// The message for a `git` command that failed, with what it wrote to stderr.
///
/// Git can repeat repository text there, so it's made printable. Line breaks are
/// kept and tabs become spaces, so that Git's advice stays readable.
fn git_failure(context: &str, stderr: &[u8]) -> String {
    let lines = stderr
        .trim_ascii()
        .split(|&byte| byte == b'\n')
        .map(|line| {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            // Backslashes are left alone, since Git's messages can hold paths.
            line.split(|&byte| byte == b'\\')
                .map(|part| {
                    part.split(|&byte| byte == b'\t')
                        .map(printable)
                        .collect::<Vec<_>>()
                        .join("    ")
                })
                .collect::<Vec<_>>()
                .join("\\")
        })
        .collect::<Vec<_>>();
    format!("{context}: {}", lines.join("\n"))
}

/// The branch checked out in `dir`, already made printable, or `None` if HEAD
/// is detached.
fn current_branch(dir: &Path) -> Result<Option<String>, String> {
    let output = git(dir)
        .args(["branch", "--show-current"])
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;

    if !output.status.success() {
        return Err(git_failure("could not read the Git branch", &output.stderr));
    }

    // Git prints nothing when HEAD is detached.
    let name = output.stdout.trim_ascii();
    Ok((!name.is_empty()).then(|| printable(name)))
}

/// The name of the repository containing `dir`, already made printable.
///
/// This is the name of the root of the working tree. Without a working tree,
/// it's the name of the directory holding `.git`, or of a bare repository
/// without its `.git` suffix.
fn project_name(dir: &Path) -> Result<String, String> {
    let run = |args: &[&str]| {
        let output = git(dir)
            .arg("rev-parse")
            .args(args)
            .output()
            .map_err(|error| format!("could not run git: {error}"))?;
        if !output.status.success() {
            return Err(git_failure(
                "could not read the Git repository root",
                &output.stderr,
            ));
        }
        Ok(output.stdout)
    };

    let inside_work_tree = run(&["--is-inside-work-tree"])?.trim_ascii() == b"true";
    let output = if inside_work_tree {
        run(&["--show-toplevel"])?
    } else {
        run(&["--path-format=absolute", "--git-common-dir"])?
    };
    // Remove only Git's newline: a directory name can end in whitespace.
    let path = output.strip_suffix(b"\n").unwrap_or(&output);

    // Git separates directories with `/`, including on Windows.
    let mut parts = path.rsplit(|&byte| byte == b'/');
    let mut name = parts.next().unwrap_or_default();
    if !inside_work_tree {
        if name == b".git" {
            name = parts.next().unwrap_or_default();
        } else {
            name = name.strip_suffix(b".git").unwrap_or(name);
        }
    }

    // A filesystem root has no name of its own, so show its path.
    Ok(printable(if name.is_empty() { path } else { name }))
}

/// How many commits the handoff lists under "Recent commits".
const RECENT_COMMIT_LIMIT: usize = 5;

/// A commit's short hash and subject line.
#[derive(Debug, PartialEq)]
struct Commit {
    short_hash: String,
    subject: String,
}

/// The latest commits reachable from HEAD in `dir`, newest first, starting with
/// HEAD itself. Empty if there are no commits yet.
fn recent_commits(dir: &Path) -> Result<Vec<Commit>, String> {
    let run = |args: &[&str]| {
        git(dir)
            .args(args)
            .output()
            .map_err(|error| format!("could not run git: {error}"))
    };
    let failure = |stderr: &[u8]| git_failure("could not read the Git commit", stderr);

    // With `--quiet`, exit code 1 means HEAD doesn't name a commit yet.
    let head = run(&["rev-parse", "--verify", "--quiet", "HEAD"])?;
    if head.status.code() == Some(1) {
        return Ok(Vec::new());
    }
    if !head.status.success() {
        return Err(failure(&head.stderr));
    }

    let max_count = format!("--max-count={RECENT_COMMIT_LIMIT}");
    let log = run(&[
        "log",
        &max_count,
        // Never list a parent before its child, even if commit clocks disagree.
        "--date-order",
        // `log.showSignature` would otherwise add lines to the output.
        "--no-show-signature",
        "--format=%h%x00%s",
        "HEAD",
        "--",
    ])?;
    if !log.status.success() {
        return Err(failure(&log.stderr));
    }

    String::from_utf8_lossy(&log.stdout)
        .lines()
        .map(|line| {
            let (short_hash, subject) = line
                .split_once('\0')
                .ok_or("could not read the Git commit: unexpected output from git log")?;
            Ok(Commit {
                short_hash: short_hash.to_string(),
                subject: printable(subject.as_bytes()),
            })
        })
        .collect()
}

/// Filenames with uncommitted changes, relative to the repository root and
/// already made printable. A file can be both staged and unstaged.
#[derive(Debug, Default, PartialEq)]
struct WorkingTree {
    staged: Vec<String>,
    unstaged: Vec<String>,
    conflicted: Vec<String>,
    untracked: Vec<String>,
}

/// The uncommitted changes in `dir`, or `None` if it has no working tree, as in
/// a bare repository or inside `.git`.
fn working_tree(dir: &Path) -> Result<Option<WorkingTree>, String> {
    let run = |args: &[&str]| {
        let output = git(dir)
            .args(args)
            .output()
            .map_err(|error| format!("could not run git: {error}"))?;
        if !output.status.success() {
            return Err(git_failure(
                "could not read the Git working tree",
                &output.stderr,
            ));
        }
        Ok(output.stdout)
    };

    // `git status` fails without a working tree.
    if run(&["rev-parse", "--is-inside-work-tree"])?.trim_ascii() == b"false" {
        return Ok(None);
    }

    let status = run(&[
        // Don't let `status` rewrite the index to refresh it.
        "--no-optional-locks",
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
    ])?;
    parse_status(&status).map(Some)
}

/// Parses the output of `git status --porcelain=v1 -z`.
///
/// Each entry is `XY path`, ended by NUL, where `X` is the staged status and `Y`
/// the unstaged one. A rename or copy is followed by a second NUL-terminated
/// field holding the original path.
fn parse_status(output: &[u8]) -> Result<WorkingTree, String> {
    const UNEXPECTED: &str =
        "could not read the Git working tree: unexpected output from git status";

    let mut tree = WorkingTree::default();
    if output.is_empty() {
        return Ok(tree);
    }

    let mut fields = output
        .strip_suffix(b"\0")
        .ok_or(UNEXPECTED)?
        .split(|&b| b == 0);
    while let Some(entry) = fields.next() {
        let [x, y, b' ', path @ ..] = entry else {
            return Err(UNEXPECTED.to_string());
        };
        let (x, y) = (*x, *y);
        if path.is_empty() {
            return Err(UNEXPECTED.to_string());
        }
        let name = printable(path);

        // The original path must be consumed even though it isn't an entry.
        let renamed = |status| matches!(status, b'R' | b'C');
        let original = if renamed(x) || renamed(y) {
            Some(printable(fields.next().ok_or(UNEXPECTED)?))
        } else {
            None
        };
        let describe = |status| match &original {
            Some(original) if renamed(status) => {
                format!("{} -> {}", code_span(original), code_span(&name))
            }
            _ => code_span(&name),
        };

        match (x, y) {
            (b'?', b'?') => tree.untracked.push(describe(x)),
            // Unmerged: the columns describe the two sides of a merge.
            (b'U', _) | (_, b'U') | (b'A', b'A') | (b'D', b'D') => {
                tree.conflicted.push(describe(x));
            }
            _ => {
                if x != b' ' {
                    tree.staged.push(describe(x));
                }
                if y != b' ' {
                    tree.unstaged.push(describe(y));
                }
            }
        }
    }
    Ok(tree)
}

/// Text such as a filename, with control characters, text-reordering characters,
/// and bytes that aren't UTF-8 written as escapes. Backslashes are doubled so that an
/// escape can't be confused with the same characters in the original.
fn printable(path: &[u8]) -> String {
    let mut name = String::new();
    for chunk in path.utf8_chunks() {
        for character in chunk.valid().chars() {
            let hidden = character.is_control()
                || matches!(
                    character,
                    '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
                );
            if hidden || character == '\\' {
                name.extend(character.escape_default());
            } else {
                name.push(character);
            }
        }
        for byte in chunk.invalid() {
            name.push_str(&format!("\\x{byte:02x}"));
        }
    }
    name
}

/// `text` as a Markdown inline code span, even if it contains backticks.
fn code_span(text: &str) -> String {
    // Markdown drops one space from each end if both ends have one.
    let spaced = text.starts_with(' ') && text.ends_with(' ');
    if text.contains('`') || spaced {
        let fence = "`".repeat(text.matches('`').count() + 1);
        format!("{fence} {text} {fence}")
    } else {
        format!("`{text}`")
    }
}

/// The handoff for the repository containing `dir`.
fn handoff(dir: &Path, notes: &Notes) -> Result<String, String> {
    let branch = current_branch(dir)?;
    let project = project_name(dir)?;
    let commits = recent_commits(dir)?;
    let tree = working_tree(dir)?;
    Ok(render(
        &project,
        branch.as_deref(),
        &commits,
        tree.as_ref(),
        notes,
    ))
}

/// A commit as Markdown: its short hash, then its subject if it has one.
fn describe(commit: &Commit) -> String {
    let hash = code_span(&commit.short_hash);
    if commit.subject.is_empty() {
        hash
    } else {
        format!("{hash} {}", code_span(&commit.subject))
    }
}

/// The body of the "Working tree" subsection.
fn describe_tree(tree: Option<&WorkingTree>) -> String {
    let Some(tree) = tree else {
        return "No working tree".to_string();
    };

    let groups = [
        ("Staged", &tree.staged),
        ("Unstaged", &tree.unstaged),
        ("Conflicted", &tree.conflicted),
        ("Untracked", &tree.untracked),
    ];
    let listed = groups
        .iter()
        .filter(|(_, files)| !files.is_empty())
        .map(|(title, files)| format!("{title}:\n\n- {}", files.join("\n- ")))
        .collect::<Vec<_>>();

    if listed.is_empty() {
        "Working tree clean".to_string()
    } else {
        listed.join("\n\n")
    }
}

/// The handoff to fill in when switching AI coding assistants.
///
/// `commits` is newest first, starting with the commit at HEAD.
fn render(
    project: &str,
    branch: Option<&str>,
    commits: &[Commit],
    tree: Option<&WorkingTree>,
    notes: &Notes,
) -> String {
    let project = code_span(project);

    // Each filled section brings the blank line that precedes its text.
    let goal = match &notes.goal {
        Some(goal) => format!("\n{}\n", code_span(goal)),
        None => String::new(),
    };
    let next = if notes.next.is_empty() {
        String::new()
    } else {
        let items = notes
            .next
            .iter()
            .map(|step| format!("- {}\n", code_span(step)))
            .collect::<String>();
        format!("\n{items}")
    };

    let branch = match branch {
        Some(name) => format!("Branch: {}", code_span(name)),
        None => "Branch: none (detached HEAD)".to_string(),
    };

    let commit = match commits.first() {
        Some(head) => format!("Commit: {}", describe(head)),
        None => "Commit: No commits yet".to_string(),
    };

    let recent = if commits.is_empty() {
        "No recent commits".to_string()
    } else {
        commits
            .iter()
            .map(|commit| format!("- {}", describe(commit)))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let tree = describe_tree(tree);

    // The blank line keeps Markdown from joining the two into one line.
    format!(
        "\
# Handoff

## Goal
{goal}
## Current state

Project: {project}

{branch}

{commit}

### Recent commits

{recent}

### Working tree

{tree}

## Next steps
{next}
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
        // Don't depend on the machine's rename, line-ending, or ignore settings.
        for [key, value] in [
            ["status.renames", "true"],
            ["core.autocrlf", "false"],
            ["core.excludesFile", ".git/no-global-excludes"],
        ] {
            run_git(&dir.0, &["config", key, value]);
        }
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

    /// The whole handoff for the repository at `root`, with `state` under
    /// "Current state" and `recent` under "Recent commits".
    fn expected(root: &Path, state: &str, recent: &str) -> String {
        let project = root.file_name().unwrap().to_str().unwrap();
        format!(
            "# Handoff\n\n## Goal\n\n## Current state\n\nProject: `{project}`\n\n{state}\n\n\
             ### Recent commits\n\n{recent}\n\n\
             ### Working tree\n\nWorking tree clean\n\n## Next steps\n\n## Notes\n"
        )
    }

    fn subjects(dir: &Path) -> Vec<String> {
        let commits = recent_commits(dir).unwrap();
        commits.into_iter().map(|commit| commit.subject).collect()
    }

    #[test]
    fn hands_off_the_latest_commit() {
        let dir = repo("committed", "main");
        let first = short_head(&dir.0);
        commit(&dir.0, "Add the second thing");
        let hash = short_head(&dir.0);

        assert_eq!(
            handoff(&dir.0, &Notes::default()),
            Ok(expected(
                &dir.0,
                &format!("Branch: `main`\n\nCommit: `{hash}` `Add the second thing`"),
                &format!("- `{hash}` `Add the second thing`\n- `{first}` `initial`")
            ))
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
            handoff(&dir.0, &Notes::default()),
            Ok(expected(
                &dir.0,
                &format!("Branch: none (detached HEAD)\n\nCommit: `{hash}` `initial`"),
                &format!("- `{hash}` `initial`")
            ))
        );
    }

    #[test]
    fn hands_off_a_repository_with_no_commits() {
        let dir = empty_repo("unborn", "main");

        assert_eq!(
            handoff(&dir.0, &Notes::default()),
            Ok(expected(
                &dir.0,
                "Branch: `main`\n\nCommit: No commits yet",
                "No recent commits"
            ))
        );
    }

    #[test]
    fn lists_recent_commits_newest_first() {
        let dir = empty_repo("order", "main");
        for subject in ["first", "second", "third"] {
            commit(&dir.0, subject);
        }

        assert_eq!(subjects(&dir.0), ["third", "second", "first"]);
    }

    #[test]
    fn lists_at_most_five_commits() {
        let dir = empty_repo("limit", "main");
        for subject in ["1", "2", "3", "4", "5", "6"] {
            commit(&dir.0, subject);
        }

        assert_eq!(subjects(&dir.0), ["6", "5", "4", "3", "2"]);
    }

    #[test]
    fn has_no_recent_commits_in_a_new_repository() {
        let dir = empty_repo("empty-history", "main");

        assert_eq!(recent_commits(&dir.0), Ok(Vec::new()));
    }

    #[test]
    fn lists_only_the_history_of_a_detached_head() {
        let dir = repo("detached-history", "main");
        run_git(&dir.0, &["checkout", "--quiet", "--detach"]);
        commit(&dir.0, "on detached HEAD");
        let detached = short_head(&dir.0);
        run_git(&dir.0, &["checkout", "--quiet", "-b", "other", "main"]);
        commit(&dir.0, "on another branch");
        // Return to the detached commit, which no branch contains.
        run_git(&dir.0, &["checkout", "--quiet", &detached]);

        assert_eq!(subjects(&dir.0), ["on detached HEAD", "initial"]);
    }

    #[test]
    fn fails_when_head_points_to_a_missing_commit() {
        let dir = repo("missing", "main");
        fs::write(
            dir.0.join(".git/refs/heads/main"),
            "1111111111111111111111111111111111111111\n",
        )
        .unwrap();

        let error = handoff(&dir.0, &Notes::default()).unwrap_err();

        assert!(error.starts_with("could not read the Git commit:"));
    }

    // Regression test: a backtick in a branch name must not end the code span.
    #[test]
    fn escapes_backticks_in_branch_names() {
        let dir = empty_repo("backtick", "fix/`quoted`");

        assert_eq!(
            handoff(&dir.0, &Notes::default()),
            Ok(expected(
                &dir.0,
                "Branch: ``` fix/`quoted` ```\n\nCommit: No commits yet",
                "No recent commits"
            ))
        );
    }

    #[test]
    fn keeps_markdown_in_commit_subjects_literal() {
        let dir = empty_repo("subject", "main");
        commit(&dir.0, "Escape `code` <!-- here");

        let text = handoff(&dir.0, &Notes::default()).unwrap();

        // Both the current commit and the list item are wrapped.
        assert!(text.contains("``` Escape `code` <!-- here ```\n\n### Recent commits"));
        assert!(text.contains("``` Escape `code` <!-- here ```\n\n### Working tree"));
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
            render(
                "relay",
                Some("main"),
                &[],
                Some(&WorkingTree::default()),
                &Notes::default()
            ),
            expected(
                Path::new("relay"),
                "Branch: `main`\n\nCommit: No commits yet",
                "No recent commits"
            )
        );
    }

    #[test]
    fn renders_detached_head_under_current_state() {
        assert!(
            render("relay", None, &[], None, &Notes::default())
                .contains("Project: `relay`\n\nBranch: none (detached HEAD)\n\n")
        );
    }

    fn write(dir: &Path, name: &str, contents: &str) {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn commit_files(dir: &Path, names: &[&str]) {
        for name in names {
            write(dir, name, &format!("original contents of {name}\n"));
        }
        run_git(dir, &["add", "--all"]);
        commit(dir, "add files");
    }

    fn changes(dir: &Path) -> WorkingTree {
        working_tree(dir).unwrap().unwrap()
    }

    fn spans(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| code_span(name)).collect()
    }

    #[test]
    fn separates_staged_unstaged_and_untracked_files() {
        let dir = empty_repo("groups", "main");
        commit_files(&dir.0, &["both", "staged", "unstaged"]);
        write(&dir.0, "staged", "changed\n");
        write(&dir.0, "both", "changed\n");
        run_git(&dir.0, &["add", "staged", "both"]);
        write(&dir.0, "both", "changed again\n");
        write(&dir.0, "unstaged", "changed\n");
        write(&dir.0, "new dir/caf\u{e9} file", "new\n");

        assert_eq!(
            changes(&dir.0),
            WorkingTree {
                staged: spans(&["both", "staged"]),
                unstaged: spans(&["both", "unstaged"]),
                conflicted: Vec::new(),
                untracked: spans(&["new dir/caf\u{e9} file"]),
            }
        );
    }

    #[test]
    fn lists_renames_and_deletions() {
        let dir = empty_repo("renames", "main");
        commit_files(&dir.0, &["gone", "old name", "removed"]);
        run_git(&dir.0, &["mv", "old name", "new name"]);
        run_git(&dir.0, &["rm", "--quiet", "removed"]);
        fs::remove_file(dir.0.join("gone")).unwrap();
        // The entry after a rename shows that the original path was consumed.
        write(&dir.0, "untracked", "new\n");

        assert_eq!(
            changes(&dir.0),
            WorkingTree {
                staged: vec!["`old name` -> `new name`".into(), "`removed`".into()],
                unstaged: spans(&["gone"]),
                conflicted: Vec::new(),
                untracked: spans(&["untracked"]),
            }
        );
    }

    #[test]
    fn lists_a_rename_that_is_not_staged() {
        let dir = empty_repo("unstaged-rename", "main");
        commit_files(&dir.0, &["before"]);
        fs::rename(dir.0.join("before"), dir.0.join("after")).unwrap();
        run_git(&dir.0, &["add", "--intent-to-add", "after"]);

        let tree = changes(&dir.0);

        assert_eq!(tree.unstaged, ["`before` -> `after`"]);
        assert!(tree.staged.is_empty());
    }

    #[test]
    fn lists_conflicts_apart_from_other_changes() {
        let dir = empty_repo("conflict", "main");
        commit_files(&dir.0, &["edited", "deleted"]);
        run_git(&dir.0, &["checkout", "--quiet", "-b", "other"]);
        write(&dir.0, "edited", "theirs\n");
        write(&dir.0, "deleted", "theirs\n");
        write(&dir.0, "added", "theirs\n");
        run_git(&dir.0, &["add", "--all"]);
        commit(&dir.0, "theirs");
        run_git(&dir.0, &["checkout", "--quiet", "main"]);
        write(&dir.0, "edited", "ours\n");
        write(&dir.0, "added", "ours\n");
        run_git(&dir.0, &["rm", "--quiet", "deleted"]);
        run_git(&dir.0, &["add", "--all"]);
        commit(&dir.0, "ours");
        let merge = git(&dir.0)
            .args(["-c", "user.name=relay test"])
            .args(["-c", "user.email=test@example.invalid"])
            .args(["merge", "--quiet", "other"])
            .output()
            .unwrap();
        assert_eq!(merge.status.code(), Some(1), "expected a conflict");

        assert_eq!(
            changes(&dir.0),
            WorkingTree {
                conflicted: spans(&["added", "deleted", "edited"]),
                ..WorkingTree::default()
            }
        );
    }

    #[test]
    fn classifies_every_unmerged_status() {
        for status in ["DD", "AU", "UD", "UA", "DU", "AA", "UU"] {
            let tree = parse_status(format!("{status} file\0").as_bytes()).unwrap();

            let expected = WorkingTree {
                conflicted: spans(&["file"]),
                ..WorkingTree::default()
            };
            assert_eq!(tree, expected, "{status}");
        }
    }

    #[test]
    fn leaves_out_ignored_files() {
        let dir = empty_repo("ignored", "main");
        write(&dir.0, ".gitignore", "secret\n");
        write(&dir.0, "secret", "hidden\n");

        assert_eq!(changes(&dir.0).untracked, spans(&[".gitignore"]));
    }

    #[test]
    fn does_not_rewrite_the_index() {
        let dir = empty_repo("read-only", "main");
        commit_files(&dir.0, &["file"]);
        // A new modification time makes a plain `git status` refresh the index.
        fs::File::options()
            .write(true)
            .open(dir.0.join("file"))
            .unwrap()
            .set_modified(UNIX_EPOCH)
            .unwrap();
        let before = fs::read(dir.0.join(".git/index")).unwrap();

        handoff(&dir.0, &Notes::default()).unwrap();

        assert_eq!(fs::read(dir.0.join(".git/index")).unwrap(), before);
    }

    #[test]
    fn puts_the_working_tree_under_current_state_without_contents() {
        let dir = empty_repo("section", "main");
        write(&dir.0, "a`b", "do not copy this\n");

        let text = handoff(&dir.0, &Notes::default()).unwrap();

        assert!(text.contains(
            "No recent commits\n\n### Working tree\n\nUntracked:\n\n- `` a`b ``\n\n## Next steps"
        ));
        assert!(!text.contains("do not copy this"));
    }

    #[test]
    fn reports_no_working_tree_in_a_bare_repository() {
        let dir = TempDir::new("bare");
        run_git(&dir.0, &["init", "--quiet", "--bare"]);

        let text = handoff(&dir.0, &Notes::default()).unwrap();

        assert!(text.contains("### Working tree\n\nNo working tree\n\n"));
    }

    // Windows can't create most of these names, so this parses them directly.
    #[test]
    fn makes_control_characters_in_names_visible() {
        let tree = parse_status(b"?? a\x1b[31m\nb\t\x7f\xc2\x9b\xe2\x80\xae\xff\\n\0").unwrap();

        assert_eq!(
            tree.untracked,
            [r"`a\u{1b}[31m\nb\t\u{7f}\u{9b}\u{202e}\xff\\n`"]
        );
    }

    #[test]
    fn keeps_spaces_at_both_ends_of_a_name() {
        assert_eq!(code_span(" a "), "`  a  `");
    }

    #[test]
    fn rejects_malformed_status_output() {
        for output in [&b"M  file"[..], b"M\0", b"M  \0", b"R  new\0"] {
            assert!(parse_status(output).is_err(), "{output:?}");
        }
    }

    // Regression test: control characters in a subject must not reach the
    // terminal, and reordering characters must not disguise the text.
    #[test]
    fn makes_control_characters_in_commit_subjects_visible() {
        let dir = empty_repo("control-subject", "main");
        commit(&dir.0, "a\x1b[31m\rb\x07\t\u{9b}\u{202e}c\\n");
        let escaped = r"a\u{1b}[31m\rb\u{7}\t\u{9b}\u{202e}c\\n";

        assert_eq!(subjects(&dir.0), [escaped]);
        let text = handoff(&dir.0, &Notes::default()).unwrap();
        assert!(text.contains(&format!("`{escaped}`")));
        assert!(!text.contains(['\x1b', '\r', '\x07', '\t', '\u{9b}', '\u{202e}']));
    }

    #[test]
    fn makes_control_characters_in_git_diagnostics_visible() {
        let stderr = b"fatal: a\x1b[31m\rb\xc2\x9b\xe2\x80\xae\xff C:\\dir\r\n\tgit config\n";

        assert_eq!(
            git_failure("failed", stderr),
            "failed: fatal: a\\u{1b}[31m\\rb\\u{9b}\\u{202e}\\xff C:\\dir\n    git config"
        );
    }

    fn parse(args: &[&str]) -> Result<Request, String> {
        parse_args(args.iter().map(OsString::from))
    }

    fn handoff_request(notes: Notes, output: Option<&str>) -> Request {
        Request::Handoff {
            notes,
            output: output.map(PathBuf::from),
        }
    }

    fn notes(goal: Option<&str>, next: &[&str]) -> Notes {
        Notes {
            goal: goal.map(str::to_string),
            next: next.iter().map(|step| step.to_string()).collect(),
        }
    }

    #[test]
    fn parses_no_arguments_as_an_empty_handoff() {
        assert_eq!(parse(&[]), Ok(handoff_request(Notes::default(), None)));
    }

    #[test]
    fn parses_a_goal_and_next_steps_in_order() {
        assert_eq!(
            parse(&["--next", "one", "--goal", "ship it", "--next", "- two"]),
            Ok(handoff_request(
                notes(Some("ship it"), &["one", "- two"]),
                None
            ))
        );
    }

    #[test]
    fn parses_help_and_version() {
        assert_eq!(parse(&["--help"]), Ok(Request::Help));
        assert_eq!(parse(&["--version"]), Ok(Request::Version));
        assert_eq!(parse(&["--goal", "x", "--help"]), Ok(Request::Help));
    }

    #[test]
    fn rejects_missing_values() {
        for option in ["--goal", "--next"] {
            let missing = Err(format!("{option} needs a value"));
            assert_eq!(parse(&[option]), missing);
            assert_eq!(parse(&[option, "--next", "x"]), missing);
            assert_eq!(parse(&[option, "--help"]), missing);
        }
    }

    #[test]
    fn rejects_empty_and_blank_values() {
        for option in ["--goal", "--next"] {
            for value in ["", "   ", "\t\n"] {
                assert_eq!(
                    parse(&[option, value]),
                    Err(format!("{option} needs a value that isn't blank")),
                    "{value:?}"
                );
            }
        }
    }

    #[test]
    fn rejects_a_second_goal() {
        assert_eq!(
            parse(&["--goal", "a", "--goal", "b"]),
            Err("--goal can only be given once".to_string())
        );
    }

    #[test]
    fn rejects_unknown_options_and_stray_arguments() {
        for (arg, error) in [
            ("--nope", "unknown option: --nope"),
            ("-h", "unknown option: -h"),
            ("--goal=x", "unknown option: --goal=x"),
            ("stray", "unexpected argument: stray"),
            ("--a\x1b[2J", r"unknown option: --a\u{1b}[2J"),
        ] {
            assert_eq!(parse(&[arg]), Err(error.to_string()));
        }
    }

    #[test]
    fn parses_an_output_path_as_given() {
        let path = r"out dir\a `b`.md";

        assert_eq!(
            parse(&["--output", path, "--goal", "x"]),
            Ok(handoff_request(notes(Some("x"), &[]), Some(path)))
        );
    }

    #[test]
    fn rejects_bad_output_arguments() {
        let missing = Err("--output needs a value".to_string());
        assert_eq!(parse(&["--output"]), missing);
        assert_eq!(parse(&["--output", "--help"]), missing);
        for value in ["", "  "] {
            assert_eq!(
                parse(&["--output", value]),
                Err("--output needs a value that isn't blank".to_string())
            );
        }
        assert_eq!(
            parse(&["--output", "a", "--output", "b"]),
            Err("--output can only be given once".to_string())
        );
    }

    /// A writer that takes a few bytes and then fails, like a full disk.
    /// `meanwhile` runs just before the failure.
    struct FullDisk<F: FnMut()> {
        file: File,
        meanwhile: F,
    }

    impl<F: FnMut()> Write for FullDisk<F> {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            if self.file.metadata()?.len() > 0 {
                (self.meanwhile)();
                return Err(io::Error::other("disk full"));
            }
            self.file.write(&buffer[..buffer.len().min(4)])
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn keeps_the_incomplete_file_if_writing_it_fails() {
        let dir = TempDir::new("full-disk");
        let path = dir.0.join("handoff.md");
        let file = FullDisk {
            file: File::create_new(&path).unwrap(),
            meanwhile: || {},
        };

        let error = write_new(file, &path, b"# Handoff\n").unwrap_err();

        assert_eq!(
            error,
            format!(
                "could not write {}: disk full\nThe file may be incomplete. \
                 Inspect it before using or removing it.",
                shown(&path)
            )
        );
        assert_eq!(fs::read(&path).unwrap(), b"# Ha");
        // Trying again must not overwrite what was left.
        assert!(save(&path, "again").unwrap_err().contains("already exists"));
        assert_eq!(fs::read(&path).unwrap(), b"# Ha");
    }

    // Regression test: a failed write once removed whatever was at the path.
    #[test]
    fn leaves_a_replacement_alone_if_writing_fails() {
        let dir = TempDir::new("replaced");
        let path = dir.0.join("handoff.md");
        let file = FullDisk {
            file: File::create_new(&path).unwrap(),
            meanwhile: || {
                fs::rename(&path, dir.0.join("moved")).unwrap();
                fs::write(&path, "someone else's").unwrap();
            },
        };

        write_new(file, &path, b"# Handoff\n").unwrap_err();

        assert_eq!(fs::read(&path).unwrap(), b"someone else's");
    }

    // These only examine paths, so no device is ever opened.
    #[cfg(windows)]
    #[test]
    fn recognizes_windows_devices() {
        for path in [
            "NUL",
            "nul",
            "NUL.txt",
            "nul.tar.gz",
            "NUL .txt",
            "NUL.",
            "NUL ",
            "NUL:",
            "NUL::$DATA",
            r"dir\NUL",
            "dir/nul.md",
            r"C:\dir\CON",
            "C:AUX",
            "PRN",
            "CONIN$",
            "conout$",
            "COM0",
            "com1.md",
            "COM¹",
            "LPT9",
            r"\\.\NUL",
            "//./PhysicalDrive0",
            r"\\.\C:\dir\h.md",
            r"\\?\GLOBALROOT\Device\Null",
            r"\\?\PhysicalDrive0",
            r"\\?\pipe\relay",
            r"\\?\C:\dir\NUL",
            r"\??\C:\dir\h.md",
            r"\\server\pipe\relay",
            r"\\?\UNC\server\PIPE\relay",
            r"\\server\mailslot\relay",
        ] {
            assert!(names_device(Path::new(path)), "{path}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn accepts_ordinary_windows_paths() {
        for path in [
            "h.md",
            r"..\h.md",
            "dir/h.md",
            r"C:\dir\h.md",
            "C:h.md",
            "NULL",
            "nul_.txt",
            ".nul",
            "my.nul",
            "console.md",
            "COM10",
            "LPT.md",
            r"\\server\share\h.md",
            r"\\?\C:\dir\h.md",
            r"\\?\UNC\server\share\h.md",
            r"\\?\Volume{00000000-0000-0000-0000-000000000000}\h.md",
        ] {
            assert!(!names_device(Path::new(path)), "{path}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn has_no_device_names_outside_windows() {
        for path in ["NUL", "NUL.txt", r"\\.\NUL"] {
            assert!(!names_device(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn renders_user_text_literally() {
        let request = parse(&[
            "--goal",
            "# not a `heading`\n\n## Notes",
            "--next",
            "<!-- [link](x) \x1b[31m\u{202e}",
        ]);
        let Ok(Request::Handoff { notes, .. }) = request else {
            panic!("{request:?}");
        };

        let text = render("a`b", None, &[], None, &notes);

        assert!(text.contains("## Goal\n\n``` # not a `heading`\\n\\n## Notes ```\n\n## Current"));
        assert!(text.contains("Project: `` a`b ``\n\n"));
        assert!(
            text.ends_with(
                "## Next steps\n\n- `<!-- [link](x) \\u{1b}[31m\\u{202e}`\n\n## Notes\n"
            )
        );
    }

    /// A repository in a directory called `name`, inside a temp directory.
    fn named_repo(name: &str) -> (TempDir, PathBuf) {
        let parent = TempDir::new("named");
        let root = parent.0.join(name);
        fs::create_dir(&root).unwrap();
        run_git(&root, &["init", "--quiet"]);
        (parent, root)
    }

    #[test]
    fn names_the_project_after_the_root_from_a_nested_directory() {
        let (_parent, root) = named_repo("My `caf\u{e9}` app");
        let nested = root.join("src/deeply/nested");
        fs::create_dir_all(&nested).unwrap();

        assert_eq!(project_name(&root), Ok("My `caf\u{e9}` app".to_string()));
        assert_eq!(project_name(&nested), project_name(&root));
    }

    #[test]
    fn names_the_project_from_inside_the_git_directory() {
        let (_parent, root) = named_repo("inside");

        assert_eq!(
            project_name(&root.join(".git/refs")),
            Ok("inside".to_string())
        );
    }

    #[test]
    fn names_a_bare_repository_without_its_suffix() {
        let parent = TempDir::new("bare-name");
        run_git(&parent.0, &["init", "--quiet", "--bare", "tool.git"]);

        assert_eq!(
            project_name(&parent.0.join("tool.git")),
            Ok("tool".to_string())
        );
    }
}
