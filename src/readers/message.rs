//! What is said to an external reader and what it answers, as MessagePack: an array of a code and
//! a map of fields. Pkl specifies this as its "message passing API".

use serde::{Deserialize, Serialize};

use crate::workspace::{Element, ReaderKind, Spec};

/// The code of the message that asks a reader to stop.
const CLOSE: u8 = 0x32;

/// Readers serve any number of evaluators. This server is one to them.
const EVALUATOR: i64 = 1;

pub enum Question<'a> {
    /// What the reader can do for a scheme.
    Spec(ReaderKind, &'a str),
    /// The text of the module at a URI.
    Read(&'a str),
    /// What there is at a URI, which is that of a directory or stands for the whole scheme.
    List(&'a str),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Fields<'a> {
    request_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    evaluator_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scheme: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    uri: Option<&'a str>,
}

impl Question<'_> {
    pub fn encode(&self, request_id: i64) -> Vec<u8> {
        let (code, scheme, uri) = match *self {
            Self::Read(uri) => (0x28, None, Some(uri)),
            Self::List(uri) => (0x2C, None, Some(uri)),
            Self::Spec(ReaderKind::Module, scheme) => (0x2E, Some(scheme), None),
            Self::Spec(ReaderKind::Resource, scheme) => (0x30, Some(scheme), None),
        };
        let fields = Fields {
            request_id,
            evaluator_id: uri.map(|_| EVALUATOR),
            scheme,
            uri,
        };
        encode(&(code, fields))
    }
}

pub fn close() -> Vec<u8> {
    #[derive(Serialize)]
    struct Nothing {}
    encode(&(CLOSE, Nothing {}))
}

fn encode(message: &(u8, impl Serialize)) -> Vec<u8> {
    rmp_serde::to_vec_named(message).expect("numbers and strings can be encoded")
}

/// The fields of any answer. Its code says nothing that the question does not.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Answer {
    pub request_id: i64,
    pub spec: Option<Spec>,
    pub contents: Option<String>,
    pub path_elements: Option<Vec<Element>>,
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_is_a_code_and_the_fields_that_it_has() {
        let mut expected = vec![0x92, 0x28, 0x83];
        for (name, value) in [("requestId", 7), ("evaluatorId", 1)] {
            expected.push(0xA0 | u8::try_from(name.len()).unwrap());
            expected.extend(name.bytes());
            expected.push(value);
        }
        expected.extend(b"\xA3uri\xA3a:b");
        assert_eq!(Question::Read("a:b").encode(7), expected);
        assert_eq!(close(), [0x92, 0x32, 0x80]);
    }

    #[test]
    fn fields_that_an_answer_lacks_or_that_no_one_knows_are_no_mistake() {
        let answer = b"\x92\x2F\x82\xA9requestId\x07\xA4spec\x82\xA6scheme\xA1a\xABisGlobbable\xC3";
        let (_, answer): (u8, Answer) = rmp_serde::from_slice(answer).unwrap();
        assert_eq!(answer.request_id, 7);
        assert_eq!(
            answer.spec,
            Some(Spec {
                has_hierarchical_uris: false,
                is_globbable: true
            })
        );
        assert!(answer.contents.is_none() && answer.error.is_none());
    }
}
