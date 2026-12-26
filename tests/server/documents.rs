//! Documents that change, in the editor and on disk.

use std::fs;

use serde_json::{Value, json};

use crate::client::{Client, Setup, at, uri};

#[test]
fn problems_follow_what_is_typed() {
    let mut client = Setup::default().start();
    let uri = client.open("main.pkl", "foo: Int = \"a\"\n");
    assert_eq!(client.problems(&uri).len(), 1);
    let start = json!({ "line": 0, "character": 11 });
    let end = json!({ "line": 0, "character": 14 });
    client.change(
        &uri,
        json!([{ "range": { "start": start, "end": end }, "text": "1" }]),
    );
    assert_eq!(client.problems(&uri), Vec::<String>::new());
    client.change(&uri, json!([{ "text": "foo: String = 1" }]));
    assert_eq!(client.problems(&uri).len(), 1);
    client.notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": uri } }),
    );
    // Nothing is shown of a file that is not open.
    assert_eq!(client.problems(&uri), Vec::<String>::new());
}

#[test]
fn problems_follow_what_is_typed_elsewhere() {
    let mut client = Setup::default().start();
    let lib = client.open("lib.pkl", "bar: Int = 1");
    let main = client.open("main.pkl", "import \"lib.pkl\"\n\nfoo: Int = lib.bar");
    assert_eq!(client.problems(&main), Vec::<String>::new());
    client.change(&lib, json!([{ "text": "bar: String = \"\"" }]));
    assert_eq!(client.problems(&main).len(), 1);
}

/// Opens a module that uses another, which is only on disk.
fn with_lib(client: &mut Client) -> String {
    client.write("lib.pkl", "bar = 1");
    let main = client.open("main.pkl", "import \"lib.pkl\"\n\nfoo = lib.bar");
    let links = client.at("textDocument/definition", &main, 2, 11);
    assert_eq!(links[0]["targetSelectionRange"]["start"]["line"], 0);
    client.write("lib.pkl", "\n\nbar = 1");
    main
}

#[test]
fn files_are_read_again_when_the_editor_says_so() {
    let mut setup = Setup::default();
    setup.capabilities["workspace"]["didChangeWatchedFiles"] =
        json!({ "dynamicRegistration": true });
    let mut client = setup.start();
    let registration = client.expect("client/registerCapability");
    client.reply(&registration, Value::Null);
    let main = with_lib(&mut client);
    let changes = json!([{ "uri": client.uri("lib.pkl"), "type": 2 }]);
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": changes }),
    );
    let links = client.at("textDocument/definition", &main, 2, 11);
    assert_eq!(links[0]["targetSelectionRange"]["start"]["line"], 2);
}

#[test]
fn files_are_looked_at_now_and_then_when_the_editor_does_not() {
    let mut client = Setup::default().start();
    let main = with_lib(&mut client);
    std::thread::sleep(std::time::Duration::from_millis(2100));
    let links = client.at("textDocument/definition", &main, 2, 11);
    assert_eq!(links[0]["targetSelectionRange"]["start"]["line"], 2);
}

/// An editor only watches the folders that are open in it.
#[test]
fn files_outside_the_folders_are_looked_at_whatever_the_editor_does() {
    let mut setup = Setup::default();
    setup.capabilities["workspace"]["didChangeWatchedFiles"] =
        json!({ "dynamicRegistration": true });
    let lib = setup.folder.path().join("lib.pkl");
    std::fs::write(&lib, "bar = 1").unwrap();
    let mut client = setup.start();
    let main = client.open("main.pkl", "import \"../lib.pkl\"\n\nfoo = lib.bar");
    client.at("textDocument/definition", &main, 2, 11);
    std::fs::write(&lib, "\n\nbar = 1").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2100));
    let links = client.at("textDocument/definition", &main, 2, 11);
    assert_eq!(links[0]["targetSelectionRange"]["start"]["line"], 2);
}

/// What a request waits for here is the settings. Its position is one in the text as it was.
#[test]
fn a_request_that_waited_is_not_answered_for_another_text() {
    let setup = Setup {
        settings: Value::Null,
        ..Setup::default()
    };
    let mut client = setup.start();
    let main = client.open("main.pkl", "foo = 1");
    let params = json!({
        "textDocument": { "uri": main },
        "position": { "line": 0, "character": 0 },
        "newName": "bar",
    });
    let rename = client.send_request("textDocument/rename", params.clone());
    client.change(&main, json!([{ "text": "other = 2\nfoo = 1" }]));
    let error = client.answer(rename).unwrap_err();
    assert_eq!(error["code"], -32801, "{error}");
    assert!(client.try_request("textDocument/rename", params).is_ok());
}

