use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

#[cfg(test)]
const PLACEHOLDER_NAMES: [&str; 6] = [
    "commit",
    "short_commit",
    "repo",
    "worktree",
    "branch",
    "file",
];

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct CustomCommand {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) program: String,
    pub(crate) args: String,
    #[serde(default)]
    pub(crate) confirm_before_run: bool,
}

impl CustomCommand {
    pub(crate) fn new_id() -> String {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        format!("{nanos}-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
    }

    pub(crate) fn empty() -> Self {
        Self {
            id: Self::new_id(),
            name: String::new(),
            program: String::new(),
            args: String::new(),
            confirm_before_run: false,
        }
    }

    pub(crate) fn command_preview(&self) -> String {
        let program = self.program.trim();
        let args = self.args.trim();
        if args.is_empty() {
            program.to_owned()
        } else {
            format!("{program} {args}")
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum TemplateError {
    UnterminatedQuote(char),
    DanglingEscape,
    UnclosedPlaceholder,
    UnexpectedBrace,
    UnknownPlaceholder(String),
    FileUnavailable,
    EmptyProgram,
}

impl TemplateError {
    pub(crate) fn message(&self) -> String {
        match self {
            Self::UnterminatedQuote(quote) => t!(
                "custom_command.error.unterminated_quote",
                quote = quote.to_string()
            )
            .to_string(),
            Self::DanglingEscape => t!("custom_command.error.dangling_escape").to_string(),
            Self::UnclosedPlaceholder => {
                t!("custom_command.error.unclosed_placeholder").to_string()
            }
            Self::UnexpectedBrace => t!("custom_command.error.unexpected_brace").to_string(),
            Self::UnknownPlaceholder(name) => {
                t!("custom_command.error.unknown_placeholder", name = name).to_string()
            }
            Self::FileUnavailable => t!("custom_command.error.file_unavailable").to_string(),
            Self::EmptyProgram => t!("custom_command.error.empty_program").to_string(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ArgumentPart {
    Literal(String),
    Placeholder(String),
}

pub(crate) struct CommandPlaceholders {
    values: [(String, Option<String>); 6],
}

impl CommandPlaceholders {
    pub(crate) fn new(
        commit: String,
        repo: String,
        worktree: String,
        branch: String,
        file: Option<String>,
    ) -> Self {
        let short_commit = commit.chars().take(8).collect();
        Self {
            values: [
                ("commit".into(), Some(commit)),
                ("short_commit".into(), Some(short_commit)),
                ("repo".into(), Some(repo)),
                ("worktree".into(), Some(worktree)),
                ("branch".into(), Some(branch)),
                ("file".into(), file),
            ],
        }
    }

    pub(crate) fn lookup(&self, name: &str) -> Result<String, TemplateError> {
        let Some((_, value)) = self.values.iter().find(|(key, _)| key == name) else {
            return Err(TemplateError::UnknownPlaceholder(name.to_string()));
        };
        value.clone().ok_or(TemplateError::FileUnavailable)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Quote {
    None,
    Single(char),
    Double(char),
}

/// Splits an argument template into tokens without invoking a shell. Quotes and
/// backslashes affect token boundaries; placeholders stay as distinct parts so
/// their values can never be re-tokenized.
pub(crate) fn tokenize(template: &str) -> Result<Vec<Vec<ArgumentPart>>, TemplateError> {
    let chars: Vec<char> = template.chars().collect();
    let mut tokens = Vec::new();
    let mut parts: Vec<ArgumentPart> = Vec::new();
    let mut literal = String::new();
    let mut started = false;
    let mut quote = Quote::None;
    let mut index = 0;

    let flush_literal = |literal: &mut String, parts: &mut Vec<ArgumentPart>| {
        if !literal.is_empty() {
            parts.push(ArgumentPart::Literal(std::mem::take(literal)));
        }
    };
    let finish_token = |literal: &mut String,
                        parts: &mut Vec<ArgumentPart>,
                        tokens: &mut Vec<Vec<ArgumentPart>>,
                        started: &mut bool| {
        flush_literal(literal, parts);
        if *started {
            tokens.push(std::mem::take(parts));
        }
        *started = false;
    };

    while index < chars.len() {
        let character = chars[index];
        match quote {
            Quote::Single(mark) => {
                if character == mark {
                    quote = Quote::None;
                    index += 1;
                    continue;
                }
            }
            Quote::Double(mark) => {
                if character == mark {
                    quote = Quote::None;
                    index += 1;
                    continue;
                }
                if character == '\\' {
                    let Some(next) = chars.get(index + 1) else {
                        return Err(TemplateError::DanglingEscape);
                    };
                    literal.push(*next);
                    started = true;
                    index += 2;
                    continue;
                }
            }
            Quote::None => match character {
                ' ' | '\t' | '\n' | '\r' => {
                    finish_token(&mut literal, &mut parts, &mut tokens, &mut started);
                    index += 1;
                    continue;
                }
                '\'' | '"' => {
                    quote = if character == '\'' {
                        Quote::Single(character)
                    } else {
                        Quote::Double(character)
                    };
                    started = true;
                    index += 1;
                    continue;
                }
                '\\' => {
                    let Some(next) = chars.get(index + 1) else {
                        return Err(TemplateError::DanglingEscape);
                    };
                    literal.push(*next);
                    started = true;
                    index += 2;
                    continue;
                }
                _ => {}
            },
        }

        match character {
            '{' if chars.get(index + 1) == Some(&'{') => {
                literal.push('{');
                started = true;
                index += 2;
            }
            '}' if chars.get(index + 1) == Some(&'}') => {
                literal.push('}');
                started = true;
                index += 2;
            }
            '{' => {
                flush_literal(&mut literal, &mut parts);
                let mut name = String::new();
                index += 1;
                let mut closed = false;
                while let Some(current) = chars.get(index) {
                    if *current == '}' {
                        closed = true;
                        index += 1;
                        break;
                    }
                    if current.is_whitespace() || matches!(current, '{' | '\'' | '"') {
                        return Err(TemplateError::UnclosedPlaceholder);
                    }
                    name.push(*current);
                    index += 1;
                }
                if !closed {
                    return Err(TemplateError::UnclosedPlaceholder);
                }
                parts.push(ArgumentPart::Placeholder(name));
                started = true;
            }
            '}' => return Err(TemplateError::UnexpectedBrace),
            other => {
                literal.push(other);
                started = true;
                index += 1;
            }
        }
    }

    if let Quote::Single(mark) | Quote::Double(mark) = quote {
        return Err(TemplateError::UnterminatedQuote(mark));
    }
    finish_token(&mut literal, &mut parts, &mut tokens, &mut started);
    Ok(tokens)
}

pub(crate) fn expand(
    tokens: Vec<Vec<ArgumentPart>>,
    placeholders: &CommandPlaceholders,
) -> Result<Vec<String>, TemplateError> {
    tokens
        .into_iter()
        .map(|parts| {
            let mut argument = String::new();
            for part in parts {
                match part {
                    ArgumentPart::Literal(literal) => argument.push_str(&literal),
                    ArgumentPart::Placeholder(name) => {
                        argument.push_str(&placeholders.lookup(&name)?);
                    }
                }
            }
            Ok(argument)
        })
        .collect()
}

pub(crate) fn parse_command(
    command: &CustomCommand,
    placeholders: &CommandPlaceholders,
) -> Result<Vec<String>, TemplateError> {
    if command.program.trim().is_empty() {
        return Err(TemplateError::EmptyProgram);
    }
    expand(tokenize(&command.args)?, placeholders)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placeholders(file: Option<&str>) -> CommandPlaceholders {
        CommandPlaceholders::new(
            "abcdef0123456789abcdef0123456789abcdef01".into(),
            "/repos/project".into(),
            "/repos/project/.worktrees/review".into(),
            "feature/review".into(),
            file.map(str::to_string),
        )
    }

    #[test]
    fn tokenizes_quotes_and_backslash_escapes() {
        let tokens = tokenize(r#"--msg "hello world" 'literal $HOME' plain\ space"#).unwrap();
        let args = expand(tokens, &placeholders(None)).unwrap();
        assert_eq!(
            args,
            ["--msg", "hello world", "literal $HOME", "plain space"]
        );
    }

    #[test]
    fn double_quotes_and_plain_text_share_one_token() {
        let tokens = tokenize(r#"pre"fix mid"post"#).unwrap();
        let args = expand(tokens, &placeholders(None)).unwrap();
        assert_eq!(args, ["prefix midpost"]);
    }

    #[test]
    fn empty_quotes_still_produce_an_argument() {
        let args = expand(tokenize(r#"flag "" ''"#).unwrap(), &placeholders(None)).unwrap();
        assert_eq!(args, ["flag", "", ""]);
    }

    #[test]
    fn rejects_unterminated_quotes_and_dangling_escapes() {
        assert_eq!(
            tokenize("\"unclosed").unwrap_err(),
            TemplateError::UnterminatedQuote('"')
        );
        assert_eq!(
            tokenize("'unclosed").unwrap_err(),
            TemplateError::UnterminatedQuote('\'')
        );
        assert_eq!(
            tokenize("trailing\\").unwrap_err(),
            TemplateError::DanglingEscape
        );
    }

    #[test]
    fn placeholder_values_remain_a_single_argument() {
        let hostile = "dir/with space;$(whoami) & 'quoted' `id` \"double\"";
        let tokens = tokenize("--path \"{file}\" --commit {commit}").unwrap();
        let args = expand(tokens, &placeholders(Some(hostile))).unwrap();
        assert_eq!(args.len(), 4);
        assert_eq!(args[1], hostile);
        assert_eq!(args[3], "abcdef0123456789abcdef0123456789abcdef01");
    }

    #[test]
    fn substitution_happens_after_tokenization() {
        let tokens = tokenize("{file}").unwrap();
        let args = expand(tokens, &placeholders(Some("two words\nthird"))).unwrap();
        assert_eq!(args, ["two words\nthird"]);
    }

    #[test]
    fn supports_literal_braces_and_escaped_braces() {
        let tokens = tokenize("{{commit}} \\{worktree\\} }} {short_commit}").unwrap();
        let args = expand(tokens, &placeholders(None)).unwrap();
        assert_eq!(args, ["{commit}", "{worktree}", "}", "abcdef01"]);
    }

    #[test]
    fn reports_unknown_and_unavailable_placeholders() {
        let tokens = tokenize("{unknown}").unwrap();
        assert_eq!(
            expand(tokens, &placeholders(None)).unwrap_err(),
            TemplateError::UnknownPlaceholder("unknown".into())
        );
        let tokens = tokenize("{file}").unwrap();
        assert_eq!(
            expand(tokens, &placeholders(None)).unwrap_err(),
            TemplateError::FileUnavailable
        );
    }

    #[test]
    fn rejects_unclosed_braces_and_stray_braces() {
        assert_eq!(
            tokenize("{commit").unwrap_err(),
            TemplateError::UnclosedPlaceholder
        );
        assert_eq!(
            tokenize("value}").unwrap_err(),
            TemplateError::UnexpectedBrace
        );
    }

    #[test]
    fn rejects_empty_program() {
        let command = CustomCommand {
            id: "id".into(),
            name: "Empty".into(),
            program: "  ".into(),
            args: String::new(),
            confirm_before_run: false,
        };
        assert_eq!(
            parse_command(&command, &placeholders(None)).unwrap_err(),
            TemplateError::EmptyProgram
        );
    }

    #[test]
    fn confirm_before_run_defaults_to_false_in_legacy_json_and_previews_command() {
        let legacy: CustomCommand = serde_json::from_str(
            r#"{"id":"1","name":"Deploy","program":"./deploy.sh","args":"--prod {short_commit}"}"#,
        )
        .expect("legacy JSON without confirm_before_run should deserialize");
        assert!(!legacy.confirm_before_run);
        assert_eq!(
            legacy.command_preview(),
            "./deploy.sh --prod {short_commit}"
        );

        let confirmed = CustomCommand {
            confirm_before_run: true,
            args: "  ".into(),
            ..legacy
        };
        assert_eq!(confirmed.command_preview(), "./deploy.sh");
        let json = serde_json::to_string(&confirmed).unwrap();
        let roundtrip: CustomCommand = serde_json::from_str(&json).unwrap();
        assert!(roundtrip.confirm_before_run);
    }

    #[test]
    fn known_placeholder_names_are_stable() {
        for name in PLACEHOLDER_NAMES {
            assert!(placeholders(None).lookup(name).is_ok() || name == "file");
        }
    }
}
