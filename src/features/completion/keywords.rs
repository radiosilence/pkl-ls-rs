//! Words of the language, with what usually follows them.

use lsp_types::{CompletionItem, CompletionItemKind};

use super::items::{Items, Rank};

struct Keyword {
    label: &'static str,
    code: &'static str,
    detail: &'static str,
}

const fn keyword(label: &'static str, code: &'static str, detail: &'static str) -> Keyword {
    Keyword {
        label,
        code,
        detail,
    }
}

const EXPR: &[Keyword] = &[
    keyword("false", "false", "Boolean"),
    keyword("if", "if ($1) $2 else $3", "If-then-else"),
    keyword("import", "import(\"$1\")", "Import expression"),
    keyword("import*", "import*(\"$1\")", "Import glob"),
    keyword("let", "let ($1 = $2) $3", "Let variable"),
    keyword("module", "module", "This module"),
    keyword("new", "new $1 {}", "New object"),
    keyword("null", "null", "Null"),
    keyword("outer", "outer", "The surrounding object"),
    keyword("read", "read($1)", "Read expression"),
    keyword("read?", "read?($1)", "Read or null"),
    keyword("read*", "read*($1)", "Read glob"),
    keyword("super", "super", "The parent's members"),
    keyword("this", "this", "This object"),
    keyword("throw", "throw($1)", "Throw"),
    keyword("trace", "trace($1)", "Trace"),
    keyword("true", "true", "Boolean"),
];

const INFIX: &[Keyword] = &[
    keyword("as", "as ", "Type cast"),
    keyword("else", "else ", "Else clause"),
    keyword("is", "is ", "Type check"),
];

const TYPE: &[Keyword] = &[
    keyword("module", "module", "The type of this module"),
    keyword("nothing", "nothing", "The type of no value"),
    keyword("unknown", "unknown", "The type of any value"),
];

const OBJECT: &[Keyword] = &[
    keyword("for", "for ($1 in $2) {\n  $3\n}", "For generator"),
    keyword("function", "local function $1($2) = $3", "Method"),
    keyword("local", "local ", "Modifier"),
    keyword("when", "when ($1) {\n  $2\n}", "When generator"),
];

/// What can come after `local` in an object, where it is not a property.
const LOCAL_IN_OBJECT: &[Keyword] = &[keyword("function", "function $1($2) = $3", "Method")];

/// What both a module and a class can define.
const MEMBER: &[Keyword] = &[
    keyword("abstract", "abstract ", "Modifier"),
    keyword("const", "const ", "Modifier"),
    keyword("fixed", "fixed ", "Modifier"),
    keyword("function", "function $1($2) = $3", "Method"),
    keyword("hidden", "hidden ", "Modifier"),
    keyword("local", "local ", "Modifier"),
];

const MODULE: &[Keyword] = &[
    keyword("class", "class ", "Class"),
    keyword("open", "open ", "Modifier"),
    keyword("typealias", "typealias ", "Type alias"),
];

/// What comes before a module's members.
const HEADER: &[Keyword] = &[
    keyword("amends", "amends \"$1\"", "Amends clause"),
    keyword("extends", "extends \"$1\"", "Extends clause"),
    keyword("module", "module ", "Module clause"),
];

const IMPORT: &[Keyword] = &[
    keyword("import", "import \"$1\"", "Import clause"),
    keyword("import*", "import* \"$1\" as $2", "Import glob"),
];

pub(super) fn is_modifier(word: &str) -> bool {
    matches!(
        word,
        "abstract" | "const" | "external" | "fixed" | "hidden" | "local" | "open"
    )
}

/// Which keywords can start a member where there are some already.
#[derive(Clone, Copy)]
pub(super) struct Preceding {
    pub has_header: bool,
    pub has_members: bool,
}

impl Items<'_, '_> {
    pub fn add_expr_keywords(&mut self) {
        self.add_keywords(EXPR);
    }

    pub fn add_infix_keywords(&mut self) {
        self.add_keywords(INFIX);
    }

    pub fn add_type_keywords(&mut self) {
        self.add_keywords(TYPE);
    }

    pub fn add_object_keywords(&mut self, is_local: bool) {
        self.add_keywords(if is_local { LOCAL_IN_OBJECT } else { OBJECT });
    }

    pub fn add_class_keywords(&mut self) {
        self.add_keywords(MEMBER);
    }

    pub fn add_module_keywords(&mut self, preceding: Preceding) {
        self.add_keywords(MEMBER);
        self.add_keywords(MODULE);
        if !preceding.has_members {
            self.add_keywords(IMPORT);
            if !preceding.has_header {
                self.add_keywords(HEADER);
            }
        }
    }

    fn add_keywords(&mut self, keywords: &[Keyword]) {
        for keyword in keywords {
            let item = CompletionItem {
                label: keyword.label.into(),
                kind: Some(CompletionItemKind::KEYWORD),
                detail: Some(keyword.detail.into()),
                ..CompletionItem::default()
            };
            self.push(Rank::Keyword, self.with_code(item, keyword.code));
        }
    }
}
