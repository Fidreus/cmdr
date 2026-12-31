use std::ffi::OsString;

use super::*;
use crate::platform;
use crate::verbs::Verbs;

/// A stdin nobody types into.
const NOTHING: &[u8] = b"";

/// The params of `cmdr <line>`, run in `folder`.
fn run_in(folder: &str, line: &[&str]) -> Result<Value, String> {
    let verbs = Verbs::read().expect("the embedded file reads");
    let (name, words) = line.split_first().expect("a verb");
    let verb = verbs.find(name).expect("a known verb");
    let words: Vec<OsString> = words.iter().map(|word| word.into()).collect();
    read(verb, &words, Shell::at(folder), NOTHING)
        .map(|line| line.params)
        .map_err(|wrong| wrong.says)
}

fn run(line: &[&str]) -> Result<Value, String> {
    run_in("/work", line)
}

fn here(name: &str) -> String {
    format!("/work{}{name}", platform::SEPARATOR)
}

#[track_caller]
fn assert_refused(line: &[&str], says: &str) {
    let why = run(line).expect_err("a wrong command line");
    assert!(why.contains(says), "{line:?} says: {why}");
}

#[test]
fn a_list_takes_every_word_the_others_leave() {
    assert_eq!(
        run(&["copy", "a.txt", "b c.txt", "~/out"]),
        Ok(json!({ "paths": [here("a.txt"), here("b c.txt")], "destination": "~/out" }))
    );
    assert_eq!(run(&["trash", "/a", "/b"]), Ok(json!({ "paths": ["/a", "/b"] })));
    assert_eq!(run(&["volumes"]), Ok(json!({})));
}

#[test]
fn a_field_that_sits_deeper_lands_there() {
    assert_eq!(
        run(&["rename", "/x/a.txt", "b.txt"]),
        Ok(json!({ "renames": [{ "path": "/x/a.txt", "newName": "b.txt" }] }))
    );
    assert_eq!(
        run(&["read", "/x", "--find-query", "word", "--find-regex"]),
        Ok(json!({ "paths": ["/x"], "find": { "query": "word", "regex": true } }))
    );
    assert_eq!(run(&["mkdir", "/x/new"]), Ok(json!({ "parent": "/x", "name": "new" })));
}

#[test]
fn a_verb_fixes_what_it_stands_for() {
    assert_eq!(
        run(&["pause", "op-1"]),
        Ok(json!({ "action": "pause", "operationId": "op-1" }))
    );
    assert_eq!(run(&["resume-all"]), Ok(json!({ "action": "resume_all" })));
}

#[test]
fn flags_go_anywhere_after_the_verb_and_take_their_value_both_ways() {
    let expected = json!({ "paths": ["/a"], "destination": "/b", "onConflict": "keepBoth", "dryRun": true });
    for line in [
        ["copy", "--dry-run", "/a", "--on-conflict", "keepBoth", "/b"],
        ["copy", "/a", "/b", "--on-conflict=keepBoth", "--dry-run=true", "--json"],
    ] {
        assert_eq!(run(&line), Ok(expected.clone()), "{line:?}");
    }
    assert_eq!(
        run(&["tag", "/a", "--colors", "red", "--colors", "blue"]),
        Ok(json!({ "action": "set", "paths": ["/a"], "colors": ["red", "blue"] }))
    );
    assert_eq!(
        run(&["list", "/a", "--limit", "5"]),
        Ok(json!({ "path": "/a", "limit": 5 }))
    );
}

#[test]
fn list_with_no_path_is_the_shells_folder() {
    assert_eq!(run(&["list"]), Ok(json!({ "path": "/work" })));
    assert_eq!(
        run(&["list", "--limit", "5"]),
        Ok(json!({ "path": "/work", "limit": 5 }))
    );
    assert!(run(&["list", "--volume-id", "vol-1"]).is_err());
}

/// `cmdr trash .*`, which `sh` and macOS's `bash` turn into `. .. .hidden`. `rm` and `mv` refuse those two.
#[test]
fn a_verb_that_takes_things_away_never_takes_a_folder_by_its_dots() {
    for dots in [".", "..", "./", "../", "a/..", "a/.", "/x/../", "~/..", "a/..//"] {
        assert_refused(&["trash", "/a", dots], "own path");
        assert_refused(&["move", dots, "/b"], "own path");
        assert_refused(&["rename", dots, "b"], "own path");
    }
    // Everywhere else the dots are as good as the folder's name.
    assert_eq!(
        run(&["move", "/a", "."]),
        Ok(json!({ "paths": ["/a"], "destination": here(".") }))
    );
    assert_eq!(
        run(&["copy", "..", "/b"]),
        Ok(json!({ "paths": [here("..")], "destination": "/b" }))
    );
    for name in [".hidden", "..x", "...", "a/.b"] {
        assert_eq!(run(&["trash", name]), Ok(json!({ "paths": [here(name)] })));
    }
}

