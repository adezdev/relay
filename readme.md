# relay

relay prints a markdown handoff for the git repository you're in, for when you switch from one ai coding assistant to another. it fills in the project name, branch, current and recent commits, and uncommitted filenames. you supply the goal and next steps.

## requirements

- git on your `PATH`
- to build: a rust toolchain with cargo that supports the 2024 edition

the versions relay has been tested with are listed under [platform status](#platform-status). older ones haven't been tested.

## download

[releases](https://github.com/adezdev/relay/releases) have binaries for windows x86_64 and linux x86_64, with sha-256 checksums. unpack one and put `relay` somewhere on your `PATH`.

## install from source

```sh
git clone https://github.com/adezdev/relay.git
cd relay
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
| `1` | the handoff couldn't be created, saved, or printed: not a git repository, git missing or failing, the output file exists, standard output closed early, and so on |
| `2` | invalid command line |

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

**what git does:** relay runs your installed `git`. to work out what changed, git may read the contents of your files, and it may run helpers named in your git configuration, such as clean or process filters and filesystem monitors. relay doesn't include their contents or output in the report, though a helper can affect which files git lists, and git's error messages are passed on to you. those helpers run with your permissions and can do anything you can, including using the network.

**don't run relay in a repository whose git configuration you don't trust.** it is not a sandbox.

relay itself makes no network requests. it ignores `GIT_DIR`, `GIT_WORK_TREE`, and `GIT_INDEX_FILE`; other git settings still apply.

text from the repository is formatted as inline code, with control and text-reordering characters escaped. git's error messages are escaped the same way, except that line breaks are kept, tabs become spaces, and backslashes are left as they are. this does not stop an ai assistant from treating a filename or commit subject as an instruction.

## platform status

as of version 1.0.1:

| platform | toolchain | result |
| --- | --- | --- |
| windows 11 | rust 1.100.1, git 2.56.1 | all 59 tests pass |
| arch linux under wsl | rust 1.99.1, git 2.56.1 | all 57 tests for this platform pass |

those are local results. [github actions](https://github.com/adezdev/relay/actions) checks formatting, clippy, and tests on windows and linux. macos isn't tested.

## license

[mit](LICENSE)
