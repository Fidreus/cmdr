//! The words after a verb, checked against `verbs.json` and turned into the params of its MCP tool.
//!
//! ❗ All of it happens before Cmdr hears anything, so a mistyped flag, a missing path, or an empty
//! `"$variable"` never starts part of what was meant.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::plain::shown;
use crate::platform::{self, Start};
use crate::shell_path::{Shell, names_a_folder_by_its_dots};
use crate::verbs::{Field, Holds, Kind, Verb, Waits};
use crate::voice::Format;

/// What `--params` is refused with when it holds no JSON object. `cmdr`'s own, like the ones for a Cmdr it can't
/// reach.
const PARAMS_NOT_JSON: &str = "paramsNotJson";

/// The fields that say which volume a path is on.
const VOLUMES: [&str; 2] = ["volumeId", "destinationVolumeId"];

/// `--params -` reads stdin.
const FROM_STDIN: &str = "-";

/// A command line that makes no sense: a sentence about why, and a token where a script may want to branch.
#[derive(Debug, PartialEq)]
pub(crate) struct Wrong {
    pub(crate) refusal: Option<&'static str>,
    pub(crate) says: String,
}

impl From<String> for Wrong {
    fn from(says: String) -> Self {
        Self { refusal: None, says }
    }
}

/// How the words ask for the answer, readable even when the rest of them makes no sense.
pub(crate) fn format(words: &[OsString]) -> Format {
    let asks_for = |flag: &str| words.iter().take_while(|word| *word != "--").any(|word| word == flag);
    match (asks_for("--jsonl"), asks_for("--json")) {
        (true, _) => Format::JsonLines,
        (false, true) => Format::Json,
        (false, false) => Format::Plain,
    }
}

/// A command line that makes sense.
#[derive(Debug, PartialEq)]
pub(crate) struct Line {
    /// The params for the verb's tool.
    pub(crate) params: Value,
    pub(crate) wait: Wait,
}

/// How long the command stays with a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    /// Not at all: `--no-wait`, and `job` without `--wait`.
    No,
    /// Until it's over, or for this long at most.
    UntilOver(Option<Duration>),
}

/// Whether the words ask for help, which wins over whatever else is wrong with them.
pub(crate) fn asks_for_help(words: &[OsString]) -> bool {
    words
        .iter()
        .take_while(|word| *word != "--")
        .any(|word| word == "--help" || word == "-h")
}

/// What `words` ask of `verb`, or what's wrong with them. `stdin` is read for `--params -` alone, and last, so a
/// line that's wrong anyway waits for nothing.
pub(crate) fn read(verb: &Verb, words: &[OsString], shell: Shell, stdin: impl Read) -> Result<Line, Wrong> {
    let SortedOut {
        by_position,
        flags,
        own,
    } = sort_out(verb, words)?;
    let wait = own.wait(verb)?;
    if format(words) == Format::JsonLines && own.json {
        return Err("`--json` and `--jsonl` are two ways to print the answer. Pick one."
            .to_string()
            .into());
    }
    if let Some(given) = own.params {
        if let Some(beside) =
            (by_position.first().map(shown)).or_else(|| flags.first().map(|(flag, _)| format!("--{}", flag.name)))
        {
            return Err(format!(
                "`--params` holds everything `cmdr {}` takes, so `{beside}` can't stand beside it. Put it in the JSON, or leave out `--params`.",
                verb.name
            )
            .into());
        }
        let params = whole_params(verb, given, shell, stdin)?;
        return Ok(Line { params, wait });
    }
    let names_a_volume = flags.iter().any(|(field, _)| VOLUMES.contains(&field.field.as_str()));
    let mut call = Call {
        verb,
        shell: shell.beside_a_volume(names_a_volume),
        params: Value::Object(Map::new()),
    };
    for (at, value) in &verb.sets {
        put(&mut call.params, at, value.clone());
    }

    let mut rest = by_position.as_slice();
    let args = verb.args.as_slice();
    let list = args.iter().position(|arg| arg.many);
    for (at, arg) in args.iter().enumerate() {
        // A list takes every word that the arguments after it leave.
        let after = args.len() - at - 1;
        let takes = match list == Some(at) {
            true => rest.len().saturating_sub(after),
            false => 1.min(rest.len()),
        };
        // `cmdr copy a.txt`: the one word there is could be either end, so nothing gets it.
        if takes == 0 && arg.required {
            return Err(format!(
                "`cmdr {}` needs {}.",
                verb.name,
                listed(
                    args.iter()
                        .filter(|arg| arg.required)
                        .map(|arg| format!("<{}>", arg.name))
                )
            )
            .into());
        }
        let (mine, others) = rest.split_at(takes);
        rest = others;
        call.fill(arg, mine)?;
    }
    if let Some(extra) = rest.first() {
        return Err(format!(
            "`cmdr {}` doesn't know what to do with `{}`. If it's part of a name with spaces, put the name in quotes.",
            verb.name,
            shown(extra)
        )
        .into());
    }
    for field in &verb.flags {
        let given: Vec<&OsStr> = flags
            .iter()
            .filter(|(flag, _)| std::ptr::eq(*flag, field))
            .map(|(_, value)| *value)
            .collect();
        if given.len() > 1 && !field.many {
            return Err(format!("`--{}` is there twice, and it takes one value.", field.name).into());
        }
        if !given.is_empty() {
            call.fill(field, &given)?;
        }
    }
    Ok(Line {
        params: call.params,
        wait,
    })
}

