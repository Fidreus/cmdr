//! `cmdr completions <shell>`: the script a shell loads to complete `cmdr`, from `verbs.json`. It's text with
//! everything in it, so completing a word asks neither `cmdr` nor Cmdr.
//!
//! A path is the shell's own to complete, which knows best how to quote one. An id (a job's, a volume's) is
//! completed by nothing, since only Cmdr knows them.

mod bash;
mod fish;
mod powershell;
mod zsh;

use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;

use crate::command_line::own_flags;
use crate::help;
use crate::plain::shown;
use crate::verbs::{Field, Kind, Verb, Verbs};

/// Its own word, which isn't in `verbs.json`: no tool is behind it.
pub(crate) const WORD: &str = "completions";

/// A shell's name, the script for it, and how someone loads that.
struct Shell {
    name: &'static str,
    script: fn(&[Command]) -> String,
    to_load: &'static str,
}

const SHELLS: [Shell; 4] = [
    Shell {
        name: "zsh",
        script: zsh::script,
        to_load: "Add this to ~/.zshrc, after `compinit`: source <(cmdr completions zsh)",
    },
    Shell {
        name: "bash",
        script: bash::script,
        // Not `source <(…)`: the bash that macOS ships (3.2) reads nothing from it.
        to_load: "Add this to ~/.bashrc, or on a Mac to ~/.bash_profile: eval \"$(cmdr completions bash)\"",
    },
    Shell {
        name: "fish",
        script: fish::script,
        to_load: "Add this to ~/.config/fish/config.fish: cmdr completions fish | source",
    },
    Shell {
        name: "powershell",
        script: powershell::script,
        to_load: "Add this to $PROFILE: cmdr completions powershell | Out-String | Invoke-Expression",
    },
];

/// `cmdr completions <words>`.
pub(crate) fn run(verbs: &Verbs, words: &[OsString]) -> ExitCode {
    let (text, code) = answer(verbs, words);
    let written = match code {
        0 => writeln!(std::io::stdout(), "{text}"),
        _ => writeln!(std::io::stderr(), "cmdr: {text}"),
    };
    match written {
        Ok(()) => ExitCode::from(code),
        Err(_) => ExitCode::FAILURE,
    }
}

/// What to say, and the exit code: 0 on stdout, 2 on stderr.
fn answer(verbs: &Verbs, words: &[OsString]) -> (String, u8) {
    if words.iter().any(|word| word == "--help" || word == "-h") {
        return (usage(), 0);
    }
    let asked = match words {
        [name] => SHELLS.iter().find(|shell| *name == *shell.name),
        _ => None,
    };
    match (asked, words) {
        (Some(shell), _) => ((shell.script)(&commands(verbs)).trim_end().to_string(), 0),
        (None, [name]) => (
            format!("there are no completions for `{}`, only for {}.", shown(name), names()),
            2,
        ),
        (None, _) => (format!("`cmdr {WORD}` takes one shell: {}.", names()), 2),
    }
}

fn names() -> String {
    let [first @ .., last] = SHELLS.map(|shell| shell.name);
    format!("{}, or {last}", first.join(", "))
}

pub(crate) fn usage() -> String {
    let shells = SHELLS.map(|shell| shell.name).join("|");
    let mut out = format!(
        "Usage: cmdr {WORD} <{shells}>\n\nPrint the script that completes cmdr's verbs, options, and paths in a shell.\n"
    );
    for shell in &SHELLS {
        out.push_str(&format!("\n{}\n  {}", shell.name, shell.to_load));
    }
    out
}

/// A first word, and what can follow it.
struct Command<'v> {
    name: &'v str,
    help: String,
    args: Vec<Arg<'v>>,
    flags: Vec<Flag<'v>>,
}

/// A word by position.
struct Arg<'v> {
    name: &'v str,
    fill: Fill<'v>,
    many: bool,
}

struct Flag<'v> {
    name: &'v str,
    help: String,
    /// `None`: it takes no value.
    value: Option<Fill<'v>>,
    /// It can be there more than once.
    many: bool,
}

/// What a shell can offer for a word.
enum Fill<'v> {
    Path,
    OneOf(Vec<&'v str>),
    /// Only whoever types it knows.
    Nothing,
}

fn commands(verbs: &Verbs) -> Vec<Command<'_>> {
    let own = [
        Command {
            name: WORD,
            help: "Print the script that completes cmdr in a shell".to_string(),
            args: vec![Arg {
                name: "shell",
                fill: Fill::OneOf(SHELLS.iter().map(|shell| shell.name).collect()),
                many: false,
            }],
            flags: vec![],
        },
        Command {
            name: "mcp",
            help: "Connect an AI agent to Cmdr over MCP".to_string(),
            args: vec![],
            flags: vec![],
        },
    ];
    (verbs.verbs.iter().map(|verb| command(verbs, verb)))
        .chain(own)
        .collect()
}

fn command<'v>(verbs: &'v Verbs, verb: &'v Verb) -> Command<'v> {
    let of_the_tool = verb.flags.iter().map(|flag| Flag {
        name: &flag.name,
        help: help::in_a_line(verbs, verb, flag),
        // A bare one means true, and few would type the value.
        value: (flag.kind != Kind::Boolean).then(|| fill(flag)),
        many: flag.many,
    });
    let own = own_flags(verb).map(|name| {
        let (typed, help) = help::own_flag(name, verb);
        Flag {
            name,
            help: help::first_sentence(help),
            value: typed.contains('<').then_some(Fill::Nothing),
            many: false,
        }
    });
    Command {
        name: &verb.name,
        help: help::first_sentence(&verb.brief),
        args: (verb.args.iter())
            .map(|arg| Arg {
                name: &arg.name,
                fill: fill(arg),
                many: arg.many,
            })
            .collect(),
        flags: of_the_tool.chain(own).collect(),
    }
}

fn fill(field: &Field) -> Fill<'_> {
    match (&field.values, field.holds) {
        (Some(values), _) => Fill::OneOf(values.iter().map(String::as_str).collect()),
        // A scope is a list, and its first folder completes like any path.
        (None, Some(_)) => Fill::Path,
        (None, None) => Fill::Nothing,
    }
}

impl Command<'_> {
    /// The words it takes by position, where those are fixed.
    fn choices(&self) -> impl Iterator<Item = &str> {
        (self.args.iter())
            .filter_map(|arg| match &arg.fill {
                Fill::OneOf(values) => Some(values.iter().copied()),
                _ => None,
            })
            .flatten()
    }

    /// Whether any word by position is a path.
    fn takes_paths(&self) -> bool {
        self.args.iter().any(|arg| matches!(arg.fill, Fill::Path))
    }
}

#[cfg(test)]
mod tests;