/// Cmdr drops a slash at the end, so `link/` would be the link. `rm` refuses it, and `cp` copies what's
/// behind it.
#[cfg(unix)]
#[test]
fn a_slash_after_a_link_or_a_file_is_refused_where_the_item_itself_is_meant() {
    let dir = tempfile::tempdir().expect("tempdir");
    let folder = dir.path().to_str().expect("a Unicode temp folder");
    std::fs::create_dir(dir.path().join("real")).expect("mkdir");
    std::fs::write(dir.path().join("file"), "x").expect("write");
    std::os::unix::fs::symlink("real", dir.path().join("link")).expect("a link");
    let whole = format!("{folder}/link/");
    for typed in ["link/", "link//", "link/.", "file/", &whole] {
        for line in [
            &["copy", typed, "/b"][..],
            &["move", typed, "/b"],
            &["trash", "/a", typed],
            &["compress", typed, "/b.zip"],
            &["tag", typed, "--colors", "red"],
        ] {
            assert!(run_in(folder, line).is_err(), "{line:?}");
        }
    }
    for typed in ["real/", "link", "file", "not-here/"] {
        assert_eq!(
            run_in(folder, &["trash", typed]),
            Ok(json!({ "paths": [format!("{folder}/{typed}")] }))
        );
    }
    // A place to put things in, or to look into, is the folder behind the link either way.
    assert!(run_in(folder, &["copy", "file", "link/"]).is_ok());
    assert!(run_in(folder, &["list", "link/"]).is_ok());
    // On another volume, what this disk has there says nothing.
    assert!(run_in(folder, &["trash", &whole, "--volume-id", "vol-1"]).is_ok());
}

/// ❗ Only `list` does that. A change with its path forgotten touches nothing.
#[test]
fn every_other_verb_that_needs_a_word_is_refused_without_it() {
    let verbs = Verbs::read().expect("the embedded file reads");
    for verb in &verbs.verbs {
        let needs_one = verb.args.iter().any(|arg| arg.required);
        let answer = read(verb, &[], Shell::at("/work"), NOTHING).map(|line| line.params);
        assert_eq!(answer.is_err(), needs_one, "{}", verb.name);
        let falls_back = verb.args.iter().any(|arg| arg.or_here);
        assert_eq!(falls_back, verb.name == "list", "{}", verb.name);
    }
    assert_refused(&["copy", "a.txt"], "needs <paths> and <destination>");
}

/// `cmdr trash "$OLD"` with nothing in `$OLD`, for every verb and every place a word goes.
#[test]
fn an_empty_word_is_refused_wherever_it_stands() {
    let verbs = Verbs::read().expect("the embedded file reads");
    for verb in &verbs.verbs {
        for empty_at in 0..verb.args.len() {
            let words: Vec<OsString> = (0..verb.args.len())
                .map(|at| OsString::from(if at == empty_at { "" } else { "/x/y" }))
                .collect();
            assert!(
                read(verb, &words, Shell::at("/work"), NOTHING).is_err(),
                "{} {words:?}",
                verb.name
            );
        }
        for flag in &verb.flags {
            let mut words: Vec<OsString> = verb.args.iter().map(|_| "/x/y".into()).collect();
            words.push(format!("--{}=", flag.name).into());
            assert!(
                read(verb, &words, Shell::at("/work"), NOTHING).is_err(),
                "{} {words:?}",
                verb.name
            );
        }
    }
}

#[test]
fn an_option_nobody_knows_is_refused_with_the_ones_there_are() {
    assert_refused(&["copy", "/a", "/b", "--dry-rnu"], "--dry-run");
    for typed in [
        "-r",
        "-",
        "--on_conflict=skip",
        "--dry",
        "--yes",
        "--force",
        "--json=true",
    ] {
        assert_refused(&["copy", "/a", "/b", typed], "option");
    }
}

fn with_params(line: &[&str], stdin: &str) -> Result<Line, Wrong> {
    let verbs = Verbs::read().expect("the embedded file reads");
    let (name, words) = line.split_first().expect("a verb");
    let words: Vec<OsString> = words.iter().map(|word| word.into()).collect();
    read(
        verbs.find(name).expect("a verb"),
        &words,
        Shell::at("/work"),
        stdin.as_bytes(),
    )
}

