//! Writes the list of verbs in `docs/cli-reference.md`, between two marks, from `verbs.json` and the help. What's
//! around it is written by hand.

use std::collections::BTreeMap;

use crate::command_line::own_flags;
use crate::help;
use crate::verbs::{Does, Field, Verb, Verbs};

const PAGE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/cli-reference.md");
const FROM: &str = "<!-- verbs: from crates/cmdr-cli/src/verbs.json, by the test in reference.rs beside it -->\n";
const TO: &str = "<!-- /verbs -->\n";

/// How wide the formatter keeps a line of Markdown.
const WIDTH: usize = 120;

/// A line for each verb that does something as it stands. `the_examples_are_good_command_lines` reads each.
const EXAMPLES: [(&str, &[&str]); 30] = [
    ("cancel", &["01a2ba38-f07d-712f-b3cc-9418dc0b34bd"]),
    ("compress", &["photos", "notes.txt", "~/Desktop/backup.zip"]),
    ("connect", &["my-nas"]),
    (
        "copy",
        &["a.txt", "b.txt", "~/out", "--on-conflict", "keepBoth", "--json"],
    ),
    ("create-file", &["~/notes/today.md"]),
    ("eject", &["usb-stick"]),
    ("extract", &["photos.zip", "~/Pictures/trip"]),
    ("importance", &["~/projects"]),
    (
        "job",
        &["01a2ba38-f07d-712f-b3cc-9418dc0b34bd", "--wait", "--timeout", "60"],
    ),
    ("job-items", &["01a2ba38-f07d-712f-b3cc-9418dc0b34bd", "--limit", "50"]),
    ("jobs", &["--kind", "copy", "--limit", "10"]),
    ("list", &["~/docs", "--sort-by", "size", "--limit", "20"]),
    ("mkdir", &["~/docs/new"]),
    ("move", &["draft.txt", "~/archive"]),
    ("ocr", &["scan.png", "receipt.jpg"]),
    ("pause", &["01a2ba38-f07d-712f-b3cc-9418dc0b34bd"]),
    ("pause-all", &[]),
    ("read", &["report.pdf", "--find-query", "total"]),
    ("rename", &["draft.txt", "final.txt"]),
    ("resume", &["01a2ba38-f07d-712f-b3cc-9418dc0b34bd"]),
    ("resume-all", &[]),
    ("search", &["*.pdf", "--scope", "~/docs", "--size-min", "1 MB"]),
    ("size", &["~/Downloads", "~/Movies"]),
    ("skip-locked", &["01a2ba38-f07d-712f-b3cc-9418dc0b34bd"]),
    ("skip-missing", &["01a2ba38-f07d-712f-b3cc-9418dc0b34bd"]),
    ("start-now", &["01a2ba38-f07d-712f-b3cc-9418dc0b34bd"]),
    ("tag", &["report.pdf", "--colors", "red", "--colors", "blue"]),
    ("trash", &["old.txt"]),
    ("untag", &["report.pdf"]),
    ("volumes", &[]),
];

fn section(verbs: &Verbs) -> String {
    let mut out = String::from("\n");
    for (title, does) in [
        ("Verbs that read", Does::Reads),
        ("Verbs that change something", Does::Changes),
    ] {
        out.push_str(&format!("## {title}\n\n"));
        let mut some: Vec<&Verb> = verbs.verbs.iter().filter(|verb| verb.does == does).collect();
        some.sort_by_key(|verb| &verb.name);
        for verb in some {
            out.push_str(&of(verbs, verb));
        }
    }
    out.push_str("## Refusals by exit code\n\n");
    let mut by_code: BTreeMap<u8, Vec<String>> = BTreeMap::new();
    for (token, code) in &verbs.exit_codes {
        by_code.entry(*code).or_default().push(format!("`{token}`"));
    }
    for (code, tokens) in by_code {
        out.push_str(&item(&format!("**{code}**: {}", tokens.join(", "))));
    }
    out.push('\n');
    out
}

fn of(verbs: &Verbs, verb: &Verb) -> String {
    let example = EXAMPLES.iter().find(|(name, _)| *name == verb.name);
    let example: String = (example.map(|(_, words)| *words).unwrap_or_default().iter())
        .map(|word| match word.contains([' ', '*']) {
            true => format!(" '{word}'"),
            false => format!(" {word}"),
        })
        .collect();
    let mut out = format!(
        "### `cmdr {}`\n\n{}\n```sh\n{}\ncmdr {}{example}\n```\n\n",
        verb.name,
        wrapped(&prose(&verb.brief), ""),
        // A comment, so the block can be pasted.
        format_args!("# {}", help::usage(verb)),
        verb.name,
    );
    for arg in &verb.args {
        out.push_str(&line(verbs, verb, arg, &format!("<{}>", arg.name)));
    }
    for flag in &verb.flags {
        out.push_str(&line(
            verbs,
            verb,
            flag,
            &format!("--{}{}", flag.name, help::takes(flag)),
        ));
    }
    let waits: Vec<String> = own_flags(verb)
        .filter(|name| matches!(*name, "no-wait" | "wait" | "timeout"))
        .map(|name| help::own_flag(name, verb))
        .map(|(typed, help)| item(&format!("`{typed}`: {}", prose(help))))
        .collect();
    out.push_str(&waits.concat());
    if !(verb.args.is_empty() && verb.flags.is_empty() && waits.is_empty()) {
        out.push('\n');
    }
    out.push_str(&wrapped(&prose(help::ending(verb)), ""));
    out.push('\n');
    out
}

