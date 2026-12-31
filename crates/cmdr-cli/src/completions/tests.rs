use std::path::Path;
use std::process::{Command as Process, Stdio};

use serde_json::json;

use super::*;

/// A file with one of everything: a list of paths, fixed values, text that nobody can complete, and words that
/// a shell would read as its own.
fn small() -> Verbs {
    serde_json::from_value(json!({
        "about": "", "reserved": [], "exitCodes": {}, "words": {},
        "verbs": [
            {
                "name": "frob", "tool": "frob", "does": "changes", "waits": "forItsOwn",
                "brief": "Frob somebody's files, `$(all)` of them. It's quick.",
                "args": [{ "name": "paths", "field": "paths", "type": "string", "many": true, "required": true, "holds": "item" }],
                "flags": [
                    { "name": "how", "field": "how", "type": "string", "values": ["well", "badly"], "help": "How [well]: it's \"up\" to you." },
                    { "name": "within", "field": "within", "type": "string", "holds": "scope", "help": "Where\nto look." },
                    { "name": "tags", "field": "tags", "type": "string", "many": true, "help": "Which \\ of them." },
                    { "name": "exact", "field": "exact", "type": "boolean", "help": "true counts bytes." },
                ],
            },
            {
                "name": "job", "tool": "job", "does": "reads", "brief": "Say how a job\u{2019}s going.",
                "args": [{ "name": "id", "field": "id", "type": "string", "required": true }],
                "flags": [],
            },
        ],
    }))
    .expect("a file like the real one")
}

fn script(verbs: &Verbs, shell: &str) -> String {
    let (text, code) = answer(verbs, &[shell.into()]);
    assert_eq!(code, 0, "{text}");
    text
}

/// The part of `script` from the line that starts with `from`, up to the one that starts with `to`.
fn part<'s>(script: &'s str, from: &str, to: &str) -> &'s str {
    let start = script.find(from).unwrap_or_else(|| panic!("no `{from}` in {script}"));
    let end = script[start..]
        .find(to)
        .unwrap_or_else(|| panic!("no `{to}` in {script}"));
    script[start..start + end].trim_end()
}

#[test]
fn zsh_gets_the_verbs_and_what_each_takes() {
    let script = script(&small(), "zsh");
    assert!(script.starts_with("#compdef cmdr\n"));
    assert_eq!(
        part(&script, "    verbs=(", "    _describe"),
        r"    verbs=(
      'frob:Frob somebody'\''s files, `$(all)` of them'
      'job:Say how a job’s going'
      'completions:Print the script that completes cmdr in a shell'
      'mcp:Connect an AI agent to Cmdr over MCP'
    )"
    );
    assert_eq!(
        part(&script, "    frob)", "    completions)"),
        r#"    frob)
      _arguments -S \
        '--how=[How \[well\]: it'\''s "up" to you]:how:(well badly)' \
        '--within=[Where to look]:within:_files' \
        '*--tags=[Which \\ of them]:tags: ' \
        '--exact[Counts bytes]' \
        '--params=[Give everything this takes as one JSON object instead, with the names Cmdr'\''s tools use, or `-` to read it from stdin]:params: ' \
        '--no-wait[End once the job has begun, with 0]' \
        '--timeout=[Stay this long at most, counted from the job'\''s start, then end with 10]:timeout: ' \
        '--json[Print the answer as one line of JSON, a refusal too]' \
        '--jsonl[Print a line of JSON for each thing that happens]' \
        '--help[Show this help]' \
        '*:paths:_files'
      ;;
    job)
      _arguments -S \
        '--params=[Give everything this takes as one JSON object instead, with the names Cmdr'\''s tools use, or `-` to read it from stdin]:params: ' \
        '--json[Print the answer as one line of JSON, a refusal too]' \
        '--jsonl[Print a line of JSON for each thing that happens]' \
        '--help[Show this help]' \
        '1:id: '
      ;;"#
    );
}

#[test]
fn bash_gets_the_verbs_and_what_each_takes() {
    let script = script(&small(), "bash");
    assert!(script.contains("compgen -W 'frob job completions mcp' --"));
    assert_eq!(
        part(&script, "    'frob --how')", "  esac"),
        "    'frob --how') words='well badly' ;;
    'frob --within') paths=1 ;;
    'frob --tags' | 'frob --params' | 'frob --timeout') ;;
    'frob '*) flags='--how --within --tags --exact --params --no-wait --timeout --json --jsonl --help' paths=1 ;;
    'job --params') ;;
    'job '*) flags='--params --json --jsonl --help' ;;
    'completions '*) words='zsh bash fish powershell' ;;
    'mcp '*) ;;
    *) paths=1 ;;"
    );
}

