//! A real tool's answer, as the prompt carries it.

use std::sync::atomic::AtomicBool;

use cmdr_agent::compact::compact;
use cmdr_agent::llm::types::AgentToolCall;
use cmdr_tools::ToolId;
use serde_json::{Value, json};

/// A spreadsheet's rows are one string, so a table of files carries every cell as the tool gave it,
/// tabs and row breaks included, with every cut still named.
#[test]
fn spreadsheet_rows_arrive_whole_whether_or_not_the_files_become_a_table() {
    use cmdr_archive::test_fixtures::{build_zip, deflated};
    use cmdr_tools::read::inspect::{TextAsk, WindowOpts, inspect_path};
    let dir = crate::test_support::TestDir::new("compact-xlsx");
    let names = ["a.xlsm", "b.xlsm", "c.xlsm"];
    let cells = |name: &str| format!("{name} \u{202e}b | \"q\"");
    let files: Vec<Value> = names
        .iter()
        .map(|name| {
            let rows = format!(
                "<worksheet><sheetData><row><c t=\"str\"><v>{}</v></c><c><v>4.5</v></c></row>\
                 <row><c><v>[1,2]</v></c></row><row><c><v>3</v></c></row></sheetData></worksheet>",
                cells(name)
            );
            let bytes = build_zip(&[
                deflated(
                    "xl/workbook.xml",
                    "<workbook><sheets><sheet name=\"S\" id=\"a\"/></sheets></workbook>",
                ),
                deflated(
                    "xl/_rels/workbook.xml.rels",
                    "<R><Relationship Id=\"a\" Type=\"x/worksheet\" Target=\"a.xml\"/></R>",
                ),
                deflated("xl/a.xml", rows),
            ]);
            let path = dir.join(name);
            std::fs::write(&path, bytes).expect("write the workbook");
            let ask = TextAsk::Window(WindowOpts {
                max_lines: 2,
                ..WindowOpts::default()
            });
            let path = crate::test_support::native_app_path(&path).wire().into_owned();
            serde_json::to_value(inspect_path(&path, &ask, &AtomicBool::new(false))).expect("a row")
        })
        .collect();
    let call = AgentToolCall {
        call_id: "c1".to_string(),
        tool: ToolId::InspectFile,
        arguments: json!({}),
        reasoning: None,
    };
    for count in [1, names.len()] {
        let content =
            json!({ "status": "ok", "files": files[..count], "total": count, "returned": count, "truncated": false });
        let sent = match compact(&call, &content) {
            Some(Value::String(text)) => serde_json::from_str(&text).expect("the compact form is one JSON document"),
            None => content,
            other => panic!("expected text or the full JSON, got {other:?}"),
        };
        assert_eq!(sent["files"].is_object(), count > 1, "three files make a table: {sent}");
        let mut windows = Vec::new();
        windows_in(&sent, &mut windows);
        assert_eq!(windows.len(), count, "{sent}");
        for (window, name) in windows.iter().zip(names) {
            assert_eq!(window["content"], format!("1\t{}\t4.5\n2\t[1,2]", cells(name)));
            assert_eq!((&window["nextRow"], &window["truncated"]), (&json!(3), &json!(true)));
        }
    }
}

/// Every object under a `window` key, wherever the table put it.
fn windows_in<'a>(value: &'a Value, into: &mut Vec<&'a Value>) {
    match value {
        Value::Object(fields) => {
            into.extend(fields.get("window"));
            fields.values().for_each(|field| windows_in(field, into));
        }
        Value::Array(items) => items.iter().for_each(|item| windows_in(item, into)),
        _ => {}
    }
}
