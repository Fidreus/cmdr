//! fish: one `complete` line for each thing there is.

use super::{Command, Fill, WORD};

pub(super) fn script(commands: &[Command]) -> String {
    let mut lines = String::new();
    for command in commands {
        lines.push_str(&format!(
            "complete -c cmdr -n __cmdr_first_word -a {} -d {}\n",
            command.name,
            quoted(&command.help)
        ));
    }
    for command in commands {
        let of_it = format!("complete -c cmdr -n '__cmdr_runs {}'", command.name);
        if command.takes_paths() {
            lines.push_str(&format!("{of_it} -F\n"));
        }
        let choices: Vec<&str> = command.choices().collect();
        if !choices.is_empty() {
            lines.push_str(&format!("{of_it} -a {}\n", quoted(&choices.join(" "))));
        }
        for flag in &command.flags {
            let value = match &flag.value {
                None => String::new(),
                Some(Fill::Path) => " -r -F".to_string(),
                Some(Fill::OneOf(values)) => format!(" -x -a {}", quoted(&values.join(" "))),
                Some(Fill::Nothing) => " -x".to_string(),
            };
            lines.push_str(&format!("{of_it} -l {}{value} -d {}\n", flag.name, quoted(&flag.help)));
        }
    }
    format!(
        r#"# fish completion for cmdr, from `cmdr {WORD} fish`.
function __cmdr_first_word
    set -l before (commandline -opc)
    test (count $before) -eq 1
end
# The first word alone decides, so a file named like a verb is a file.
function __cmdr_runs
    set -l before (commandline -opc)
    test (count $before) -gt 1; and test "$before[2]" = $argv[1]
end
function __cmdr_opens_a_path
    set -l before (commandline -opc)
    test (count $before) -eq 1; or not contains -- "$before[2]" {names}
end
complete -c cmdr -f
complete -c cmdr -n __cmdr_opens_a_path -F
{lines}"#,
        names = commands
            .iter()
            .map(|command| command.name)
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\\', r"\\").replace('\'', r"\'"))
}