/// Many renames, which no words can say. Nothing in it is changed, a relative path neither.
#[test]
fn params_are_the_whole_object_as_it_is() {
    let whole = r#"{"renames":[{"path":"a.txt","newName":"b"},{"path":"/c","newName":"d"}],"dryRun":true}"#;
    let expected: Value = serde_json::from_str(whole).expect("JSON");
    let joined = format!("--params={whole}");
    for (line, stdin) in [
        (&["rename", "--params", whole][..], ""),
        (&["rename", &joined, "--json"], ""),
        (&["rename", "--params", "-"], whole),
        (&["rename", "--params=-"], whole),
    ] {
        let line = with_params(line, stdin).expect("a good line");
        assert_eq!(line.params, expected);
        assert_eq!(line.wait, Wait::UntilOver(None));
    }
    let left = with_params(&["rename", "--params", whole, "--no-wait"], "").expect("a good line");
    assert_eq!(left.wait, Wait::No);
}

#[test]
fn params_that_are_no_json_object_are_refused_with_a_token() {
    for bad in [
        "",
        " ",
        "{",
        "{'paths':[]}",
        "[]",
        "\"/a\"",
        "7",
        "null",
        r#"{"paths":["/a"]} x"#,
    ] {
        for (line, stdin) in [
            (&["trash", &format!("--params={bad}")][..], ""),
            (&["trash", "--params", "-"], bad),
        ] {
            let wrong = with_params(line, stdin).expect_err("no object");
            assert_eq!(wrong.refusal, Some("paramsNotJson"), "{bad:?}: {wrong:?}");
        }
    }
}

/// Half in words and half in JSON, nobody could say which half wins.
#[test]
fn params_take_nothing_of_the_verbs_beside_them() {
    let whole = r#"{"paths":["/a"],"destination":"/b"}"#;
    for beside in ["/c", "--dry-run", "--on-conflict=skip"] {
        for line in [["copy", beside, "--params", whole], ["copy", "--params", whole, beside]] {
            assert_refused(&line, "beside it");
        }
    }
    assert_refused(&["copy", "--params", whole, "--params", whole], "twice");
    assert_refused(&["copy", "--params"], "needs a value");
    assert_refused(&["copy", "--params", "--json"], "needs a value");
}