/// The params `--params` gives, as they are: a path in them is Cmdr's to read, which refuses a relative one. What
/// makes this verb itself is added, and has to be there. ❗ Nothing gets by this way that the verb's own words
/// couldn't say ([`InJson`]).
fn whole_params(verb: &Verb, given: &OsStr, shell: Shell, mut stdin: impl Read) -> Result<Value, Wrong> {
    let not_json = |why: String| Wrong {
        refusal: Some(PARAMS_NOT_JSON),
        says: format!("`--params` takes one JSON object, and {why}."),
    };
    let mut bytes = Vec::new();
    let text = match given == FROM_STDIN {
        true => {
            (stdin.read_to_end(&mut bytes)).map_err(|err| not_json(format!("stdin couldn't be read: {err}")))?;
            bytes.as_slice()
        }
        false => given.as_encoded_bytes(),
    };
    let mut params: Value = serde_json::from_slice(text).map_err(|err| not_json(format!("this isn't one: {err}")))?;
    if !params.is_object() {
        return Err(not_json("this is something else".to_string()));
    }
    // `cmdr pause` pauses, whatever the JSON says: how long the command stays hangs on it.
    for (at, value) in &verb.sets {
        let there = params.pointer(&format!("/{at}"));
        if there.is_some_and(|there| there != value) {
            return Err(format!(
                "`cmdr {}` sets `{at}` to `{}` itself. Leave it out of `--params`.",
                verb.name,
                value.as_str().unwrap_or_default()
            )
            .into());
        }
        put(&mut params, at, value.clone());
    }
    let names_a_volume = VOLUMES.iter().any(|field| !params[field].is_null());
    InJson {
        verb,
        shell: shell.beside_a_volume(names_a_volume),
    }
    .check(&params, "")?;
    // `cmdr job --wait` asks about the job by its id before Cmdr sees any of this.
    let is_there = |arg: &Field, field: &str| match params.pointer(&format!("/{field}")) {
        None | Some(Value::Null) => false,
        Some(value) if arg.kind == Kind::String && !arg.many => value.as_str().is_some_and(|text| !text.is_empty()),
        Some(_) => true,
    };
    let needed = (verb.args.iter().filter(|arg| arg.required))
        .flat_map(|arg| {
            std::iter::once(&arg.field)
                .chain(&arg.last_part_field)
                .map(move |field| (arg, field))
        })
        .find(|(arg, field)| !is_there(arg, field))
        .map(|(_, field)| field);
    match needed {
        Some(field) => Err(format!("`cmdr {}` needs `{field}` in `--params`.", verb.name).into()),
        None => Ok(params),
    }
}

/// What's in `--params`, held to what the verb takes in words.
struct InJson<'v> {
    verb: &'v Verb,
    shell: Shell,
}

