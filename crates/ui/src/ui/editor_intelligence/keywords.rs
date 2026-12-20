use lsp_types::CompletionItemKind;

#[derive(Clone, Copy)]
pub(super) struct KeywordHint {
    pub(super) keyword: &'static str,
    pub(super) kind: CompletionItemKind,
    pub(super) detail: &'static str,
    pub(super) description: &'static str,
}

pub(super) const RUST_KEYWORDS: &[KeywordHint] = &[
    KeywordHint {
        keyword: "fn",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Define a function or method.",
    },
    KeywordHint {
        keyword: "pub",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Expose an item publicly or within a restricted visibility scope.",
    },
    KeywordHint {
        keyword: "struct",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Define a product data type.",
    },
    KeywordHint {
        keyword: "enum",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Define a sum data type with variants.",
    },
    KeywordHint {
        keyword: "impl",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Implement inherent methods or a trait for a type.",
    },
    KeywordHint {
        keyword: "trait",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Define shared behavior across types.",
    },
    KeywordHint {
        keyword: "match",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Branch exhaustively on a value using pattern matching.",
    },
    KeywordHint {
        keyword: "let",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Bind a value to a local variable.",
    },
    KeywordHint {
        keyword: "mut",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Mark a binding or reference as mutable.",
    },
    KeywordHint {
        keyword: "const",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Define a compile-time constant item.",
    },
    KeywordHint {
        keyword: "async",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Define an asynchronous function or block returning a Future.",
    },
    KeywordHint {
        keyword: "await",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Suspend execution until a Future completes.",
    },
    KeywordHint {
        keyword: "return",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Return early from the enclosing function.",
    },
    KeywordHint {
        keyword: "use",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Bring a path into the current scope.",
    },
    KeywordHint {
        keyword: "mod",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Declare or define a module.",
    },
    KeywordHint {
        keyword: "where",
        kind: CompletionItemKind::KEYWORD,
        detail: "Rust keyword",
        description: "Specify trait bounds on generic parameters.",
    },
    KeywordHint {
        keyword: "Option",
        kind: CompletionItemKind::ENUM,
        detail: "std::option::Option",
        description: "Represents an optional value: `Some(T)` or `None`.",
    },
    KeywordHint {
        keyword: "Result",
        kind: CompletionItemKind::ENUM,
        detail: "std::result::Result",
        description: "Represents either success (`Ok(T)`) or failure (`Err(E)`).",
    },
    KeywordHint {
        keyword: "Some",
        kind: CompletionItemKind::ENUM_MEMBER,
        detail: "Option::Some",
        description: "Wraps a present value inside `Option`.",
    },
    KeywordHint {
        keyword: "None",
        kind: CompletionItemKind::ENUM_MEMBER,
        detail: "Option::None",
        description: "Represents the absence of a value in `Option`.",
    },
    KeywordHint {
        keyword: "Ok",
        kind: CompletionItemKind::ENUM_MEMBER,
        detail: "Result::Ok",
        description: "Contains the success value of a `Result`.",
    },
    KeywordHint {
        keyword: "Err",
        kind: CompletionItemKind::ENUM_MEMBER,
        detail: "Result::Err",
        description: "Contains the error value of a `Result`.",
    },
    KeywordHint {
        keyword: "Vec",
        kind: CompletionItemKind::STRUCT,
        detail: "std::vec::Vec",
        description: "Contiguous growable array type.",
    },
    KeywordHint {
        keyword: "String",
        kind: CompletionItemKind::STRUCT,
        detail: "std::string::String",
        description: "UTF-8 encoded, growable owned string.",
    },
];