#[test]
fn files_that_no_one_opened_are_searched() {
    let mut client = Setup::default().start();
    client.write("a/one.pkl", "import \"../main.pkl\"\n\nx = main.foo");
    client.write("two.pkl", "amends \"main.pkl\"\n\nfoo = 2");
    let main = client.open("main.pkl", "open module main\n\nfoo = 1");
    let mut params = at(&main, 2, 0);
    params["context"] = json!({ "includeDeclaration": true });
    let references = client.request("textDocument/references", params);
    let names: Vec<_> = references
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["uri"].as_str().unwrap().rsplit('/').next().unwrap())
        .collect();
    assert_eq!(names, ["one.pkl", "main.pkl", "two.pkl"]);
    let symbols = client.request("workspace/symbol", json!({ "query": "foo" }));
    assert_eq!(symbols.as_array().unwrap().len(), 1);
    let mut params = at(&main, 2, 0);
    params["newName"] = "bar".into();
    let edit = client.request("textDocument/rename", params.clone());
    assert_eq!(edit["changes"].as_object().unwrap().len(), 3);
    params["newName"] = "a`b".into();
    let error = client
        .try_request("textDocument/rename", params)
        .unwrap_err();
    assert_eq!(error["message"], "`a`b` cannot be a name.");
}

#[test]
fn imports_follow_a_file_that_the_editor_renames() {
    let mut client = Setup::default().start();
    client.write("lib.pkl", "");
    client.write("main.pkl", "import \"lib.pkl\"");
    let files = json!([{ "oldUri": client.uri("lib.pkl"), "newUri": client.uri("a/lib.pkl") }]);
    let edit = client.request("workspace/willRenameFiles", json!({ "files": files }));
    let edits = &edit["changes"][client.uri("main.pkl")];
    assert_eq!(edits[0]["newText"], "a/lib.pkl");
}

#[test]
fn a_document_need_not_be_a_file() {
    let mut client = Setup::default().start();
    client.open_uri("untitled:Untitled-1", "foo = bar");
    assert_eq!(client.problems("untitled:Untitled-1").len(), 1);
}

#[test]
fn a_module_that_is_in_no_file_is_copied_for_the_editor() {
    let mut client = Setup::default().start();
    let main = client.open("main.pkl", "foo: String");
    let links = client.at("textDocument/definition", &main, 0, 6);
    let target = links[0]["targetUri"].as_str().unwrap().to_owned();
    let copy = client.folder.path().join("cache/pkl-ls-rs/stdlib/base.pkl");
    assert_eq!(target, uri(&copy));
    let text = fs::read_to_string(&copy).unwrap();
    assert!(text.contains("class String"));
    assert!(fs::metadata(&copy).unwrap().permissions().readonly());
    // The copy is as good as the original, and has no problems of its own.
    client.open_uri(&target, &text);
    let start = &links[0]["targetSelectionRange"]["start"];
    let line = u32::try_from(start["line"].as_u64().unwrap()).unwrap();
    let column = u32::try_from(start["character"].as_u64().unwrap()).unwrap();
    let hover = client.at("textDocument/hover", &target, line, column);
    assert!(hover.to_string().contains("class String"), "{hover}");
    assert_eq!(client.problems(&main), Vec::<String>::new());
    assert!(!client.has_received("textDocument/publishDiagnostics"));
}

#[test]
fn an_extension_for_pkl_asks_for_modules_that_are_in_no_file() {
    let setup = Setup {
        options: json!({ "extendedClientCapabilities": {} }),
        ..Setup::default()
    };
    let mut client = setup.start();
    let main = client.open("main.pkl", "foo: String");
    let links = client.at("textDocument/definition", &main, 0, 6);
    assert_eq!(links[0]["targetUri"], "pkl-lsp://stdlib/base.pkl");
    let text = client.request(
        "pkl/fileContents",
        json!({ "uri": "pkl-lsp://stdlib/base.pkl" }),
    );
    assert!(text.as_str().unwrap().contains("class String"));
}

#[test]
fn the_grammar_that_is_formatted_to_is_a_setting() {
    let argument = "a".repeat(60);
    let text = format!("x = foo({argument}, {argument})\n");
    let formatted = |version: Value| {
        let setup = Setup {
            settings: json!({ "pkl.formatter.grammarVersion": version }),
            ..Setup::default()
        };
        let mut client = setup.start();
        let uri = client.open("main.pkl", &text);
        let options = json!({ "tabSize": 2, "insertSpaces": true });
        let params = json!({ "textDocument": { "uri": uri }, "options": options });
        client
            .request("textDocument/formatting", params)
            .to_string()
    };
    // Only the newer grammar has trailing commas.
    let has_trailing_comma = |edits: &str| edits.contains(",\\n  )");
    assert!(!has_trailing_comma(&formatted("1".into())));
    assert!(has_trailing_comma(&formatted("2".into())));
    assert!(has_trailing_comma(&formatted(Value::Null)));
}

#[test]
fn a_module_can_be_nested_as_deeply_as_it_likes() {
    let mut client = Setup::default().start();
    for (open, close) in [
        ("(", ")"),
        ("new { a = ", " }"),
        ("!", ""),
        ("if (true) 1 else ", ""),
    ] {
        let text = format!("foo = {}1{}", open.repeat(20_000), close.repeat(20_000));
        let uri = client.open("deep.pkl", &text);
        client.problems(&uri);
        client.at("textDocument/hover", &uri, 0, 6);
        let document = json!({ "textDocument": { "uri": uri } });
        client.request("textDocument/semanticTokens/full", document.clone());
        client.request("textDocument/documentSymbol", document.clone());
        client.request("textDocument/foldingRange", document);
    }
}
