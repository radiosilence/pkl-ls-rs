//! Starting, stopping, and being asked for nonsense.

use serde_json::{Value, json};

use crate::client::{Setup, at};

#[test]
fn it_stops_when_it_is_told_to() {
    let mut client = Setup::default().start();
    assert_eq!(client.request("shutdown", Value::Null), Value::Null);
    let error = client
        .try_request("textDocument/hover", at("file:///a.pkl", 0, 0))
        .unwrap_err();
    assert_eq!(error["code"], -32600);
    client.notify("exit", Value::Null);
    assert!(client.wait_for_exit().success());
}

#[test]
fn it_says_so_if_it_was_not_told_to_shut_down_first() {
    let mut client = Setup::default().start();
    client.notify("exit", Value::Null);
    assert_eq!(client.wait_for_exit().code(), Some(1));
}

#[test]
fn it_stops_when_the_editor_goes_away() {
    let mut client = Setup::default().start();
    assert!(!client.vanish().success());
}

#[test]
fn it_goes_on_after_requests_that_make_no_sense() {
    let mut client = Setup::default().start();
    let mut code = |method: &str, params: Value| {
        client.try_request(method, params).unwrap_err()["code"].clone()
    };
    assert_eq!(code("textDocument/nonsense", Value::Null), -32601);
    assert_eq!(code("textDocument/hover", json!({ "a": 1 })), -32602);
    assert_eq!(code("pkl/downloadPackage", json!("nonsense")), -32602);
    client.notify("textDocument/didOpen", json!([]));
    client.notify("textDocument/nonsense", json!({}));
    // Nothing is known of this document, and there is no such line in the other.
    let nowhere = client.uri("nowhere.pkl");
    assert_eq!(client.at("textDocument/hover", &nowhere, 0, 0), Value::Null);
    let uri = client.open("main.pkl", "foo = 1");
    assert_eq!(client.at("textDocument/hover", &uri, 90, 90), Value::Null);
}

#[test]
fn a_request_can_be_cancelled_before_it_is_answered() {
    let mut client = Setup::default().start();
    let uri = client.open("main.pkl", &"foo { bar = 1 }\n".repeat(2000));
    // The first keeps the server busy until it was told about the second.
    let first = client.send_request(
        "textDocument/semanticTokens/full",
        json!({ "textDocument": { "uri": uri } }),
    );
    let second = client.send_request("textDocument/hover", at(&uri, 0, 0));
    client.notify("$/cancelRequest", json!({ "id": second }));
    client.answer(first).unwrap();
    // Whether it was in time is a matter of luck, but there is one answer either way.
    if let Err(error) = client.answer(second) {
        assert_eq!(error["code"], -32800);
    }
}

#[test]
fn an_editor_that_keeps_the_settings_to_itself_is_answered_anyway() {
    let setup = Setup {
        settings: Value::Null,
        ..Setup::default()
    };
    let mut client = setup.start();
    let uri = client.open("main.pkl", "foo: Int = 1");
    let hover = client.at("textDocument/hover", &uri, 0, 0);
    assert!(hover.to_string().contains("foo: Int"), "{hover}");
}

/// Zed asks an extension for the settings, and most have none for a server they do not know.
#[test]
fn settings_can_come_with_the_start() {
    let setup = Setup {
        options: json!({ "pkl": { "modulepath": ["lib"] } }),
        ..Setup::default()
    };
    setup.write("lib/shared.pkl", "x = 1");
    let mut client = setup.start();
    let uri = client.open("main.pkl", "foo = import(\"modulepath:/shared.pkl\")");
    client.expect_problems(&uri, &[]);
}

#[test]
fn it_says_what_it_can_do() {
    let client = Setup::default().start();
    let capabilities = &client.capabilities;
    assert_eq!(capabilities["positionEncoding"], "utf-16");
    assert_eq!(capabilities["textDocumentSync"]["change"], 2);
    assert_eq!(capabilities["typeHierarchyProvider"], true);
    let commands = json!(["pkl.syncProjects", "pkl.downloadPackage"]);
    assert_eq!(capabilities["executeCommandProvider"]["commands"], commands);
}

#[test]
fn an_extension_that_has_the_commands_keeps_them() {
    let setup = Setup {
        options: json!({
            "renderOpenFileCommandInDocs": true,
            "extendedClientCapabilities": { "actionableRuntimeNotifications": true },
        }),
        ..Setup::default()
    };
    let mut client = setup.start();
    assert_eq!(client.capabilities["executeCommandProvider"], Value::Null);
    let uri = client.open("main.pkl", "foo: String");
    let hover = client.at("textDocument/hover", &uri, 0, 6).to_string();
    assert!(hover.contains("command:pkl.open.file?"), "{hover}");
}

#[test]
fn columns_are_counted_in_what_the_editor_prefers() {
    let mut setup = Setup::default();
    setup.capabilities["general"]["positionEncodings"] = json!(["utf-16", "utf-8"]);
    let mut client = setup.start();
    assert_eq!(client.capabilities["positionEncoding"], "utf-8");
    let uri = client.open("main.pkl", "`é` = 1\nfoo = `é`");
    let links = client.at("textDocument/definition", &uri, 1, 8);
    assert_eq!(links[0]["targetSelectionRange"]["end"]["character"], 4);
}

#[test]
fn it_goes_on_after_code_that_leads_too_far() {
    let mut client = Setup::default().start();
    let mut text: String = (0..12_000)
        .map(|i| format!("p{i} = p{}\n", i + 1))
        .collect();
    text += "p12000 = 1";
    let uri = client.open("main.pkl", &text);
    let mut hover = |line| {
        let hover = client.at("textDocument/hover", &uri, line, 0);
        let text = hover["contents"]["value"].as_str().unwrap();
        text.lines().nth(1).unwrap().to_owned()
    };
    assert_eq!(hover(0), "p0: unknown");
    assert_eq!(hover(11_000), "p11000: Int");
}