pub(super) const JS_TS_KEYWORDS: &[KeywordHint] = &[
    KeywordHint {
        keyword: "function",
        kind: CompletionItemKind::KEYWORD,
        detail: "JS/TS keyword",
        description: "Declare a function.",
    },
    KeywordHint {
        keyword: "const",
        kind: CompletionItemKind::KEYWORD,
        detail: "JS/TS keyword",
        description: "Declare a block-scoped read-only binding.",
    },
    KeywordHint {
        keyword: "let",
        kind: CompletionItemKind::KEYWORD,
        detail: "JS/TS keyword",
        description: "Declare a mutable block-scoped variable.",
    },
    KeywordHint {
        keyword: "async",
        kind: CompletionItemKind::KEYWORD,
        detail: "JS/TS keyword",
        description: "Mark a function as asynchronous returning a Promise.",
    },
    KeywordHint {
        keyword: "await",
        kind: CompletionItemKind::KEYWORD,
        detail: "JS/TS keyword",
        description: "Wait for a Promise to settle.",
    },
    KeywordHint {
        keyword: "return",
        kind: CompletionItemKind::KEYWORD,
        detail: "JS/TS keyword",
        description: "Return a value from the current function.",
    },
    KeywordHint {
        keyword: "export",
        kind: CompletionItemKind::KEYWORD,
        detail: "JS/TS keyword",
        description: "Export bindings from the current module.",
    },
    KeywordHint {
        keyword: "import",
        kind: CompletionItemKind::KEYWORD,
        detail: "JS/TS keyword",
        description: "Import bindings from another module.",
    },
    KeywordHint {
        keyword: "interface",
        kind: CompletionItemKind::KEYWORD,
        detail: "TypeScript keyword",
        description: "Declare a structural object type contract.",
    },
    KeywordHint {
        keyword: "type",
        kind: CompletionItemKind::KEYWORD,
        detail: "TypeScript keyword",
        description: "Define a type alias.",
    },
    KeywordHint {
        keyword: "class",
        kind: CompletionItemKind::KEYWORD,
        detail: "JS/TS keyword",
        description: "Declare a class definition.",
    },
    KeywordHint {
        keyword: "switch",
        kind: CompletionItemKind::KEYWORD,
        detail: "JS/TS keyword",
        description: "Dispatch execution based on matching case clauses.",
    },
    KeywordHint {
        keyword: "Promise",
        kind: CompletionItemKind::CLASS,
        detail: "Built-in Promise",
        description: "Represents the eventual completion or failure of an async operation.",
    },
    KeywordHint {
        keyword: "console",
        kind: CompletionItemKind::VARIABLE,
        detail: "Global Console",
        description: "Provides access to debugging console logging methods.",
    },
];

pub(super) const PYTHON_KEYWORDS: &[KeywordHint] = &[
    KeywordHint {
        keyword: "def",
        kind: CompletionItemKind::KEYWORD,
        detail: "Python keyword",
        description: "Define a function or method.",
    },
    KeywordHint {
        keyword: "class",
        kind: CompletionItemKind::KEYWORD,
        detail: "Python keyword",
        description: "Define a class.",
    },
    KeywordHint {
        keyword: "async",
        kind: CompletionItemKind::KEYWORD,
        detail: "Python keyword",
        description: "Define a coroutine function or async context/loop.",
    },
    KeywordHint {
        keyword: "await",
        kind: CompletionItemKind::KEYWORD,
        detail: "Python keyword",
        description: "Suspend coroutine execution on an awaitable.",
    },
    KeywordHint {
        keyword: "return",
        kind: CompletionItemKind::KEYWORD,
        detail: "Python keyword",
        description: "Return a value from a function.",
    },
    KeywordHint {
        keyword: "import",
        kind: CompletionItemKind::KEYWORD,
        detail: "Python keyword",
        description: "Import a module or package.",
    },
    KeywordHint {
        keyword: "from",
        kind: CompletionItemKind::KEYWORD,
        detail: "Python keyword",
        description: "Import specific attributes from a module or delegate a generator.",
    },
    KeywordHint {
        keyword: "with",
        kind: CompletionItemKind::KEYWORD,
        detail: "Python keyword",
        description: "Enter a context manager block.",
    },
    KeywordHint {
        keyword: "try",
        kind: CompletionItemKind::KEYWORD,
        detail: "Python keyword",
        description: "Start an exception-handling block.",
    },
    KeywordHint {
        keyword: "except",
        kind: CompletionItemKind::KEYWORD,
        detail: "Python keyword",
        description: "Handle exceptions raised in a `try` block.",
    },
    KeywordHint {
        keyword: "finally",
        kind: CompletionItemKind::KEYWORD,
        detail: "Python keyword",
        description: "Execute cleanup code unconditionally after `try`.",
    },
    KeywordHint {
        keyword: "None",
        kind: CompletionItemKind::CONSTANT,
        detail: "Python built-in",
        description: "The sole value representing null / absence of a value.",
    },
    KeywordHint {
        keyword: "True",
        kind: CompletionItemKind::CONSTANT,
        detail: "Python built-in",
        description: "Boolean true literal.",
    },
    KeywordHint {
        keyword: "False",
        kind: CompletionItemKind::CONSTANT,
        detail: "Python built-in",
        description: "Boolean false literal.",
    },
];

