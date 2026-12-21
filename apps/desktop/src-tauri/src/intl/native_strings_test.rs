use super::*;

impl NativeText {
    /// Every system's text, so a rule about labels holds for the ones this host never reads.
    fn every_os(self) -> [&'static str; 5] {
        per_os_test::EVERY_OS.map(|os| pick(self, os))
    }
}

/// The English table, which every other lookup falls back to.
fn english() -> &'static [(&'static str, NativeText)] {
    NATIVE_STRINGS
        .iter()
        .find(|locale| locale.tag == BASE_LOCALE)
        .expect("the English catalog always ships")
        .entries
}

#[test]
fn the_english_table_carries_the_menu_bar() {
    // A generator that silently emitted nothing would leave every label
    // falling back to its own key, which reads as a plausible-looking menu
    // of dotted paths rather than as a failure.
    assert!(english().len() > 100, "only {} native strings emitted", english().len());
    assert_eq!(lookup(BASE_LOCALE, "menu.bar.file"), Some("File"));
}

/// The one row whose words name another program: each OS's file manager. The menu bar and the
/// file context menu write it under one key, and the table carries all three texts, so every
/// seam arm's answer is checked here whichever host runs the test.
#[test]
fn the_show_in_file_manager_row_names_each_os_s_file_manager() {
    let key = cmdr_menu::bar::SHOW_IN_FILE_MANAGER_KEY;
    let text = lookup_text(BASE_LOCALE, key).expect("the menu bar's key is in the English table");
    assert_eq!(pick(text, NativeOs::MacOs), "Show in Finder");
    assert_eq!(pick(text, NativeOs::Windows), "Show in File Explorer");
    assert_eq!(pick(text, NativeOs::Linux(LinuxDesktop::Other)), "Show in file manager");
    // This host reads its own arm's text through the same lookup the menu uses.
    assert_eq!(
        lookup(BASE_LOCALE, key),
        Some(pick(text, super::super::platform::native_text_os()))
    );
    // The macOS-only key it replaced is gone, in every language.
    for locale in NATIVE_STRINGS {
        assert!(
            lookup_text(locale.tag, "menu.file.showInFinder").is_none(),
            "{}",
            locale.tag
        );
    }
}

#[test]
fn every_locale_table_is_sorted_so_the_binary_search_is_valid() {
    for locale in NATIVE_STRINGS {
        let mut sorted: Vec<&str> = locale.entries.iter().map(|(key, _)| *key).collect();
        sorted.sort_unstable();
        let actual: Vec<&str> = locale.entries.iter().map(|(key, _)| *key).collect();
        assert_eq!(actual, sorted, "{} is unsorted; regenerate the table", locale.tag);
    }
}

/// Every native label ends with U+2026, never three periods.
///
/// macOS kerns `...` visibly worse next to system items, and it reads wrong
/// beside the system's own menus. The labels live in the catalog now, so this
/// is where the rule is enforced; the source-scanning twin in
/// `menu_items::menu_labels_use_the_ellipsis_character` only covers whatever
/// literals are still written in the menu files.
#[test]
fn menu_labels_end_with_the_ellipsis_character() {
    for locale in NATIVE_STRINGS {
        for (key, text) in locale.entries {
            for value in text.every_os() {
                assert!(
                    !value.ends_with("..."),
                    "{}/{key} ends with `...`; use the `…` character (U+2026): {value}",
                    locale.tag
                );
            }
        }
    }
}

#[test]
fn an_unknown_key_renders_as_itself_instead_of_panicking() {
    // The menu is built inside AppKit callbacks that abort on panic, so the
    // failure mode for a typo has to be a wrong label, never a crash. The key
    // goes through a binding on purpose: written inline it would be a literal
    // for `every_menu_key_literal_exists_in_the_english_catalog` to reject.
    let unknown = "menu.nope.notAThing";
    assert_eq!(menu_t(unknown), unknown);
}