#[test]
fn fish_gets_the_verbs_and_what_each_takes() {
    let script = script(&small(), "fish");
    assert_eq!(
        part(
            &script,
            "complete -c cmdr -f",
            "complete -c cmdr -n '__cmdr_runs frob' -l params"
        ),
        r#"complete -c cmdr -f
complete -c cmdr -n __cmdr_opens_a_path -F
complete -c cmdr -n __cmdr_first_word -a frob -d 'Frob somebody\'s files, `$(all)` of them'
complete -c cmdr -n __cmdr_first_word -a job -d 'Say how a job’s going'
complete -c cmdr -n __cmdr_first_word -a completions -d 'Print the script that completes cmdr in a shell'
complete -c cmdr -n __cmdr_first_word -a mcp -d 'Connect an AI agent to Cmdr over MCP'
complete -c cmdr -n '__cmdr_runs frob' -F
complete -c cmdr -n '__cmdr_runs frob' -l how -x -a 'well badly' -d 'How [well]: it\'s "up" to you'
complete -c cmdr -n '__cmdr_runs frob' -l within -r -F -d 'Where to look'
complete -c cmdr -n '__cmdr_runs frob' -l tags -x -d 'Which \\ of them'
complete -c cmdr -n '__cmdr_runs frob' -l exact -d 'Counts bytes'"#
    );
    assert!(script.ends_with("complete -c cmdr -n '__cmdr_runs completions' -a 'zsh bash fish powershell'"));
}

#[test]
fn powershell_gets_the_verbs_and_what_each_takes() {
    let script = script(&small(), "powershell");
    assert_eq!(
        part(&script, "        'frob' =", "            '--params'"),
        r#"        'frob' = @{ Help = 'Frob somebody''s files, `$(all)` of them'; Words = @(); Flags = [ordered]@{
            '--how' = @{ Help = 'How [well]: it''s "up" to you'; Values = @('well', 'badly') }
            '--within' = @{ Help = 'Where to look'; Values = @() }
            '--tags' = @{ Help = 'Which \ of them'; Values = @() }
            '--exact' = @{ Help = 'Counts bytes'; Values = $null }"#
    );
    assert!(script.contains("        'job' = @{ Help = 'Say how a job\u{2019}\u{2019}s going'; Words = @()"));
    assert_eq!(
        part(&script, "        'completions' =", "    $offer"),
        "        'completions' = @{ Help = 'Print the script that completes cmdr in a shell'; Words = @('zsh', 'bash', 'fish', 'powershell'); Flags = [ordered]@{} }
        'mcp' = @{ Help = 'Connect an AI agent to Cmdr over MCP'; Words = @(); Flags = [ordered]@{} }
    }"
    );
}

/// The scripts put these where a shell reads code, and only the help is quoted.
#[test]
fn every_word_is_plain_and_every_help_says_something_in_a_line() {
    let verbs = Verbs::read().expect("the embedded file reads");
    let plain =
        |word: &str| !word.is_empty() && (word.bytes()).all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    for command in commands(&verbs) {
        assert!(plain(command.name) && command.choices().all(plain), "{}", command.name);
        for (name, help) in std::iter::once((command.name, &command.help))
            .chain(command.flags.iter().map(|flag| (flag.name, &flag.help)))
        {
            assert!(plain(name), "{name}");
            assert!(!help.is_empty() && !help.contains(char::is_control), "{name}: {help:?}");
        }
        for flag in &command.flags {
            if let Some(Fill::OneOf(values)) = &flag.value {
                assert!(values.iter().all(|value| plain(value)), "{} {values:?}", flag.name);
            }
        }
        assert!(command.args.iter().all(|arg| plain(arg.name)), "{}", command.name);
    }
}

#[test]
fn a_shell_nobody_knows_is_a_wrong_command_line() {
    for words in [&["tcsh"][..], &[], &["zsh", "bash"], &[""]] {
        let words: Vec<OsString> = words.iter().map(|word| word.into()).collect();
        let (says, code) = answer(&small(), &words);
        assert_eq!(code, 2, "{words:?}");
        assert!(says.contains("zsh, bash, fish, or powershell"), "{says}");
    }
    let (help, code) = answer(&small(), &["zsh".into(), "--help".into()]);
    assert_eq!(code, 0);
    assert!(
        help.starts_with("Usage: cmdr completions <zsh|bash|fish|powershell>\n"),
        "{help}"
    );
}

/// What `shell` prints for `code` after it loaded the real script, or `None` where there's no such shell.
fn loaded(shell: &str, args: &[&str], folder: &Path, code: &str) -> Option<String> {
    let verbs = Verbs::read().expect("the embedded file reads");
    let kind = if shell == "pwsh" { "powershell" } else { shell };
    let file = folder.join("completions.ps1");
    std::fs::write(&file, script(&verbs, kind)).expect("write");
    let ran = Process::new(shell)
        .args(args)
        .arg(code)
        .env("SCRIPT", &file)
        .env("HOME", folder)
        .current_dir(folder)
        .stdin(Stdio::null())
        .output();
    let output = match ran {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        ran => ran.expect("the shell runs"),
    };
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success() && err.is_empty(), "{shell}: {err}");
    Some(String::from_utf8(output.stdout).expect("UTF-8").replace("\r\n", "\n"))
}

/// A folder with something to complete in it.
fn folder() -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(folder.path().join("my folder")).expect("mkdir");
    folder
}