/// `cmdr pause` can't cancel, and `cmdr job --wait` needs a job to wait for.
#[test]
fn params_keep_the_verb_what_it_is() {
    assert_eq!(
        run(&["pause", "--params", r#"{"operationId":"op-1"}"#]),
        Ok(json!({ "operationId": "op-1", "action": "pause" }))
    );
    assert_refused(
        &["pause", "--params", r#"{"operationId":"op-1","action":"cancel"}"#],
        "itself",
    );
    assert_eq!(run(&["volumes", "--params", "{}"]), Ok(json!({})));
    assert_refused(&["job", "--wait", "--params", "{}"], "`operationId`");
    assert_refused(
        &["job", "--wait", "--params", r#"{"operationId":null}"#],
        "`operationId`",
    );
    assert_refused(&["job", "--wait", "--params", r#"{"operationId":7}"#], "`operationId`");
    assert_refused(&["job", "--wait", "--params", r#"{"operationId":""}"#], "`operationId`");
    assert_refused(&["rename", "--params", r#"{"renames":[]}"#], "`renames/0/path`");
    assert_refused(&["mkdir", "--params", r#"{"parent":"/a"}"#], "`name`");
}

/// Cmdr takes the tool's other fields and leaves out what doesn't go with the action: `untag` with `colors` would clear
/// every tag, and `cancel` with both ids would cancel some of the jobs.
#[test]
fn params_have_no_field_the_verb_doesnt() {
    for (line, field) in [
        (["untag", r#"{"paths":["/a"],"colors":["red"]}"#], "colors"),
        (
            ["cancel", r#"{"operationIds":["op-1"],"operationId":"op-2"}"#],
            "operationId",
        ),
        (
            ["pause", r#"{"operationId":"op-1","operationIds":["op-2"]}"#],
            "operationIds",
        ),
        (["pause-all", r#"{"operationId":"op-1"}"#], "operationId"),
        (["job", r#"{"operationId":"op-1","waitSeconds":60}"#], "waitSeconds"),
        (
            [
                "rename",
                r#"{"renames":[{"path":"/a","newName":"b"},{"path":"/c","newname":"d"}]}"#,
            ],
            "newname",
        ),
        (
            [
                "rename",
                r#"{"renames/0/path":"/a","renames":[{"path":"/a","newName":"b"}]}"#,
            ],
            "renames/0/path",
        ),
        (["read", r#"{"paths":["/a"],"find":{"query":"x","color":1}}"#], "color"),
    ] {
        assert_refused(&[line[0], "--params", line[1]], &format!("takes no `{field}`"));
    }
    for (verb, whole) in [
        ("read", r#"{"paths":["/a"],"find":{"query":"x","regex":true}}"#),
        ("tag", r#"{"paths":["/a"],"colors":["red"],"action":"set"}"#),
        ("mkdir", r#"{"parent":"/a","name":"b","dryRun":true}"#),
    ] {
        assert!(run(&[verb, "--params", whole]).is_ok(), "{verb}");
    }
}

/// The same items as in words are refused, wherever they stand.
#[test]
fn params_take_no_item_the_words_wouldnt() {
    assert_refused(&["trash", "--params", r#"{"paths":["/a","/b/.."]}"#], "by its dots");
    assert_refused(
        &["move", "--params", r#"{"paths":["/a/."],"destination":"/b"}"#],
        "by its dots",
    );
    assert_refused(
        &[
            "rename",
            "--params",
            r#"{"renames":[{"path":"/a","newName":"b"},{"path":"/c/..","newName":"d"}]}"#,
        ],
        "by its dots",
    );
    let folder = tempfile::tempdir().expect("tempdir");
    let file = folder.path().join("file");
    std::fs::write(&file, b"").expect("write");
    let file = format!("{}/", file.to_str().expect("UTF-8"));
    let whole = json!({ "paths": [file] });
    assert_refused(&["trash", "--params", &whole.to_string()], "ends in a slash");
    // On a volume it names, this disk has no say.
    let whole = json!({ "paths": [file], "volumeId": "v" });
    assert!(run(&["trash", "--params", &whole.to_string()]).is_ok());
}

/// Every field the verb has in words goes in JSON too.
#[test]
fn params_take_whatever_the_words_make() {
    let verbs = Verbs::read().expect("the embedded file reads");
    for verb in &verbs.verbs {
        let words: Vec<OsString> = verb.args.iter().map(|_| "~/x/y".into()).collect();
        let flags = verb.flags.iter().map(|flag| {
            let value = match (&flag.values, flag.kind) {
                (Some(values), _) => values[0].as_str(),
                (None, Kind::String) => "~/v",
                (None, Kind::Integer | Kind::Number) => "1",
                (None, Kind::Boolean) => "true",
            };
            format!("--{}={value}", flag.name).into()
        });
        let words: Vec<OsString> = words.into_iter().chain(flags).collect();
        let said = read(verb, &words, Shell::at("/work"), NOTHING)
            .expect("a good line")
            .params;
        let whole = [format!("--params={said}").into()];
        let given = read(verb, &whole, Shell::at("/work"), NOTHING).map(|line| line.params);
        assert_eq!(given, Ok(said), "{}", verb.name);
    }
}

/// It'd sit there until somebody ends the input, only to refuse.
#[test]
fn a_line_thats_wrong_anyway_reads_no_stdin() {
    struct Never;
    impl Read for Never {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            panic!("nobody may read stdin here");
        }
    }
    let verbs = Verbs::read().expect("the embedded file reads");
    let copy = verbs.find("copy").expect("a verb");
    for line in [
        &["/a", "/b"][..],
        &["--params", "-", "/a"],
        &["--params", "-", "--bogus"],
    ] {
        let words: Vec<OsString> = line.iter().map(|word| word.into()).collect();
        let _ = read(copy, &words, Shell::at("/work"), Never);
    }
}

fn wait_of(words: &[&str]) -> Wait {
    let verbs = Verbs::read().expect("the embedded file reads");
    let (name, words) = words.split_first().expect("a verb");
    let words: Vec<OsString> = words.iter().map(|word| word.into()).collect();
    read(verbs.find(name).expect("a verb"), &words, Shell::here(), NOTHING)
        .expect("a good line")
        .wait
}

/// ❗ A change waits unless it's told not to: `cmdr copy a b && rm a`.
#[test]
fn a_change_waits_and_a_read_of_a_job_waits_when_asked() {
    let for_good = Wait::UntilOver(None);
    assert_eq!(wait_of(&["copy", "/a", "/b"]), for_good);
    assert_eq!(wait_of(&["mkdir", "/a"]), for_good);
    assert_eq!(wait_of(&["cancel", "op-1"]), for_good);
    assert_eq!(wait_of(&["copy", "/a", "/b", "--no-wait"]), Wait::No);
    assert_eq!(wait_of(&["job", "op-1"]), Wait::No);
    assert_eq!(wait_of(&["job", "op-1", "--wait"]), for_good);
    let five = Wait::UntilOver(Some(Duration::from_secs(5)));
    assert_eq!(wait_of(&["copy", "--timeout", "5", "/a", "/b"]), five);
    assert_eq!(wait_of(&["job", "op-1", "--wait", "--timeout=5"]), five);
}

/// ❌ Never ignored: whoever typed it counts on what it does.
#[test]
fn a_wait_option_that_would_do_nothing_is_refused() {
    for line in [
        &["list", "--no-wait"][..],
        &["list", "--timeout", "5"],
        &["copy", "/a", "/b", "--wait"],
        &["pause", "op-1", "--timeout", "5"],
        &["cancel", "op-1", "--no-wait"],
        &["job", "op-1", "--no-wait"],
        &["copy", "/a", "/b", "--no-wait=false"],
    ] {
        assert_refused(line, "option");
    }
    assert_refused(&["job", "op-1", "--timeout", "5"], "needs `--wait`");
    assert_refused(&["copy", "/a", "/b", "--no-wait", "--timeout", "5"], "Pick one");
    assert_refused(&["copy", "/a", "/b", "--json", "--jsonl"], "Pick one");
    assert_refused(&["copy", "/a", "/b", "--timeout", "5", "--timeout", "6"], "twice");
    assert_refused(&["copy", "/a", "/b", "--timeout"], "needs a value");
    for bad in ["-1", "1.5", "soon", "99999999999999"] {
        assert_refused(&["copy", "/a", "/b", &format!("--timeout={bad}")], "whole number");
    }
}

#[test]
fn a_value_that_doesnt_fit_is_refused() {
    assert_refused(&["copy", "/a", "/b", "--on-conflict", "overwrite"], "skip and keepBoth");
    assert_refused(&["copy", "/a", "/b", "--on-conflict"], "needs a value");
    assert_refused(&["copy", "/a", "/b", "--on-conflict", "--dry-run"], "needs a value");
    assert_refused(&["copy", "/a", "/b", "--dry-run=maybe"], "true or false");
    assert_refused(&["list", "/a", "--limit", "many"], "a whole number");
    assert_refused(&["list", "/a", "--limit", "5", "--limit", "6"], "twice");
}

#[test]
fn a_word_too_many_is_refused() {
    assert_refused(&["list", "/a", "/b"], "`/b`");
    assert_refused(&["mkdir", "My", "folder"], "in quotes");
    assert_refused(&["pause-all", "op-1"], "`op-1`");
}

#[test]
fn after_two_dashes_every_word_is_a_name() {
    assert_eq!(
        run(&["trash", "--", "-rf", "--json", "-", "--"]),
        Ok(json!({ "paths": [here("-rf"), here("--json"), here("-"), here("--")] }))
    );
    assert_eq!(format(&["--".into(), "--json".into()]), Format::Plain);
    assert_eq!(format(&["--bogus".into(), "--json".into()]), Format::Json);
    assert_eq!(format(&["--bogus".into(), "--jsonl".into()]), Format::JsonLines);
}

#[test]
fn beside_a_volume_a_relative_path_is_refused() {
    assert_refused(&["trash", "a.txt", "--volume-id", "vol-1"], "whole");
    assert_refused(&["copy", "/a", "out", "--destination-volume-id=vol-1"], "whole");
    assert_eq!(
        run(&["trash", "/a.txt", "--volume-id", "vol-1"]),
        Ok(json!({ "paths": ["/a.txt"], "volumeId": "vol-1" }))
    );
}

/// A name JSON can't hold would reach Cmdr as another one.
#[cfg(unix)]
#[test]
fn a_name_with_odd_bytes_is_refused_in_any_place() {
    use std::os::unix::ffi::OsStringExt;
    let odd = || OsString::from_vec(b"/x/\xff.txt".to_vec());
    let verbs = Verbs::read().expect("the embedded file reads");
    let trash = verbs.find("trash").expect("a verb");
    let why = read(trash, &["/a".into(), odd()], Shell::at("/work"), NOTHING).expect_err("odd bytes");
    assert!(why.says.contains("exactly"), "{why:?}");
    let list = verbs.find("list").expect("a verb");
    assert!(read(list, &["--volume-id".into(), odd()], Shell::at("/work"), NOTHING).is_err());
    let flag = OsString::from_vec(b"--volume-id=\xff".to_vec());
    assert!(read(list, &["/a".into(), flag], Shell::at("/work"), NOTHING).is_err());
}