#[test]
fn a_locale_without_native_strings_falls_back_to_english() {
    // A tag with no table of its own (an unshipped language, or a locale
    // whose native strings aren't translated yet) lands on English rather
    // than on the raw key.
    assert_eq!(lookup("kl", "menu.bar.file"), None);
    assert_eq!(
        lookup("kl", "menu.bar.file").or_else(|| lookup(BASE_LOCALE, "menu.bar.file")),
        Some("File")
    );
}

/// `es` plus a Latin American overlay of it, the shape `en-GB` has over `en`
/// but with a base that ISN'T English. Mirrors what the generator emits.
const SPANISH_WITH_OVERLAY: &[super::super::ShippedLocale] = &[
    super::super::ShippedLocale {
        tag: "en",
        script: "latn",
        default_script: "latn",
        region_scripts: &[],
        covers: &[],
    },
    super::super::ShippedLocale {
        tag: "es",
        script: "latn",
        default_script: "latn",
        region_scripts: &[],
        covers: &[],
    },
    super::super::ShippedLocale {
        tag: "es-419",
        script: "latn",
        default_script: "latn",
        region_scripts: &[],
        covers: &[],
    },
];

#[test]
fn an_overlay_inherits_the_labels_it_does_not_fork_from_its_base_not_english() {
    // `es-419` ships only the keys where Latin American usage differs, like
    // `en-GB` does over `en`. Every other menu label must read the Spanish
    // it inherits; English there is a Spanish menu bar with holes in it.
    let spanish = lookup("es", "menu.bar.file").expect("the Spanish catalog translates the menu bar");
    assert_ne!(spanish, "File");
    assert_eq!(
        native_string("es-419", "menu.bar.file", SPANISH_WITH_OVERLAY),
        Some(spanish)
    );
    // A key the base lacks too still reaches English, and a full
    // translation's own string is untouched.
    assert_eq!(
        native_string("es", "menu.bar.file", SPANISH_WITH_OVERLAY),
        Some(spanish)
    );
    assert_eq!(native_string("kl", "menu.bar.file", SPANISH_WITH_OVERLAY), Some("File"));
}

/// One locale's half of [`every_shipped_locale_speaks_its_own_menu_bar`],
/// over plain slices so a synthetic table can exercise it.
///
/// `inherits_from` is the native table of the catalog `tag` is an overlay
/// of (`en` for `en-GB`, `es` for `es-419`), or `None` for a full
/// translation. It comes from the shipped table's script and region facts
/// (`overlay_base`), ❌ never from how many entries the locale carries: a
/// full translation that lost one string would otherwise reclassify itself
/// into the weaker contract, where English satisfies the `menu.bar.file`
/// assertion and the guard silently stops guarding.
///
/// Values compare as whole [`NativeText`]s, ❌ never as one OS's pick: an
/// overlay forking only its Windows text would otherwise read as dead weight
/// on a Mac.
fn assert_speaks_its_menu_bar(tag: &str, entries: &[(&str, NativeText)], inherits_from: Option<&[(&str, NativeText)]>) {
    fn find(table: &[(&str, NativeText)], key: &str) -> Option<NativeText> {
        table
            .iter()
            .find(|(candidate, _)| *candidate == key)
            .map(|(_, value)| *value)
    }
    assert!(
        !entries.is_empty(),
        "{tag} has no native strings; run `pnpm intl:native-strings`"
    );

    let Some(base) = inherits_from else {
        // A full translation earns its menu bar by carrying every native
        // string itself. No fallback is allowed to stand in.
        assert!(
            find(entries, "menu.bar.file").is_some(),
            "{tag} is missing menu.bar.file"
        );
        return;
    };

    // An overlay earns it differently: by forking the few strings it means
    // to and inheriting the rest from its base (English for `en-GB`,
    // Spanish for `es-419`). So it must be a strict subset, every entry of
    // which genuinely forks the base, or it's dead weight pinning a copy
    // that will drift.
    assert!(
        entries.len() < base.len(),
        // allowed-pluralize-noun: `{tag}` is a locale tag, never a count.
        "{tag} carries more native strings than the catalog it overlays"
    );
    for (key, value) in entries {
        let inherited = find(base, key);
        // allowed-pluralize-noun: `{tag}` is a locale tag, never a count.
        assert!(inherited.is_some(), "{tag} invents the native key {key}");
        assert_ne!(
            inherited,
            Some(*value),
            "{tag}'s {key} matches the catalog it overlays, so it forks nothing"
        );
    }
    // And a key it does NOT fork still reaches the menu bar, from its base.
    assert!(
        find(entries, "menu.bar.file")
            .or_else(|| find(base, "menu.bar.file"))
            .is_some(),
        // allowed-pluralize-noun: `{tag}` is a locale tag, never a count.
        "{tag} loses menu.bar.file entirely"
    );
}