/// Each line is a command as someone types it, and what bash may put for its last word.
#[cfg(unix)]
#[test]
fn bash_completes_with_it() {
    let code = r#"
        source "$SCRIPT"
        ask() {
          COMP_WORDS=("$@") COMP_CWORD=$(($# - 1))
          _cmdr
          echo "${COMPREPLY[*]}"
        }
        ask cmdr cop
        ask cmdr copy --on
        ask cmdr copy a --on-conflict ''
        ask cmdr copy a --on-conflict =
        ask cmdr copy a --on-conflict = k
        ask cmdr copy a --volume-id ''
        ask cmdr copy m
        ask cmdr copy -- --on
        ask cmdr copyx --on
        ask cmdr completions f
        complete -p cmdr
    "#;
    let folder = folder();
    let Some(said) = loaded("bash", &["--norc", "-c"], folder.path(), code) else {
        return;
    };
    assert_eq!(
        said.lines().collect::<Vec<_>>(),
        [
            "copy",
            "--on-conflict",
            "skip keepBoth",
            "skip keepBoth",
            "keepBoth",
            "",
            "",
            "",
            "",
            "fish",
            "complete -o default -F _cmdr cmdr",
        ]
    );
}

/// zsh completes only at a prompt, so its own functions stand in here and say what they're asked.
#[cfg(unix)]
#[test]
fn zsh_loads_it_and_asks_its_own_functions_for_each_word() {
    let code = r#"
        compdef() { print -r -- "compdef $*" }
        _describe() { print -r -- "verbs: ${#${(P)@[-1]}}" }
        _files() { print -r -- "files" }
        _arguments() { print -rl -- "$words[1] $CURRENT" "${@[(r)--on-conflict*]}" "$@[-1]" }
        source "$SCRIPT"
        words=(cmdr co) CURRENT=2; _cmdr
        words=(cmdr copy --on) CURRENT=3; _cmdr
        words=(cmdr ./copy a) CURRENT=3; _cmdr
    "#;
    let folder = folder();
    let Some(said) = loaded("zsh", &["-f", "-c"], folder.path(), code) else {
        return;
    };
    let verbs = Verbs::read().expect("the embedded file reads").verbs.len() + 2;
    let on_conflict = "--on-conflict=[What a name already taken in the destination gets]:on-conflict:(skip keepBoth)";
    assert_eq!(
        said.lines().collect::<Vec<_>>(),
        [
            "compdef _cmdr cmdr",
            &format!("verbs: {verbs}"),
            "files",
            "copy 2",
            on_conflict,
            "*:paths:_files",
            "files",
        ]
    );
}

#[cfg(unix)]
#[test]
fn fish_completes_with_it() {
    let code = r#"
        source $SCRIPT
        for line in 'cmdr cop' 'cmdr copy --on' 'cmdr copy a --on-conflict ' 'cmdr copy --on-conflict=k' \
                'cmdr copy my' 'cmdr my' 'cmdr ./copy my' 'cmdr job my' 'cmdr list copy --on-c' 'cmdr completions f'
            echo "$line:" (complete -C $line | string split -f 1 \t)
        end
    "#;
    let folder = folder();
    let Some(said) = loaded("fish", &["--no-config", "-c"], folder.path(), code) else {
        return;
    };
    assert_eq!(
        said.lines().collect::<Vec<_>>(),
        [
            "cmdr cop: copy",
            "cmdr copy --on: --on-conflict",
            "cmdr copy a --on-conflict : keepBoth skip",
            "cmdr copy --on-conflict=k: --on-conflict=keepBoth",
            "cmdr copy my: my folder/",
            "cmdr my: my folder/",
            "cmdr ./copy my: my folder/",
            "cmdr job my:",
            "cmdr list copy --on-c:",
            "cmdr completions f: fish",
        ]
    );
}

#[test]
fn powershell_completes_with_it() {
    let code = r#"
        $ErrorActionPreference = 'Stop'
        [Console]::OutputEncoding = [Text.Encoding]::UTF8
        Get-Content -Raw -Encoding UTF8 $env:SCRIPT | Invoke-Expression
        foreach ($line in 'cmdr cop', 'cmdr copy --on', 'cmdr copy a --on-conflict ', 'cmdr copy --on-conflict=k',
                'cmdr copy my', 'cmdr ./copy my', 'cmdr list copy --on-c', 'cmdr completions f') {
            $found = (TabExpansion2 $line $line.Length).CompletionMatches | ForEach-Object { $_.ListItemText }
            "${line}: $found"
        }
    "#;
    let folder = folder();
    let args = ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"];
    let Some(said) = loaded("pwsh", &args, folder.path(), code) else {
        return;
    };
    assert_eq!(
        said.lines().collect::<Vec<_>>(),
        [
            "cmdr cop: copy",
            "cmdr copy --on: --on-conflict",
            "cmdr copy a --on-conflict : skip keepBoth",
            "cmdr copy --on-conflict=k: --on-conflict=keepBoth",
            "cmdr copy my: my folder",
            "cmdr ./copy my: my folder",
            "cmdr list copy --on-c: ",
            "cmdr completions f: fish",
        ]
    );
}
