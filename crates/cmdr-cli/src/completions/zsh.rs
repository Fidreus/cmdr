//! zsh, through its own `_arguments`, which knows a flag's value both ways and what's there already.

use super::{Command, Fill, Flag, WORD};

pub(super) fn script(commands: &[Command]) -> String {
    let mut verbs = String::new();
    let mut cases = String::new();
    for command in commands {
        verbs.push_str(&format!(
            "      {}\n",
            quoted(&format!("{}:{}", command.name, command.help))
        ));
        cases.push_str(&format!("    {})\n      _arguments -S", command.name));
        for spec in command.flags.iter().map(flag_spec).chain(arg_specs(command)) {
            cases.push_str(&format!(" \\\n        {}", quoted(&spec)));
        }
        cases.push_str("\n      ;;\n");
    }
    format!(
        r#"#compdef cmdr
# zsh completion for cmdr, from `cmdr {WORD} zsh`.
_cmdr() {{
  local curcontext=$curcontext
  if ((CURRENT == 2)); then
    local -a verbs
    verbs=(
{verbs}    )
    _describe -t verbs 'verb' verbs
    _files
    return
  fi
  local verb=$words[2]
  shift words
  ((CURRENT--))
  case $verb in
{cases}    *)
      _files
      ;;
  esac
}}
# Read as a file in `$fpath`, this is the function's own body. Sourced, it says what the function is for.
if [[ $funcstack[1] == _cmdr ]]; then
  _cmdr "$@"
else
  compdef _cmdr cmdr
fi
"#
    )
}

/// `*--tags[Finder tags]:tags: `
fn flag_spec(flag: &Flag) -> String {
    let again = if flag.many { "*" } else { "" };
    let help: String = (flag.help.chars())
        .flat_map(|c| matches!(c, '[' | ']' | '\\').then_some('\\').into_iter().chain([c]))
        .collect();
    let value = flag
        .value
        .as_ref()
        .map(|fill| format!(":{}:{}", flag.name, action(fill)))
        .unwrap_or_default();
    let equals = if flag.value.is_some() { "=" } else { "" };
    format!("{again}--{}{equals}[{help}]{value}", flag.name)
}

/// A list takes any number of words, and what follows one is a path where the list is.
fn arg_specs(command: &Command) -> Vec<String> {
    if let Some(list) = command.args.iter().find(|arg| arg.many) {
        return vec![format!("*:{}:{}", list.name, action(&list.fill))];
    }
    (command.args.iter().enumerate())
        .map(|(at, arg)| format!("{}:{}:{}", at + 1, arg.name, action(&arg.fill)))
        .collect()
}

fn action(fill: &Fill) -> String {
    match fill {
        Fill::Path => "_files".to_string(),
        Fill::OneOf(values) => format!("({})", values.join(" ")),
        Fill::Nothing => " ".to_string(),
    }
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}