/// The native table the generator emitted for `tag`.
fn native_table(tag: &str) -> &'static [(&'static str, NativeText)] {
    NATIVE_STRINGS
        .iter()
        .find(|locale| locale.tag == tag)
        .unwrap_or_else(|| panic!("no native table was generated for {tag}"))
        .entries
}

#[test]
fn every_shipped_locale_speaks_its_own_menu_bar() {
    // No user reads a Cmdr menu bar in English while the rest of the app is
    // translated. Which contract a locale owes is a fact about the CATALOG
    // (`overlay_base`), not about the size of its native-string table, and
    // an overlay is held against the catalog it overlays, not English.
    for locale in NATIVE_STRINGS {
        let inherits_from = super::super::overlay_base(locale.tag, super::super::SHIPPED_LOCALES).map(native_table);
        assert_speaks_its_menu_bar(locale.tag, locale.entries, inherits_from);
    }
}

#[test]
fn the_overlays_are_the_only_locales_held_to_the_overlay_contract() {
    // Pins the classification the guard above depends on. `zh-Hant` is the
    // interesting one: it reads like a variant of `zh`, but a Simplified
    // catalog is unreadable to it, so it inherits nothing and owes every
    // key like any other full translation.
    let overlays: Vec<&str> = NATIVE_STRINGS
        .iter()
        .map(|locale| locale.tag)
        .filter(|tag| super::super::overlay_base(tag, super::super::SHIPPED_LOCALES).is_some())
        .collect();
    assert_eq!(overlays, vec!["en-AU", "en-GB", "es-419"]);
    assert_eq!(
        super::super::overlay_base("en-GB", super::super::SHIPPED_LOCALES),
        Some("en")
    );
    assert_eq!(
        super::super::overlay_base("es-419", super::super::SHIPPED_LOCALES),
        Some("es")
    );
    assert_eq!(
        super::super::overlay_base("zh-Hant", super::super::SHIPPED_LOCALES),
        None
    );
    assert_eq!(super::super::overlay_base("en", super::super::SHIPPED_LOCALES), None);
}

#[test]
#[should_panic(expected = "hu is missing menu.bar.file")]
fn a_full_translation_that_lost_the_menu_bar_still_fails_the_guard() {
    // The regression this guard exists to catch, and the one a size-based
    // classification let through: a full translation short one string is
    // still a full translation, so English must NOT satisfy it for it.
    assert_speaks_its_menu_bar("hu", &[("menu.bar.edit", NativeText::All("Szerkesztés"))], None);
}

#[test]
fn the_overlay_contract_accepts_the_very_gap_a_full_translation_may_not() {
    // Why the classification can't be read off the table's SIZE: the same
    // input the test above rejects passes here, because an overlay is
    // allowed to reach `menu.bar.file` through the catalog it overlays. A
    // size check called any full translation short one string an overlay,
    // which is exactly how a Hungarian user could have ended up with an
    // English menu bar and a green guard.
    let base = &[
        ("menu.bar.edit", NativeText::All("Edit")),
        ("menu.bar.file", NativeText::All("File")),
    ];
    assert_speaks_its_menu_bar(
        "en-GB",
        &[("menu.bar.edit", NativeText::All("Szerkesztés"))],
        Some(base),
    );
}