impl InJson<'_> {
    /// Goes through `value`, which sits at `at` (`renames/0`, and `""` for all of it). A type that doesn't fit is
    /// Cmdr's to refuse.
    fn check(&self, value: &Value, at: &str) -> Result<(), String> {
        match value {
            Value::Object(fields) => (fields.iter()).try_for_each(|(name, value)| self.check_field(name, value, at)),
            // `verbs.json` has the first row for all of them.
            Value::Array(rows) => rows.iter().try_for_each(|row| self.check(row, &format!("{at}/0"))),
            _ => Ok(()),
        }
    }

    fn check_field(&self, name: &str, value: &Value, at: &str) -> Result<(), String> {
        let unknown = || {
            Err(format!(
                "`cmdr {}` takes no `{}` in `--params`.",
                self.verb.name,
                shown(name)
            ))
        };
        // `renames/0/path` is this side's way to write a place, and no name.
        if name.contains('/') {
            return unknown();
        }
        let at = match at.is_empty() {
            true => name.to_string(),
            false => format!("{at}/{name}"),
        };
        let verb = self.verb;
        let field = (verb.args.iter().chain(&verb.flags))
            .find(|field| field.field == at || field.last_part_field.as_ref() == Some(&at));
        let above = || {
            let inside = format!("{at}/");
            (verb.args.iter().chain(&verb.flags)).any(|field| field.field.starts_with(&inside))
        };
        match field {
            Some(field) => self.check_items(field, value),
            None if verb.sets.contains_key(&at) => Ok(()),
            None if above() => self.check(value, &at),
            // One that the tool has for a sibling of this verb counts too: `cmdr untag` takes no `colors`, and Cmdr
            // would clear every tag without a word about them.
            None => unknown(),
        }
    }

    fn check_items(&self, field: &Field, value: &Value) -> Result<(), String> {
        if field.holds != Some(Holds::Item) {
            return Ok(());
        }
        let items = match value {
            Value::Array(items) => items.as_slice(),
            one => std::slice::from_ref(one),
        };
        for item in items.iter().filter_map(Value::as_str) {
            refuse_dots(self.verb, item)?;
            // Cmdr refuses a relative one, and this folder says nothing about any other.
            if platform::start_of(item) == Start::Whole {
                self.shell.item(item)?;
            }
        }
        Ok(())
    }
}

/// `rm` and `mv` refuse these too: in `sh`, `.*` finds `..`.
fn refuse_dots(verb: &Verb, typed: &str) -> Result<(), String> {
    match verb.takes_away && names_a_folder_by_its_dots(typed) {
        true => Err(format!(
            "`cmdr {}` doesn't take a folder by its dots, as in `{}`, since `.*` finds those too. Give the folder's own path.",
            verb.name,
            shown(typed)
        )),
        false => Ok(()),
    }
}

/// The words by position, each flag of the tool's with its value, and `cmdr`'s own flags.
struct SortedOut<'a> {
    by_position: Vec<&'a OsStr>,
    flags: Vec<(&'a Field, &'a OsStr)>,
    own: OwnFlags<'a>,
}

/// The flags `cmdr` answers itself.
#[derive(Default)]
struct OwnFlags<'a> {
    params: Option<&'a OsStr>,
    json: bool,
    no_wait: bool,
    wait: bool,
    timeout: Option<Duration>,
}

impl<'a> OwnFlags<'a> {
    /// Whether `verb` has the flag `name`. One that would do nothing is refused like any other it doesn't
    /// have, ❌ never ignored.
    fn fits(name: &str, verb: &Verb) -> bool {
        match name {
            "params" | "json" | "jsonl" | "help" => true,
            "no-wait" => verb.waits == Some(Waits::ForItsOwn),
            "wait" => verb.waits == Some(Waits::IfAsked),
            "timeout" => verb.waits.is_some(),
            _ => false,
        }
    }