/// An argument or a flag, with its name in `--params` where that isn't the same word.
fn line(verbs: &Verbs, verb: &Verb, field: &Field, typed: &str) -> String {
    let in_json: Vec<String> = std::iter::once(&field.field)
        .chain(&field.last_part_field)
        .map(|at| format!("`{}`", at.replace("/0/", "[0].").replace('/', ".")))
        .collect();
    let in_json = in_json.join(" and ");
    let in_json = match in_json == format!("`{}`", field.name) {
        true => String::new(),
        false => format!(" ({in_json})"),
    };
    let one_of = (field.values.as_ref().filter(|_| help::values_beside(field).is_none()))
        .map(|values| format!("One of {}.", values.join(", ")));
    let help = help::explained(verbs, verb, field).map(|help| prose(&help));
    let says: Vec<String> = help.into_iter().chain(one_of).collect();
    // `--tags <text>, as often as needed`: only the first part is typed.
    let (typed, again) = typed.split_at(typed.find(',').unwrap_or(typed.len()));
    let named = format!("`{typed}`{in_json}{again}");
    match says.is_empty() {
        true => item(&named),
        false => item(&format!("{named}: {}", says.join(" "))),
    }
}

/// `text` as Markdown that shows it as it is: a `*` is no emphasis, and `<name>` no tag.
fn prose(text: &str) -> String {
    let mut out = String::new();
    for (at, part) in text.split('`').enumerate() {
        if at % 2 == 1 {
            out.push_str(&format!("`{part}`"));
            continue;
        }
        for c in part.chars() {
            if matches!(c, '*' | '<') {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out
}

fn item(text: &str) -> String {
    wrapped(&format!("- {text}"), "  ")
}

/// `text` in lines of [`WIDTH`] at most, each after the first with `indent` in front, as the formatter wraps it: no
/// break inside a code span.
fn wrapped(text: &str, indent: &str) -> String {
    let mut out = String::new();
    let mut width = 0;
    let mut in_code = false;
    let mut word = String::new();
    let words = text.split(' ').filter_map(|piece| {
        if !word.is_empty() {
            word.push(' ');
        }
        word.push_str(piece);
        in_code ^= piece.matches('`').count() % 2 == 1;
        (!in_code).then(|| std::mem::take(&mut word))
    });
    for word in words {
        let length = word.chars().count();
        if width > 0 && width + 1 + length > WIDTH {
            out.push('\n');
            out.push_str(indent);
            width = indent.len();
        } else if width > 0 {
            out.push(' ');
            width += 1;
        }
        out.push_str(&word);
        width += length;
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;
    use crate::command_line::read;
    use crate::shell_path::Shell;

    /// Run it with `UPDATE_SNAPSHOT=1` after `verbs.json` or a verb's help changed, and commit the page.
    #[test]
    fn the_reference_page_is_up_to_date() {
        let verbs = Verbs::read().expect("the embedded file reads");
        let page = std::fs::read_to_string(PAGE).expect("the page").replace("\r\n", "\n");
        let (before, rest) = page.split_once(FROM).expect("the first mark");
        let (was, after) = rest.split_once(TO).expect("the second mark");
        let now = section(&verbs);
        if std::env::var_os("UPDATE_SNAPSHOT").is_some() {
            std::fs::write(PAGE, format!("{before}{FROM}{now}{TO}{after}")).expect("write");
            return;
        }
        let differs = now.lines().zip(was.lines()).find(|(now, was)| now != was);
        assert!(
            now == was,
            "docs/cli-reference.md is out of date. Run this test with UPDATE_SNAPSHOT=1 and read the diff. \
         First line that differs (now, in the file): {differs:?}"
        );
    }

    #[test]
    fn the_examples_are_good_command_lines() {
        let verbs = Verbs::read().expect("the embedded file reads");
        let mut named: Vec<&str> = verbs.verbs.iter().map(|verb| verb.name.as_str()).collect();
        named.sort_unstable();
        assert_eq!(
            EXAMPLES.map(|(name, _)| name).to_vec(),
            named,
            "one for each verb, by name"
        );
        for (name, words) in EXAMPLES {
            let words: Vec<OsString> = words.iter().map(|word| word.into()).collect();
            let line = read(
                verbs.find(name).expect("a verb"),
                &words,
                Shell::at("/work"),
                std::io::empty(),
            );
            assert!(line.is_ok(), "{name}: {line:?}");
        }
    }

    /// The page's own list of codes is by hand, and every one a refusal can end with has to be in it.
    #[test]
    fn the_page_explains_every_exit_code() {
        let verbs = Verbs::read().expect("the embedded file reads");
        let page = std::fs::read_to_string(PAGE).expect("the page");
        let by_hand = page.split_once(FROM.trim_end()).expect("the first mark").0;
        let ours = [0, 1, 2, 3, 6, 7, 9, 10, 11, 130];
        for code in ours.iter().chain(verbs.exit_codes.values()) {
            assert!(by_hand.contains(&format!("\n- **{code}**: ")), "{code}");
        }
    }
}
