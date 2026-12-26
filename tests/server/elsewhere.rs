//! Modules from the web, of which the server tells when they cannot be had.

use serde_json::Value;

use crate::client::Setup;

#[test]
fn an_answer_waits_for_a_module_from_the_web() {
    let mut client = Setup::default().start();
    // Nothing listens there, so the news comes at once.
    let uri = client.open(
        "main.pkl",
        "import \"https://localhost:1/a.pkl\"\n\nfoo = a.bar",
    );
    let links = client.at("textDocument/definition", &uri, 0, 12);
    assert!(
        links == Value::Null || links.as_array().is_some_and(Vec::is_empty),
        "{links}"
    );
    let mut problems = client.problems(&uri);
    while !problems
        .iter()
        .any(|problem| problem.contains("Cannot resolve"))
    {
        problems = client.problems(&uri);
    }
}
