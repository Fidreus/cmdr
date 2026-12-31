//! bash, from 3.2 on, which macOS ships: no `mapfile`, and `compopt` only where there is one.

use super::{Command, Fill, WORD};

/// Every word it offers is one of ours with nothing to quote (`every_word_is_plain`), so `compgen -W` takes them
/// in a line.
pub(super) fn script(commands: &[Command]) -> String {
    let names: Vec<&str> = commands.iter().map(|command| command.name).collect();
    let mut cases = String::new();
    for command in commands {
        cases.push_str(&cases_of(command));
    }
    format!(
        r#"# bash completion for cmdr, from `cmdr {WORD} bash`.
_cmdr() {{
  local IFS=$' \t\n' i flags='' words='' paths=''
  local cur=${{COMP_WORDS[COMP_CWORD]}} before=${{COMP_WORDS[COMP_CWORD - 1]}}
  COMPREPLY=()
  # Where nothing here fits, bash completes a path: a name in the folder, or a word after `--`.
  if ((COMP_CWORD == 1)); then
    COMPREPLY=($(compgen -W '{names}' -- "$cur"))
    return
  fi
  for ((i = 2; i < COMP_CWORD; i++)); do
    [[ ${{COMP_WORDS[i]}} == -- ]] && return
  done
  # `--flag=value` is three words here.
  if [[ $cur == '=' ]]; then
    cur=''
  elif [[ $before == '=' ]]; then
    before=${{COMP_WORDS[COMP_CWORD - 2]}}
  fi
  case "${{COMP_WORDS[1]}} $before" in
{cases}    *) paths=1 ;;
  esac
  [[ $cur == -* && -n $flags ]] && words=$flags
  COMPREPLY=($(compgen -W "$words" -- "$cur"))
  [[ -n $paths ]] || compopt +o default 2>/dev/null
}}
complete -o default -F _cmdr cmdr
"#,
        names = names.join(" "),
    )
}

/// What each word of `command`'s can be, by the word before it. The first case that fits counts.
fn cases_of(command: &Command) -> String {
    let name = command.name;
    let after = |test: fn(&Fill) -> bool| -> Vec<String> {
        (command.flags.iter())
            .filter(|flag| flag.value.as_ref().is_some_and(test))
            .map(|flag| format!("'{name} --{}'", flag.name))
            .collect()
    };
    let mut out = String::new();
    for flag in &command.flags {
        if let Some(Fill::OneOf(values)) = &flag.value {
            out.push_str(&format!(
                "    '{name} --{}') words='{}' ;;\n",
                flag.name,
                values.join(" ")
            ));
        }
    }
    for (flags, does) in [
        (after(|fill| matches!(fill, Fill::Path)), "paths=1 "),
        (after(|fill| matches!(fill, Fill::Nothing)), ""),
    ] {
        if !flags.is_empty() {
            out.push_str(&format!("    {}) {does};;\n", flags.join(" | ")));
        }
    }
    let mut does = String::new();
    if !command.flags.is_empty() {
        let flags: Vec<String> = command.flags.iter().map(|flag| format!("--{}", flag.name)).collect();
        does.push_str(&format!("flags='{}' ", flags.join(" ")));
    }
    let choices: Vec<&str> = command.choices().collect();
    if !choices.is_empty() {
        does.push_str(&format!("words='{}' ", choices.join(" ")));
    }
    if command.takes_paths() {
        does.push_str("paths=1 ");
    }
    out.push_str(&format!("    '{name} '*) {does};;\n"));
    out
}