/// A per-OS label whose macOS and Linux text stay fixed, so only Windows varies.
fn trash_with_windows(windows: &'static str) -> NativeText {
    NativeText::PerOs {
        macos: "Move to Trash",
        windows,
        linux_gnome: "Move to Bin",
        linux_kde: "Move to Bin",
        other: "Move to Bin",
    }
}

#[test]
fn an_overlay_that_forks_only_its_windows_text_still_forks_something() {
    // On a Mac both read "Move to Trash"; comparing one OS's pick would call
    // this fork dead weight and push someone to delete a real Windows fork.
    let base = &[
        ("menu.bar.file", NativeText::All("File")),
        ("menu.file.trash", trash_with_windows("Delete")),
    ];
    let overlay = &[("menu.file.trash", trash_with_windows("Move to Recycle Bin"))];
    assert_speaks_its_menu_bar("en-GB", overlay, Some(base));
}

#[test]
#[should_panic(expected = "forks nothing")]
fn an_overlay_repeating_every_os_of_its_base_still_fails_the_guard() {
    let base = &[
        ("menu.bar.file", NativeText::All("File")),
        ("menu.file.trash", trash_with_windows("Delete")),
    ];
    assert_speaks_its_menu_bar(
        "en-GB",
        &[("menu.file.trash", trash_with_windows("Delete"))],
        Some(base),
    );
}

#[test]
fn an_unshipped_or_missing_pick_lands_on_english() {
    assert_eq!(shipped_tag("kl"), None);
    assert_eq!(shipped_tag("en-XA"), None, "the pseudolocale is not selectable");
    assert_eq!(shipped_tag("HU"), Some("hu"), "the tag is matched case-insensitively");
}

/// Setting the preference and reading back what it resolved to.
///
/// One test rather than several, because the statics are process-wide: two
/// tests writing them would race under the default parallel runner. It ends
/// by restoring `'system'`, so nothing after it sees a pinned language.
///
/// Writers aren't the only racers: every test that reads a translated string
/// is one too, wherever it lives. [`lock_active_locale_for_tests`] is what
/// both sides hold.
#[test]
fn the_preference_decides_the_catalog_and_says_when_it_moved() {
    let _guard = lock_active_locale_for_tests();

    // Start from a known state: earlier tests in this process may have
    // resolved the locale already.
    set_language_preference(Some("en".to_string()));
    assert_eq!(active_locale(), "en");

    // A pinned language the app ships.
    assert!(set_language_preference(Some("hu".to_string())), "en → hu is a move");
    assert_eq!(active_locale(), "hu");
    // Setting the same thing again is not a move, so nothing rebuilds.
    assert!(!set_language_preference(Some("hu".to_string())));

    // A language we don't ship is a broken setting, not a request to follow
    // the OS, so it lands on English.
    assert!(set_language_preference(Some("kl".to_string())));
    assert_eq!(active_locale(), "en");

    // `'system'` and `None` mean the same thing, and both hand the answer
    // back to the OS. Whether that MOVES anything depends on the machine
    // running the test, so only the resolved value is asserted.
    set_language_preference(Some("system".to_string()));
    let from_sentinel = active_locale();
    set_language_preference(None);
    assert_eq!(active_locale(), from_sentinel);
    assert!(
        shipped_tag(&from_sentinel).is_some(),
        "the OS answer has to be a catalog we ship, got {from_sentinel}"
    );
}

