# relay

relay prints a markdown handoff for the git repository you're in, for when you switch from one ai coding assistant to another. it fills in the project name, branch, current and recent commits, and uncommitted filenames. you supply the goal and next steps.

## requirements

- git 2.31 or newer on your `PATH`
- to build: rust 1.85 or newer, with cargo (the minimum comes from the 2024 edition and hasn't been tested)

## install from source

from the root of a copy of this source:

```sh
cargo install --path . --locked
```

this puts `relay` in cargo's bin directory, usually `~/.cargo/bin`.

## usage

run it anywhere inside a repository.

```sh
# print the handoff
relay

# add a goal and next steps
relay --goal "show forecasts in the city's local time" \
      --next "handle daylight saving changes" \
      --next "add a test for utc+13"

# save it to a new file
relay --goal "fix the login redirect" --output ../handoff.md
```

the `\` line continuation is for sh. in powershell, use a backtick or put the command on one line.

the first example with a goal and next steps prints something like this:

```markdown
# Handoff

## Goal

`show forecasts in the city's local time`

## Current state

Project: `weather-cli`

Branch: `fix/timezones`

Commit: `9c54a45` `document the forecast command`

### Recent commits

- `9c54a45` `document the forecast command`
- `fc839d2` `add daily forecast command`

### Working tree

Unstaged:

- `src/forecast.rs`

Untracked:

- `src/timezone.rs`

## Next steps

- `handle daylight saving changes`
- `add a test for utc+13`

## Notes
```

the notes section is left empty for you to fill in. up to five recent commits are listed. changed files are grouped as staged, unstaged, conflicted, or untracked; ignored files are left out.

## options

| option | effect |
| --- | --- |
| `--goal <text>` | fill in the goal section. once only. |
| `--next <text>` | add an item to next steps. repeatable. |
| `--output <path>` | save the handoff to a new file instead of printing it. once only. |
| `--help` | print help. |
| `--version` | print the version. |

values can't be blank or start with `--`. write `--goal text`, not `--goal=text`. there are no short options.

## exit codes

| code | meaning |
| --- | --- |
| `0` | success |
| `1` | the handoff couldn't be created or saved: not a git repository, git missing or failing, the output file exists, and so on |
| `2` | invalid command line |
| `101` | writing to standard output failed, for example because the reading end of a pipe had closed. relay currently panics here. |

## saving without overwriting

`--output` only creates new files:

- an existing file, directory, or symlink (even a broken one) is left unchanged, and relay exits with `1`.
- parent directories aren't created.
- on windows, device names such as `NUL`, `NUL.txt`, or `\\.\COM1` are refused.
- if writing fails partway, the incomplete file is left for you to inspect. relay won't overwrite it on the next run.

there is no option to force an overwrite. shell redirection (`relay > handoff.md`) is handled by your shell, not relay, and usually does overwrite.

a handoff saved inside the repository will show up as an untracked file in later handoffs unless git ignores it.

## privacy and safety

**what's in the report:** the project directory's name, branch name, short commit hashes and subject lines, names of changed and untracked files, and whatever you pass to `--goal` and `--next`. any of these can reveal something sensitive, so read the handoff before sharing it.

**what's not in the report:** file contents, diffs, commit bodies, author names, and remote urls.

**what git does:** relay runs your installed `git`. to work out what changed, git may read the contents of your files, and it may run helpers named in your git configuration, such as clean or process filters and filesystem monitors. relay doesn't include their contents or output in the report, though a helper can affect which files git lists, and git's error messages are passed through to you. those helpers run with your permissions and can do anything you can, including using the network.

**don't run relay in a repository whose git configuration you don't trust.** it is not a sandbox.

relay itself makes no network requests. it ignores `GIT_DIR`, `GIT_WORK_TREE`, and `GIT_INDEX_FILE`; other git settings still apply.

text from the repository is formatted as inline code, with control and text-reordering characters escaped. this does not stop an ai assistant from treating a filename or commit subject as an instruction.

## platform status

as of version 0.1.0:

- **windows:** all 53 tests pass on windows 11.
- **linux:** all 52 tests for this platform pass locally under wsl (arch linux). testing on a native linux system is still pending, and the ci workflow for both platforms hasn't run yet.
- **macos:** not tested.