pub(super) const GO_KEYWORDS: &[KeywordHint] = &[
    KeywordHint {
        keyword: "func",
        kind: CompletionItemKind::KEYWORD,
        detail: "Go keyword",
        description: "Declare a function or method.",
    },
    KeywordHint {
        keyword: "type",
        kind: CompletionItemKind::KEYWORD,
        detail: "Go keyword",
        description: "Declare a named type or alias.",
    },
    KeywordHint {
        keyword: "struct",
        kind: CompletionItemKind::KEYWORD,
        detail: "Go keyword",
        description: "Define a composite struct type.",
    },
    KeywordHint {
        keyword: "interface",
        kind: CompletionItemKind::KEYWORD,
        detail: "Go keyword",
        description: "Define a method set interface.",
    },
    KeywordHint {
        keyword: "defer",
        kind: CompletionItemKind::KEYWORD,
        detail: "Go keyword",
        description: "Schedule a function call to run when the surrounding function returns.",
    },
    KeywordHint {
        keyword: "select",
        kind: CompletionItemKind::KEYWORD,
        detail: "Go keyword",
        description: "Wait on multiple channel communication operations.",
    },
    KeywordHint {
        keyword: "range",
        kind: CompletionItemKind::KEYWORD,
        detail: "Go keyword",
        description: "Iterate over elements of a slice, map, string, or channel.",
    },
    KeywordHint {
        keyword: "return",
        kind: CompletionItemKind::KEYWORD,
        detail: "Go keyword",
        description: "Return from the current function.",
    },
    KeywordHint {
        keyword: "package",
        kind: CompletionItemKind::KEYWORD,
        detail: "Go keyword",
        description: "Declare the package name for this file.",
    },
    KeywordHint {
        keyword: "import",
        kind: CompletionItemKind::KEYWORD,
        detail: "Go keyword",
        description: "Import external or standard library packages.",
    },
    KeywordHint {
        keyword: "error",
        kind: CompletionItemKind::INTERFACE,
        detail: "Go built-in",
        description: "Built-in interface representing an error condition.",
    },
];

pub(super) const JSON_KEYWORDS: &[KeywordHint] = &[
    KeywordHint {
        keyword: "true",
        kind: CompletionItemKind::VALUE,
        detail: "JSON boolean",
        description: "Boolean true literal.",
    },
    KeywordHint {
        keyword: "false",
        kind: CompletionItemKind::VALUE,
        detail: "JSON boolean",
        description: "Boolean false literal.",
    },
    KeywordHint {
        keyword: "null",
        kind: CompletionItemKind::VALUE,
        detail: "JSON null",
        description: "Null literal value.",
    },
];

pub(super) const SHELL_KEYWORDS: &[KeywordHint] = &[
    KeywordHint {
        keyword: "export",
        kind: CompletionItemKind::KEYWORD,
        detail: "Shell built-in",
        description: "Export a variable to child processes.",
    },
    KeywordHint {
        keyword: "local",
        kind: CompletionItemKind::KEYWORD,
        detail: "Shell built-in",
        description: "Declare a function-scoped variable.",
    },
    KeywordHint {
        keyword: "function",
        kind: CompletionItemKind::KEYWORD,
        detail: "Shell keyword",
        description: "Declare a shell function.",
    },
    KeywordHint {
        keyword: "return",
        kind: CompletionItemKind::KEYWORD,
        detail: "Shell built-in",
        description: "Return from a shell function with an exit status.",
    },
    KeywordHint {
        keyword: "echo",
        kind: CompletionItemKind::FUNCTION,
        detail: "Shell built-in",
        description: "Write arguments to standard output.",
    },
];

pub(super) const SQL_KEYWORDS: &[KeywordHint] = &[
    KeywordHint {
        keyword: "SELECT",
        kind: CompletionItemKind::KEYWORD,
        detail: "SQL keyword",
        description: "Retrieve rows from one or more tables.",
    },
    KeywordHint {
        keyword: "FROM",
        kind: CompletionItemKind::KEYWORD,
        detail: "SQL keyword",
        description: "Specify source tables or views.",
    },
    KeywordHint {
        keyword: "WHERE",
        kind: CompletionItemKind::KEYWORD,
        detail: "SQL keyword",
        description: "Filter rows matching a predicate.",
    },
    KeywordHint {
        keyword: "JOIN",
        kind: CompletionItemKind::KEYWORD,
        detail: "SQL keyword",
        description: "Combine rows from two or more tables.",
    },
    KeywordHint {
        keyword: "GROUP BY",
        kind: CompletionItemKind::KEYWORD,
        detail: "SQL clause",
        description: "Group rows sharing common column values.",
    },
    KeywordHint {
        keyword: "ORDER BY",
        kind: CompletionItemKind::KEYWORD,
        detail: "SQL clause",
        description: "Sort query results by one or more expressions.",
    },
];

pub(super) fn language_keywords(language: &str) -> &'static [KeywordHint] {
    match language.to_ascii_lowercase().as_str() {
        "rust" | "rs" => RUST_KEYWORDS,
        "javascript" | "js" | "jsx" | "typescript" | "ts" | "tsx" | "vue" => JS_TS_KEYWORDS,
        "python" | "py" => PYTHON_KEYWORDS,
        "go" | "golang" => GO_KEYWORDS,
        "json" => JSON_KEYWORDS,
        "bash" | "sh" | "zsh" | "shell" => SHELL_KEYWORDS,
        "sql" => SQL_KEYWORDS,
        _ => &[],
    }
}