    /// Notes flag `name`, which [`fits`](Self::fits). `value` gives the word it needs.
    fn note(&mut self, name: &str, value: impl FnOnce() -> Result<&'a OsStr, String>) -> Result<(), String> {
        match name {
            "json" => self.json = true,
            "no-wait" => self.no_wait = true,
            "wait" => self.wait = true,
            "params" => {
                if self.params.replace(value()?).is_some() {
                    return Err("`--params` is there twice, and it takes one object.".to_string());
                }
            }
            "timeout" => {
                let value = value()?;
                let seconds = value
                    .to_str()
                    .and_then(|text| text.parse::<u32>().ok())
                    .ok_or_else(|| {
                        format!(
                            "`--timeout` takes a whole number of seconds, and `{}` isn't one.",
                            shown(value)
                        )
                    })?;
                if self.timeout.replace(Duration::from_secs(seconds.into())).is_some() {
                    return Err("`--timeout` is there twice, and it takes one value.".to_string());
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn wait(&self, verb: &Verb) -> Result<Wait, String> {
        let stays = match verb.waits {
            None => false,
            Some(Waits::IfAsked) => self.wait,
            Some(Waits::ForItsOwn | Waits::ForWhatItStops) => !self.no_wait,
        };
        match (stays, self.timeout) {
            (true, timeout) => Ok(Wait::UntilOver(timeout)),
            (false, None) => Ok(Wait::No),
            (false, Some(_)) if self.no_wait => {
                Err("`--no-wait` doesn't wait, so `--timeout` has nothing to limit. Pick one.".to_string())
            }
            (false, Some(_)) => Err("`--timeout` limits a wait, so it needs `--wait` with it.".to_string()),
        }
    }
}

/// The flags of `cmdr`'s own that `verb` has.
pub(crate) fn own_flags(verb: &Verb) -> impl Iterator<Item = &'static str> {
    let all = ["params", "no-wait", "wait", "timeout", "json", "jsonl", "help"];
    all.into_iter().filter(|name| OwnFlags::fits(name, verb))
}

fn sort_out<'a>(verb: &'a Verb, words: &'a [OsString]) -> Result<SortedOut<'a>, String> {
    let mut by_position = Vec::new();
    let mut flags = Vec::new();
    let mut own = OwnFlags::default();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let bytes = word.as_encoded_bytes();
        if bytes == b"--" {
            by_position.extend(words.by_ref().map(OsString::as_os_str));
            break;
        }
        if !bytes.starts_with(b"-") {
            by_position.push(word.as_os_str());
            continue;
        }
        let unknown = || {
            format!(
                "`cmdr {}` has no `{}` option. It takes {}. For a name that starts with a dash, write `./` in front of it.",
                verb.name,
                shown(word),
                listed(
                    verb.flags
                        .iter()
                        .map(|flag| format!("--{}", flag.name))
                        .chain(own_flags(verb).map(|name| format!("--{name}")))
                )
            )
        };
        // Every flag's name is text. A value that isn't is refused with the flag it's for.
        let text = word.to_str().ok_or_else(unknown)?;
        let Some(named) = text.strip_prefix("--") else {
            return Err(unknown());
        };
        let (name, value) = match named.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (named, None),
        };
        // `--on-conflict --dry-run` is a forgotten value, not a value that looks like a flag.
        let mut value_after = || match value {
            Some(value) => Ok(OsStr::new(value)),
            None => (words.next())
                .filter(|value| {
                    !value.as_encoded_bytes().starts_with(b"-") || (name == "params" && *value == FROM_STDIN)
                })
                .map(OsString::as_os_str)
                .ok_or_else(|| {
                    format!("`--{name}` needs a value. If the value starts with a dash, write `--{name}=<value>`.")
                }),
        };
        // A bare one takes no value: `--json=true` is no flag.
        if OwnFlags::fits(name, verb) && (value.is_none() || matches!(name, "timeout" | "params")) {
            own.note(name, value_after)?;
            continue;
        }
        let field = verb.flags.iter().find(|flag| flag.name == name).ok_or_else(unknown)?;
        let value = match value {
            Some(value) => OsStr::new(value),
            None if field.kind == Kind::Boolean => OsStr::new("true"),
            None => value_after()?,
        };
        flags.push((field, value));
    }
    Ok(SortedOut {
        by_position,
        flags,
        own,
    })
}

struct Call<'v> {
    verb: &'v Verb,
    shell: Shell,
    params: Value,
}