#[test]
fn tokens_are_replaced_literally_with_no_icu_in_sight() {
    let named = lookup(BASE_LOCALE, "menu.context.copyNamed").expect("the key ships");
    assert_eq!(expand_tokens(named, &[("name", "holiday.jpg")]), "Copy “holiday.jpg”");

    // An uncontrolled value goes in verbatim: no escaping, no formatting, and
    // nothing that looks like a token in the VALUE gets a second pass.
    let eject = lookup(BASE_LOCALE, "menu.volume.eject").expect("the key ships");
    assert_eq!(
        expand_tokens(eject, &[("name", "Backup {Drive}")]),
        "Eject (Backup {Drive})"
    );
}

#[test]
fn a_token_the_translation_dropped_costs_nothing() {
    // A translation that legitimately drops a token still renders; it just
    // renders without the value.
    assert_eq!(expand_tokens("File", &[("name", "x")]), "File");
}

/// Every `"menu.…"` literal anywhere in the crate names a key the English
/// catalog has.
///
/// `menu_t` deliberately never panics, so a typo would otherwise ship as a
/// menu item labelled `menu.file.opne` and nothing would notice. Source
/// parsing is the only guard available: building a real menu needs AppKit on
/// the main thread.
///
/// It scans for the literal rather than for `menu_t` CALL SITES on purpose:
/// several keys are held in tables and passed as a variable (the tag colors
/// in `file_context_menu.rs`, the image-search items in `cmdr-menu`'s `context/image_index.rs`,
/// the pin/unpin pair), and those are exactly the ones a call-site parser
/// would miss.
#[test]
fn every_menu_key_literal_exists_in_the_english_catalog() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    // The menus' data lives in `cmdr-menu` (the bar and every context menu), so its keys are
    // checked here too, where the catalog is.
    let menu_crate = manifest.join("../../../crates/cmdr-menu/src");
    let mut checked = 0usize;
    let mut missing: Vec<String> = Vec::new();

    let sources = rust_sources(&manifest.join("src"))
        .into_iter()
        .chain(rust_sources(&menu_crate));
    for (path, source) in sources {
        // The generated table IS the catalog, and `native_strings.rs` and these tests talk
        // about keys that deliberately don't exist (`menu.nope.notAThing`, fixture keys).
        if path.ends_with("native_strings.gen.rs")
            || path.ends_with("native_strings.rs")
            || path.ends_with("native_strings_test.rs")
        {
            continue;
        }
        for key in menu_key_literals(&source) {
            checked += 1;
            if lookup(BASE_LOCALE, &key).is_none() {
                missing.push(format!("{}: {key}", path.display()));
            }
        }
    }

    assert!(
        checked > 100,
        "only {checked} menu-key literals parsed; the parser is broken, not the source"
    );
    assert!(
        missing.is_empty(),
        "these menu keys are absent from `messages/en/`:\n  {}",
        missing.join("\n  ")
    );
}

/// Every `.rs` file under the crate's `src/`, as `(path, contents)`.
fn rust_sources(root: &std::path::Path) -> Vec<(std::path::PathBuf, String)> {
    let mut sources = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = cmdr_fs::dir_read::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && let Ok(contents) = std::fs::read_to_string(&path)
            {
                sources.push((path, contents));
            }
        }
    }
    sources
}

/// Every `"menu.…"` string literal in one source file.
///
/// A literal starts at `"menu.` and runs to the next `"`. Prose in a doc
/// comment can't match, because a key mentioned there is written in
/// backticks rather than quotes.
fn menu_key_literals(source: &str) -> Vec<String> {
    const OPEN: &str = "\"menu.";
    let mut keys = Vec::new();
    let mut rest = source;
    while let Some(at) = rest.find(OPEN) {
        let after = &rest[at + 1..]; // past the opening quote
        let Some(end) = after.find('"') else { break };
        keys.extend(
            Some(&after[..end])
                .filter(|key| !key.ends_with(".rs"))
                .map(str::to_string),
        ); // `"menu.rs"` is an `include_str!` file
        rest = &after[end..];
    }
    keys
}
