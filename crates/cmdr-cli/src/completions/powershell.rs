//! PowerShell, from 5.1 on, which Windows ships. Where this offers nothing, PowerShell completes a path.

use super::{Command, Fill, WORD};

pub(super) fn script(commands: &[Command]) -> String {
    let mut verbs = String::new();
    for command in commands {
        let choices: Vec<&str> = command.choices().collect();
        verbs.push_str(&format!(
            "        {} = @{{ Help = {}; Words = {}; Flags = [ordered]@{{",
            quoted(command.name),
            quoted(&command.help),
            list(&choices)
        ));
        for flag in &command.flags {
            // `$null`: it takes no value.
            let values = match &flag.value {
                None => "$null".to_string(),
                Some(Fill::OneOf(values)) => list(values),
                Some(Fill::Path | Fill::Nothing) => list(&[]),
            };
            verbs.push_str(&format!(
                "\n            {} = @{{ Help = {}; Values = {values} }}",
                quoted(&format!("--{}", flag.name)),
                quoted(&flag.help)
            ));
        }
        verbs.push_str(if command.flags.is_empty() {
            "} }\n"
        } else {
            "\n        } }\n"
        });
    }
    format!(
        r#"# PowerShell completion for cmdr, from `cmdr {WORD} powershell`.
Register-ArgumentCompleter -Native -CommandName cmdr -ScriptBlock {{
    param($word, $line, $cursor)
    $verbs = [ordered]@{{
{verbs}    }}
    $offer = {{
        param($text, $help)
        if ($text.StartsWith("$word", [StringComparison]::OrdinalIgnoreCase)) {{
            [System.Management.Automation.CompletionResult]::new($text, $text, 'ParameterValue', $help)
        }}
    }}
    $before = @($line.CommandElements | Where-Object {{ $_.Extent.EndOffset -lt $cursor }} | ForEach-Object {{ $_.Extent.Text }})
    if ($before.Count -le 1) {{
        foreach ($name in $verbs.Keys) {{ & $offer $name $verbs[$name].Help }}
        return
    }}
    $verb = $verbs[$before[1]]
    if ($null -eq $verb -or $before -ccontains '--') {{ return }}
    $flags = $verb.Flags
    if ("$word" -match '^(--[^=]+)=') {{
        $flag = $Matches[1]
        if ($flags.Contains($flag)) {{ foreach ($value in $flags[$flag].Values) {{ & $offer "$flag=$value" $value }} }}
    }} elseif ($flags.Contains($before[-1]) -and $null -ne $flags[$before[-1]].Values) {{
        foreach ($value in $flags[$before[-1]].Values) {{ & $offer $value $value }}
    }} elseif ("$word".StartsWith('-')) {{
        foreach ($flag in $flags.Keys) {{ & $offer $flag $flags[$flag].Help }}
    }} else {{
        foreach ($value in $verb.Words) {{ & $offer $value $value }}
    }}
}}
"#
    )
}

fn list(values: &[&str]) -> String {
    let values: Vec<String> = values.iter().map(|value| quoted(value)).collect();
    format!("@({})", values.join(", "))
}

/// PowerShell takes the curly quotes for straight ones, so all of them are doubled.
fn quoted(text: &str) -> String {
    let mut out = String::from("'");
    for c in text.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
            out.push(c);
        }
        out.push(c);
    }
    out.push('\'');
    out
}