impl Call<'_> {
    fn fill(&mut self, field: &Field, given: &[&OsStr]) -> Result<(), String> {
        if given.is_empty() {
            if field.or_here {
                let folder = self.shell.folder()?;
                put(&mut self.params, &field.field, json!(folder));
            }
            return Ok(());
        }
        if let Some(name_field) = &field.last_part_field {
            for typed in given {
                let typed = text(field, typed)?;
                let (folder, name) = self.shell.folder_and_name(typed)?;
                put(&mut self.params, &field.field, json!(folder));
                put(&mut self.params, name_field, json!(name));
            }
            return Ok(());
        }
        let mut values = Vec::new();
        for value in given {
            values.push(self.value(field, value)?);
        }
        let value = match field.many {
            true => Value::Array(values),
            false => values.pop().unwrap_or(Value::Null),
        };
        put(&mut self.params, &field.field, value);
        Ok(())
    }

    fn value(&self, field: &Field, given: &OsStr) -> Result<Value, String> {
        if field.holds == Some(Holds::Path) {
            let typed = text(field, given)?;
            return self.shell.whole(typed).map(Value::from);
        }
        if field.holds == Some(Holds::Item) {
            let typed = text(field, given)?;
            refuse_dots(self.verb, typed)?;
            return self.shell.item(typed).map(Value::from);
        }
        let text = text(field, given)?;
        if field.holds == Some(Holds::Scope) {
            return self.shell.scope(text).map(Value::from);
        }
        if let Some(values) = &field.values
            && !values.iter().any(|value| value == text)
        {
            return Err(format!(
                "`{}` isn't something `{}` takes. It takes {}.",
                shown(text),
                field.name,
                listed(values.iter().cloned())
            ));
        }
        let wrong = |takes: &str| format!("`{}` takes {takes}, and `{}` isn't one.", field.name, shown(text));
        match field.kind {
            Kind::String => Ok(json!(text)),
            Kind::Integer => text
                .parse::<i64>()
                .map(Value::from)
                .map_err(|_| wrong("a whole number")),
            Kind::Number => match text.parse::<f64>() {
                Ok(number) if number.is_finite() => Ok(json!(number)),
                _ => Err(wrong("a number")),
            },
            Kind::Boolean => match text {
                "true" => Ok(json!(true)),
                "false" => Ok(json!(false)),
                _ => Err(wrong("true or false")),
            },
        }
    }
}

/// A word as text. Cmdr's calls are JSON, which holds no other bytes, so a name with some can't be passed
/// on. An empty word is a variable nobody set, ❌ never this folder.
fn text<'t>(field: &Field, given: &'t OsStr) -> Result<&'t str, String> {
    let text = given.to_str().ok_or_else(|| {
        format!(
            "`{}` holds bytes that aren't valid Unicode, so it can't be passed on exactly. Use Cmdr's window for it.",
            shown(given)
        )
    })?;
    match text.is_empty() {
        true => Err(format!("`{}` is empty.", field.name)),
        false => Ok(text),
    }
}

/// Puts `value` in `params` at `renames/0/path`, making what's missing on the way.
fn put(params: &mut Value, at: &str, value: Value) {
    let mut slot = params;
    for step in at.split('/') {
        slot = match step.parse::<usize>() {
            Ok(index) => {
                if !slot.is_array() {
                    *slot = json!([]);
                }
                let Value::Array(rows) = slot else { return };
                if rows.len() <= index {
                    rows.resize(index + 1, Value::Null);
                }
                &mut rows[index]
            }
            Err(_) => {
                if !slot.is_object() {
                    *slot = json!({});
                }
                let Value::Object(fields) = slot else { return };
                fields.entry(step).or_insert(Value::Null)
            }
        };
    }
    *slot = value;
}

/// `a`, `a and b`, `a, b, and c`.
fn listed(words: impl Iterator<Item = String>) -> String {
    let words: Vec<String> = words.collect();
    match words.as_slice() {
        [] => "nothing".to_string(),
        [one] => one.clone(),
        [one, two] => format!("{one} and {two}"),
        [most @ .., last] => format!("{}, and {last}", most.join(", ")),
    }
}

#[cfg(test)]
mod tests;
