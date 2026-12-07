//! The list rules, pure: what counts as an extension, and how each change keeps the one
//! invariant every caller leans on, that no extension is in two rules and no rule is empty.
//! Every change either applies whole or answers an [`OpenRuleRefusal`] and changes nothing.

use super::{OpenRule, OpenRuleRefusal, RuleApp};

/// No filename is longer, so no extension is either (`NAME_MAX`, in bytes).
const MAX_EXTENSION_BYTES: usize = 255;

/// The extension `entry` names, in `open_with::extension_cache_key`'s form (ASCII-lowercased,
/// like the key a file is looked up by), or `None` when it isn't one.
///
/// Forgiving about how people write an extension: surrounding whitespace, one leading `.`, and a
/// leading `*.` (Total Commander's habit) all go.
pub fn normalize_extension(entry: &str) -> Option<String> {
    let trimmed = entry.trim();
    let bare = trimmed.strip_prefix('*').unwrap_or(trimmed);
    let bare = bare.strip_prefix('.').unwrap_or(bare);
    let plain = !bare.is_empty()
        && bare.len() <= MAX_EXTENSION_BYTES
        && !bare
            .chars()
            .any(|c| c == '/' || c == '.' || c.is_whitespace() || c.is_control());
    plain.then(|| bare.to_ascii_lowercase())
}

/// `extensions` normalized and deduplicated, first spelling first, or why not.
fn normalize_extensions(extensions: &[String]) -> Result<Vec<String>, OpenRuleRefusal> {
    let mut normalized: Vec<String> = Vec::with_capacity(extensions.len());
    for entry in extensions {
        let extension = normalize_extension(entry).ok_or_else(|| OpenRuleRefusal::BadExtension {
            extension: entry.clone(),
        })?;
        if !normalized.contains(&extension) {
            normalized.push(extension);
        }
    }
    if normalized.is_empty() {
        return Err(OpenRuleRefusal::NoExtensions);
    }
    Ok(normalized)
}

/// Whether two rule apps are the same app: by bundle id (case-insensitively, as LaunchServices
/// compares them) when both carry one, else by the saved path.
pub fn same_app(a: &RuleApp, b: &RuleApp) -> bool {
    match (&a.bundle_id, &b.bundle_id) {
        (Some(a_id), Some(b_id)) => a_id.eq_ignore_ascii_case(b_id),
        _ => a.path == b.path,
    }
}

fn index_of(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

/// Saves `rule` at the end (`index` `None`) or over the rule at `index`, normalizing its
/// extensions. Refused when an extension is bad, none are left, or one belongs to another rule.
pub fn save_rule(rules: &mut Vec<OpenRule>, index: Option<u32>, rule: OpenRule) -> Result<(), OpenRuleRefusal> {
    let replacing = match index {
        Some(i) => {
            let i = usize::try_from(i).map_err(|_| OpenRuleRefusal::IndexOutOfRange)?;
            if i >= rules.len() {
                return Err(OpenRuleRefusal::IndexOutOfRange);
            }
            Some(i)
        }
        None => None,
    };
    let extensions = normalize_extensions(&rule.extensions)?;
    for extension in &extensions {
        if let Some((other, _)) = rules
            .iter()
            .enumerate()
            .find(|(i, other)| Some(*i) != replacing && other.extensions.contains(extension))
        {
            return Err(OpenRuleRefusal::ExtensionTaken {
                extension: extension.clone(),
                rule_index: index_of(other),
            });
        }
    }
    let rule = OpenRule {
        extensions,
        app: rule.app,
    };
    match replacing {
        Some(i) => rules[i] = rule,
        None => rules.push(rule),
    }
    Ok(())
}

/// Removes the rule at `index`.
pub fn remove_rule(rules: &mut Vec<OpenRule>, index: u32) -> Result<(), OpenRuleRefusal> {
    let i = usize::try_from(index).map_err(|_| OpenRuleRefusal::IndexOutOfRange)?;
    if i >= rules.len() {
        return Err(OpenRuleRefusal::IndexOutOfRange);
    }
    rules.remove(i);
    Ok(())
}

/// The menu's "Always open .ext with" (`Some(app)`) and "Stop always opening .ext with"
/// (`None`).
///
/// `Some`: the extension leaves whichever rule had it and joins the rule for that same app
/// ([`same_app`]), whose app takes the fresher `app` (a moved bundle's new path), or a new
/// one-extension rule at the end. `None`: the extension leaves its rule. Either way a rule left
/// with no extensions goes.
#[allow(
    dead_code,
    reason = "the native menu's \"Always open .ext with\" (#729's O2) is its caller; it has no IPC command"
)]
pub fn set_for_extension(
    rules: &mut Vec<OpenRule>,
    extension: &str,
    app: Option<RuleApp>,
) -> Result<(), OpenRuleRefusal> {
    let extension = normalize_extension(extension).ok_or_else(|| OpenRuleRefusal::BadExtension {
        extension: extension.to_string(),
    })?;
    for rule in rules.iter_mut() {
        rule.extensions.retain(|e| *e != extension);
    }
    if let Some(app) = app {
        match rules.iter_mut().find(|rule| same_app(&rule.app, &app)) {
            Some(rule) => {
                rule.extensions.push(extension);
                rule.app = app;
            }
            None => rules.push(OpenRule {
                extensions: vec![extension],
                app,
            }),
        }
    }
    rules.retain(|rule| !rule.extensions.is_empty());
    Ok(())
}

/// The key a file's rule is looked up by: its name's last-dot tail, ASCII-lowercased (the
/// same as `open_with::extension_cache_key`), or `None` for a name with no dot past its first
/// character (`Makefile`, `.bashrc`). Read off the path text the open was handed, so nothing
/// crosses to a native path for it.
pub fn extension_key(path_text: &str) -> Option<String> {
    let name = path_text.rsplit('/').next()?;
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| extension.to_ascii_lowercase())
}

/// The rule a file with this extension key opens by ([`extension_key`]), if any.
pub fn rule_for_extension<'a>(rules: &'a [OpenRule], extension_key: &str) -> Option<&'a OpenRule> {
    rules
        .iter()
        .find(|rule| rule.extensions.iter().any(|e| e == extension_key))
}

/// Rules as read from a file someone may have edited by hand, made to hold the invariant: bad
/// entries are dropped, an extension an earlier rule already has is dropped from the later one,
/// and a rule left empty goes. Answers how many entries or rules it dropped, for the log.
pub fn tidy_loaded(rules: Vec<OpenRule>) -> (Vec<OpenRule>, usize) {
    let mut dropped = 0;
    let mut seen: Vec<String> = Vec::new();
    let mut tidy = Vec::with_capacity(rules.len());
    for rule in rules {
        let mut extensions = Vec::with_capacity(rule.extensions.len());
        for entry in &rule.extensions {
            match normalize_extension(entry) {
                Some(extension) if !seen.contains(&extension) => {
                    seen.push(extension.clone());
                    extensions.push(extension);
                }
                _ => dropped += 1,
            }
        }
        if extensions.is_empty() {
            dropped += 1;
            continue;
        }
        tidy.push(OpenRule {
            extensions,
            app: rule.app,
        });
    }
    (tidy, dropped)
}
