//! Syntax colours. Each language is a row in a table, and one small scanner reads them all.
//! The scanner works a line at a time, so typing only recolours what is on screen.

use std::{ops::Range, path::Path};

use crate::document::Document;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Plain,
    Comment,
    Text,
    Number,
    Keyword,
    Type,
    Function,
    Constant,
    Attribute,
    Punctuation,
}

/// What a line starts inside of, carried over from the line before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Normal,
    /// Inside a block comment, with its nesting depth.
    Comment(u8),
    /// Inside a multi-line string, by its index in `Language::long_quotes`.
    Text(u8),
    /// Inside a Rust raw string that ends with this many `#`.
    Raw(u8),
    /// Inside a Markdown code block.
    Fence,
}

pub struct Language {
    pub name: &'static str,
    extensions: &'static [&'static str],
    pub line_comment: Option<&'static str>,
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static str,
    /// Quotes that can span several lines.
    long_quotes: &'static [&'static str],
    keywords: &'static str,
    constants: &'static str,
}

const PLAIN: Language = Language {
    name: "Plain text",
    extensions: &["txt", "log"],
    line_comment: None,
    block_comment: None,
    quotes: "",
    long_quotes: &[],
    keywords: "",
    constants: "",
};

const C_LIKE: Language = Language {
    line_comment: Some("//"),
    block_comment: Some(("/*", "*/")),
    quotes: "\"'",
    ..PLAIN
};

const SCRIPT_KEYWORDS: &str = "as async await break case catch class const continue debugger \
    default delete do else enum export extends finally for from function get if implements import \
    in instanceof interface let new of return set static super switch throw try type typeof var \
    void while yield abstract declare keyof namespace private protected public readonly satisfies";
const C_KEYWORDS: &str = "auto break case const continue default do else enum extern for goto if \
    inline register return sizeof static struct switch typedef union volatile while class delete \
    explicit friend mutable namespace new noexcept operator override private protected public \
    template this throw try catch typename using virtual constexpr concept requires co_await \
    char double float int long short signed unsigned void bool auto";

static LANGUAGES: &[Language] = &[
    PLAIN,
    Language {
        name: "Rust",
        extensions: &["rs"],
        quotes: "",
        long_quotes: &["\""],
        keywords: "as async await break const continue crate dyn else enum extern fn for if impl in \
            let loop match mod move mut pub ref return self Self static struct super trait type \
            unsafe use where while union",
        constants: "true false None Some Ok Err",
        ..C_LIKE
    },
    Language {
        name: "JavaScript",
        extensions: &["js", "jsx", "mjs", "cjs"],
        long_quotes: &["`"],
        keywords: SCRIPT_KEYWORDS,
        constants: "true false null undefined this NaN Infinity",
        ..C_LIKE
    },
    Language {
        name: "TypeScript",
        extensions: &["ts", "tsx", "mts", "cts"],
        long_quotes: &["`"],
        keywords: SCRIPT_KEYWORDS,
        constants: "true false null undefined this NaN Infinity string number boolean any unknown \
            never object",
        ..C_LIKE
    },
    Language {
        name: "Python",
        extensions: &["py", "pyi", "pyw"],
        line_comment: Some("#"),
        quotes: "\"'",
        long_quotes: &["\"\"\"", "'''"],
        keywords: "and as assert async await break class continue def del elif else except finally \
            for from global if import in is lambda match case nonlocal not or pass raise return \
            try while with yield",
        constants: "True False None self cls",
        ..PLAIN
    },
    Language {
        name: "C",
        extensions: &["c", "h"],
        keywords: C_KEYWORDS,
        constants: "true false NULL nullptr",
        ..C_LIKE
    },
    Language {
        name: "C++",
        extensions: &["cpp", "cc", "cxx", "hpp", "hh", "ino"],
        keywords: C_KEYWORDS,
        constants: "true false NULL nullptr",
        ..C_LIKE
    },
    Language {
        name: "C#",
        extensions: &["cs"],
        keywords: "abstract as async await base break case catch class const continue default \
            delegate do else enum event explicit extern finally fixed for foreach get goto if \
            implicit in interface internal is lock namespace new operator out override params \
            private protected public readonly record ref return sealed set sizeof static struct \
            switch throw try typeof unchecked unsafe using var virtual void volatile while yield \
            bool byte char decimal double float int long object short string uint ulong",
        constants: "true false null this",
        ..C_LIKE
    },
    Language {
        name: "Java",
        extensions: &["java"],
        long_quotes: &["\"\"\""],
        keywords: "abstract assert break case catch class const continue default do else enum \
            extends final finally for if implements import instanceof interface native new package \
            private protected public record return sealed static strictfp super switch \
            synchronized throw throws transient try var void volatile while yield boolean byte \
            char double float int long short",
        constants: "true false null this",
        ..C_LIKE
    },
    Language {
        name: "Kotlin",
        extensions: &["kt", "kts"],
        long_quotes: &["\"\"\""],
        keywords: "abstract as break by catch class companion const continue data do else enum \
            final finally for fun if import in interface internal is lateinit object open \
            operator out override package private protected public return sealed super suspend \
            throw try typealias val var when where while",
        constants: "true false null this it",
        ..C_LIKE
    },
    Language {
        name: "Swift",
        extensions: &["swift"],
        quotes: "\"",
        long_quotes: &["\"\"\""],
        keywords: "actor any as associatedtype async await break case catch class continue default \
            defer deinit do else enum extension fallthrough fileprivate final for func get guard \
            if import in indirect init inout internal is lazy let mutating nonisolated open \
            operator override private protocol public repeat required rethrows return set some \
            static struct subscript super switch throw throws try typealias unowned var weak \
            where while",
        constants: "true false nil self Self",
        ..C_LIKE
    },
    Language {
        name: "Dart",
        extensions: &["dart"],
        long_quotes: &["\"\"\"", "'''"],
        keywords: "abstract as assert async await base break case catch class const continue \
            covariant default deferred do dynamic else enum export extends extension external \
            factory final finally for get if implements import in interface is late library mixin \
            new on operator part required rethrow return sealed set show static super switch sync \
            throw try typedef var void when while with yield bool double int num",
        constants: "true false null this",
        ..C_LIKE
    },
    Language {
        name: "Go",
        extensions: &["go"],
        long_quotes: &["`"],
        keywords: "break case chan const continue default defer else fallthrough for func go goto \
            if import interface map package range return select struct switch type var bool byte \
            complex64 complex128 error float32 float64 int int8 int16 int32 int64 rune string \
            uint uint8 uint16 uint32 uint64 uintptr any",
        constants: "true false nil iota",
        ..C_LIKE
    },
    Language {
        name: "PHP",
        extensions: &["php", "phtml"],
        keywords: "abstract and as break case catch class clone const continue declare default do \
            echo else elseif extends final finally fn for foreach function global if implements \
            include instanceof interface match namespace new or private protected public readonly \
            require require_once return static switch throw trait try use var while yield",
        constants: "true false null this self parent",
        ..C_LIKE
    },
    Language {
        name: "Ruby",
        extensions: &["rb", "rake"],
        line_comment: Some("#"),
        quotes: "\"'`",
        keywords: "alias and begin break case class def defined do else elsif end ensure for if in \
            module next not or redo rescue retry return super then undef unless until when while \
            yield require attr_accessor attr_reader",
        constants: "true false nil self",
        ..PLAIN
    },
    Language {
        name: "Lua",
        extensions: &["lua"],
        line_comment: Some("--"),
        block_comment: Some(("--[[", "]]")),
        quotes: "\"'",
        keywords: "and break do else elseif end for function goto if in local not or repeat return \
            then until while",
        constants: "true false nil self",
        ..PLAIN
    },
    Language {
        name: "Shell",
        extensions: &["sh", "bash", "zsh", "fish"],
        line_comment: Some("#"),
        long_quotes: &["\"", "'"],
        keywords: "if then else elif fi for while until do done case esac in function return exit \
            local export set unset source alias cd echo",
        constants: "true false",
        ..PLAIN
    },
    Language {
        name: "PowerShell",
        extensions: &["ps1", "psm1"],
        line_comment: Some("#"),
        block_comment: Some(("<#", "#>")),
        long_quotes: &["\"", "'"],
        keywords: "begin break catch class continue data do else elseif end enum exit filter \
            finally for foreach function if in param process return switch throw trap try until \
            using while",
        ..PLAIN
    },
    Language {
        name: "SQL",
        extensions: &["sql"],
        line_comment: Some("--"),
        long_quotes: &["'"],
        quotes: "\"",
        keywords: "select from where insert into values update set delete create table drop alter \
            add index view join left right inner outer full on as and or not in is like between \
            group by order having limit offset union all distinct primary key foreign references \
            default unique constraint begin commit rollback case when then else end with exists \
            SELECT FROM WHERE INSERT INTO VALUES UPDATE SET DELETE CREATE TABLE DROP ALTER ADD \
            INDEX VIEW JOIN LEFT RIGHT INNER OUTER FULL ON AS AND OR NOT IN IS LIKE BETWEEN GROUP \
            BY ORDER HAVING LIMIT OFFSET UNION ALL DISTINCT PRIMARY KEY FOREIGN REFERENCES DEFAULT \
            UNIQUE CONSTRAINT BEGIN COMMIT ROLLBACK CASE WHEN THEN ELSE END WITH EXISTS",
        constants: "null true false NULL TRUE FALSE",
        block_comment: Some(("/*", "*/")),
    },
    Language {
        name: "JSON",
        extensions: &["json", "jsonc", "webmanifest"],
        quotes: "\"",
        constants: "true false null",
        ..C_LIKE
    },
    Language {
        name: "TOML",
        extensions: &["toml", "lock"],
        line_comment: Some("#"),
        quotes: "\"'",
        long_quotes: &["\"\"\"", "'''"],
        constants: "true false",
        ..PLAIN
    },
    Language {
        name: "YAML",
        extensions: &["yaml", "yml"],
        line_comment: Some("#"),
        quotes: "\"'",
        constants: "true false null yes no on off",
        ..PLAIN
    },
    Language {
        name: "Config",
        extensions: &[
            "ini",
            "cfg",
            "conf",
            "env",
            "properties",
            "gitignore",
            "editorconfig",
        ],
        line_comment: Some("#"),
        quotes: "\"",
        constants: "true false",
        ..PLAIN
    },
    Language {
        name: "CSS",
        extensions: &["css", "scss", "less"],
        line_comment: None,
        keywords: "important media import supports keyframes from to and not root hover focus \
            active before after",
        constants: "auto none inherit initial unset block flex grid inline absolute relative fixed \
            sticky hidden visible solid center",
        ..C_LIKE
    },
    Language {
        name: "HTML",
        extensions: &["html", "htm", "xml", "svg", "vue", "svelte", "xaml"],
        block_comment: Some(("<!--", "-->")),
        long_quotes: &["\""],
        ..PLAIN
    },
    Language {
        name: "Markdown",
        extensions: &["md", "markdown"],
        ..PLAIN
    },
];

pub fn language_for(path: Option<&Path>) -> &'static Language {
    let Some(path) = path else {
        return &LANGUAGES[0];
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    // Names such as `.gitignore` have no extension of their own.
    let extension = name.rsplit('.').next().unwrap_or_default();
    let extension = match name.as_str() {
        "dockerfile" | "makefile" => "sh",
        _ => extension,
    };
    LANGUAGES
        .iter()
        .find(|language| language.extensions.contains(&extension))
        .unwrap_or(&LANGUAGES[0])
}

/// Colours for one document, remembering the state at the start of each line.
pub struct Highlighter {
    pub language: &'static Language,
    states: Vec<State>,
}

/// Very long lines (usually generated files) are left plain to keep scrolling smooth.
const LONGEST_LINE: usize = 10_000;

impl Highlighter {
    pub fn new(language: &'static Language) -> Self {
        Self {
            language,
            states: vec![State::Normal],
        }
    }

    pub fn changed_from(&mut self, line: usize) {
        self.states.truncate(line + 1);
    }

    /// Reads ahead to `line`, scanning at most `budget` lines. Returns whether it got there.
    pub fn read_to(&mut self, document: &Document, line: usize, budget: usize) -> bool {
        let last = line.min(document.line_count() - 1);
        let stop = last.min(self.states.len() - 1 + budget);
        while self.states.len() <= stop {
            let at = self.states.len() - 1;
            let (_, next) = self.scan(document, at);
            self.states.push(next);
        }
        self.states.len() > last
    }

    pub fn spans(&self, document: &Document, line: usize) -> Vec<(Range<usize>, Token)> {
        self.scan(document, line).0
    }

    fn scan(&self, document: &Document, line: usize) -> (Vec<(Range<usize>, Token)>, State) {
        let state = self.states.get(line).copied().unwrap_or(State::Normal);
        let slice = document.line(line);
        if slice.len_bytes() > LONGEST_LINE {
            return (Vec::new(), state);
        }
        match slice.as_str() {
            Some(text) => scan_line(self.language, state, text),
            None => scan_line(self.language, state, &slice.to_string()),
        }
    }
}

struct Scanner<'a> {
    language: &'a Language,
    text: &'a str,
    at: usize,
    spans: Vec<(Range<usize>, Token)>,
}

/// Splits a line into coloured spans and returns the state the next line starts in.
fn scan_line(language: &Language, state: State, text: &str) -> (Vec<(Range<usize>, Token)>, State) {
    let mut scanner = Scanner {
        language,
        text,
        at: 0,
        spans: Vec::new(),
    };
    let state = match language.name {
        "Plain text" => State::Normal,
        "Markdown" => scanner.markdown(state),
        _ => scanner.code(state),
    };
    (scanner.spans, state)
}

impl Scanner<'_> {
    fn rest(&self) -> &str {
        &self.text[self.at..]
    }

    fn push(&mut self, length: usize, token: Token) {
        let end = self.at + length;
        match self.spans.last_mut() {
            Some((range, last)) if range.end == self.at && *last == token => range.end = end,
            _ if length > 0 && token != Token::Plain => self.spans.push((self.at..end, token)),
            _ => {}
        }
        self.at = end;
    }

    fn word_length(&self) -> usize {
        self.rest()
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(self.rest().len())
    }

    fn code(&mut self, state: State) -> State {
        let mut state = state;
        loop {
            state = match state {
                State::Comment(depth) => self.block_comment(depth),
                State::Text(index) => self.string(
                    self.language.long_quotes[index as usize],
                    State::Text(index),
                ),
                State::Raw(hashes) => self.raw_string(hashes),
                State::Normal | State::Fence => {
                    if self.at >= self.text.len() {
                        return State::Normal;
                    }
                    self.next_token()
                }
            };
            if self.at >= self.text.len() {
                return state;
            }
        }
    }

    fn block_comment(&mut self, depth: u8) -> State {
        let Some((open, close)) = self.language.block_comment else {
            return State::Normal;
        };
        let nests = self.language.name == "Rust";
        let rest = self.rest();
        let mut depth = depth;
        let mut length = 0;
        while length < rest.len() {
            let here = &rest[length..];
            if here.starts_with(close) {
                length += close.len();
                depth -= 1;
                if depth == 0 {
                    self.push(length, Token::Comment);
                    return State::Normal;
                }
            } else if nests && here.starts_with(open) {
                length += open.len();
                depth = depth.saturating_add(1);
            } else {
                length += here.chars().next().map_or(1, char::len_utf8);
            }
        }
        self.push(length, Token::Comment);
        State::Comment(depth)
    }

    /// Reads up to the closing quote. `unfinished` is the state if the line ends first.
    fn string(&mut self, quote: &str, unfinished: State) -> State {
        let rest = self.rest();
        let mut length = 0;
        while length < rest.len() {
            let here = &rest[length..];
            if here.starts_with(quote) {
                self.push(length + quote.len(), Token::Text);
                return State::Normal;
            }
            if here.starts_with('\\') {
                length += 1;
            }
            length += rest[length..].chars().next().map_or(0, char::len_utf8);
        }
        self.push(rest.len(), Token::Text);
        unfinished
    }

    fn raw_string(&mut self, hashes: u8) -> State {
        let close = format!("\"{}", "#".repeat(hashes as usize));
        match self.rest().find(&close) {
            Some(end) => {
                self.push(end + close.len(), Token::Text);
                State::Normal
            }
            None => {
                self.push(self.rest().len(), Token::Text);
                State::Raw(hashes)
            }
        }
    }

    fn next_token(&mut self) -> State {
        let language = self.language;
        let rest = self.rest();
        let first = rest.chars().next().unwrap_or(' ');
        if let Some((open, _)) = language.block_comment
            && rest.starts_with(open)
        {
            self.push(open.len(), Token::Comment);
            return self.block_comment(1);
        }
        if language
            .line_comment
            .is_some_and(|marker| rest.starts_with(marker) && self.comment_allowed(marker))
        {
            self.push(rest.len(), Token::Comment);
            return State::Normal;
        }
        if language.name == "Rust"
            && let Some(hashes) = raw_string_start(rest)
        {
            let prefix = rest.find('"').unwrap_or(0) + 1;
            self.push(prefix, Token::Text);
            return self.raw_string(hashes);
        }
        for (index, quote) in language.long_quotes.iter().enumerate() {
            if rest.starts_with(quote) {
                self.push(quote.len(), Token::Text);
                return self.string(quote, State::Text(index as u8));
            }
        }
        if language.quotes.contains(first) {
            let start = self.at;
            let spans = self.spans.len();
            self.push(1, Token::Text);
            let state = self.string(&first.to_string(), State::Normal);
            let key = self.rest().trim_start().starts_with(':') && language.name == "JSON";
            if key {
                self.spans.truncate(spans);
                self.spans.push((start..self.at, Token::Attribute));
            }
            return state;
        }
        if language.name == "Rust" && first == '\'' {
            self.rust_quote();
        } else if first.is_ascii_digit() {
            self.number();
        } else if first.is_alphabetic() || first == '_' {
            self.word();
        } else {
            self.symbol(first);
        }
        State::Normal
    }

    /// In shells and YAML, `#` in the middle of a word isn't a comment.
    fn comment_allowed(&self, marker: &str) -> bool {
        marker != "#"
            || self.text[..self.at]
                .chars()
                .next_back()
                .is_none_or(|before| before.is_whitespace() || ";)]},\"'".contains(before))
            || self.language.name == "Python"
    }

    /// A quote in Rust starts either a character like 'a' or a lifetime like 'a.
    fn rust_quote(&mut self) {
        let rest = self.rest();
        let mut chars = rest.char_indices().skip(1);
        let length = match chars.next() {
            // Skip the escaped character, which may itself be a quote.
            Some((_, '\\')) => chars
                .nth(1)
                .and_then(|(from, _)| rest[from..].find('\'').map(|end| from + end + 1)),
            Some(_) => chars.next().filter(|(_, c)| *c == '\'').map(|(i, _)| i + 1),
            None => None,
        };
        match length {
            Some(length) => self.push(length, Token::Text),
            None => {
                let name = self.rest()[1..]
                    .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .unwrap_or(self.rest().len() - 1);
                self.push(1 + name, Token::Attribute);
            }
        }
    }

    fn number(&mut self) {
        let bytes = self.rest().as_bytes();
        let mut length = 0;
        while length < bytes.len() {
            let c = bytes[length];
            let decimal_point = c == b'.' && bytes.get(length + 1).is_some_and(u8::is_ascii_digit);
            if !(c.is_ascii_alphanumeric() || c == b'_' || decimal_point) {
                break;
            }
            length += 1;
        }
        self.push(length, Token::Number);
    }

    fn word(&mut self) {
        let length = self.word_length();
        let word = &self.rest()[..length];
        let after = &self.rest()[length..];
        let before = self.text[..self.at].trim_end();
        let in_list = |list: &str| list.split_ascii_whitespace().any(|entry| entry == word);
        let name = self.language.name;
        let is_key = match name {
            "TOML" | "Config" => {
                after.trim_start().starts_with(['=', '.', ']']) && !before.contains('=')
            }
            "YAML" | "CSS" => after
                .trim_start_matches(|c: char| c == '-' || c.is_alphanumeric())
                .trim_start()
                .starts_with(':'),
            "HTML" => after.trim_start().starts_with('='),
            _ => false,
        };
        let token = if is_key {
            Token::Attribute
        } else if name == "HTML" {
            if before.ends_with('<') || before.ends_with("</") {
                Token::Keyword
            } else {
                Token::Plain
            }
        } else if in_list(self.language.keywords) && !before.ends_with('.') {
            Token::Keyword
        } else if in_list(self.language.constants) {
            Token::Constant
        } else if after.starts_with('(') || (name == "Rust" && after.starts_with("!")) {
            Token::Function
        } else if self.language.keywords.is_empty() {
            Token::Plain
        } else if word.len() > 1
            && word
                .chars()
                .all(|c| c.is_uppercase() || c == '_' || c.is_ascii_digit())
        {
            Token::Constant
        } else if word.starts_with(char::is_uppercase)
            || (name == "Rust" && is_rust_primitive(word))
        {
            Token::Type
        } else {
            Token::Plain
        };
        self.push(length, token);
    }

    fn symbol(&mut self, first: char) {
        let name = self.language.name;
        // Attributes such as #[derive] and decorators such as @cached.
        if name == "Rust" && first == '#' && self.rest().contains('[') {
            let end = self
                .rest()
                .find(']')
                .map_or(self.rest().len(), |end| end + 1);
            self.push(end, Token::Attribute);
        } else if first == '@' || (first == '$' && matches!(name, "PHP" | "Shell" | "PowerShell")) {
            self.at += 1;
            let length = self.word_length();
            self.at -= 1;
            self.push(1 + length, Token::Attribute);
        } else if first.is_whitespace() {
            self.push(first.len_utf8(), Token::Plain);
        } else {
            self.push(first.len_utf8(), Token::Punctuation);
        }
    }

    fn markdown(&mut self, state: State) -> State {
        let fence = self.text.trim_start().starts_with("```");
        if fence || state == State::Fence {
            let token = if fence { Token::Comment } else { Token::Text };
            self.push(self.text.len(), token);
            return if fence == (state == State::Fence) {
                State::Normal
            } else {
                State::Fence
            };
        }
        let trimmed = self.text.trim_start();
        if trimmed.starts_with('#') {
            self.push(self.text.len(), Token::Keyword);
        } else if trimmed.starts_with('>') {
            self.push(self.text.len(), Token::Comment);
        }
        while self.at < self.text.len() {
            let rest = self.rest();
            let marked = [
                ("`", Token::Text),
                ("**", Token::Constant),
                ("[", Token::Function),
            ]
            .into_iter()
            .find(|(mark, _)| rest.starts_with(mark));
            let Some((mark, token)) = marked else {
                let length = rest.chars().next().map_or(1, char::len_utf8);
                self.push(length, Token::Plain);
                continue;
            };
            let close = if mark == "[" { "]" } else { mark };
            match rest[mark.len()..].find(close) {
                Some(end) => self.push(mark.len() + end + close.len(), token),
                None => self.push(mark.len(), Token::Plain),
            }
        }
        State::Normal
    }
}

/// The number of `#` in a raw string opening such as `r#"` or `br"`.
fn raw_string_start(rest: &str) -> Option<u8> {
    let rest = rest.strip_prefix('b').unwrap_or(rest).strip_prefix('r')?;
    let hashes = rest.len() - rest.trim_start_matches('#').len();
    rest[hashes..].starts_with('"').then_some(hashes as u8)
}

fn is_rust_primitive(word: &str) -> bool {
    matches!(
        word,
        "bool"
            | "char"
            | "str"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "f32"
            | "f64"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colours(extension: &str, text: &str) -> Vec<Vec<(String, Token)>> {
        let document = Document::from_text(text);
        let path = format!("file.{extension}");
        let mut highlighter = Highlighter::new(language_for(Some(Path::new(&path))));
        assert!(highlighter.read_to(&document, usize::MAX, usize::MAX / 2));
        (0..document.line_count())
            .map(|line| {
                let text = document.line(line).to_string();
                highlighter
                    .spans(&document, line)
                    .into_iter()
                    .filter(|(_, token)| *token != Token::Punctuation)
                    .map(|(range, token)| (text[range].to_string(), token))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn rust_tokens() {
        let lines = colours("rs", "pub fn go(x: u32) -> &'a str { 'c' } // end");
        let expected = [
            ("pub", Token::Keyword),
            ("fn", Token::Keyword),
            ("go", Token::Function),
            ("u32", Token::Type),
            ("'a", Token::Attribute),
            ("str", Token::Type),
            ("'c'", Token::Text),
            ("// end", Token::Comment),
        ];
        let expected: Vec<_> = expected.map(|(text, t)| (text.to_string(), t)).into();
        assert_eq!(lines[0], expected);
    }

    #[test]
    fn strings_and_comments_continue_over_lines() {
        let lines = colours(
            "rs",
            "/* a /* b */\nstill */ let x = r#\"raw\n\"end\"#; let",
        );
        assert_eq!(lines[1][0], ("still */".into(), Token::Comment));
        assert_eq!(lines[2][0].1, Token::Text);
        assert_eq!(lines[2].last(), Some(&("let".into(), Token::Keyword)));
        let lines = colours("py", "x = '''a\nb''' # c\ndef");
        assert_eq!(lines[1][0], ("b'''".into(), Token::Text));
        assert_eq!(lines[2][0], ("def".into(), Token::Keyword));
    }

    #[test]
    fn json_keys_differ_from_values() {
        let lines = colours("json", r#"{"key": "value\"", "n": 1.5}"#);
        assert_eq!(lines[0][0], ("\"key\"".into(), Token::Attribute));
        assert_eq!(lines[0][1], (r#""value\"""#.into(), Token::Text));
        assert_eq!(lines[0][3], ("1.5".into(), Token::Number));
    }

    /// Odd input must never crash the scanner or produce out-of-order spans.
    #[test]
    fn every_language_survives_odd_text() {
        let samples = [
            "",
            "'",
            "\"",
            "'\\",
            "'\\n",
            "\\",
            "r#",
            "br#\"",
            "/*/",
            "é'é",
            "日本\"語\\",
            "#",
            "@",
            "$",
            "```",
            "**",
            "[",
            "<",
            "1.",
            "0x",
            "'''",
            "a'b'c",
            "#[",
            "--[[",
            "<!--",
            "\t👍'",
        ];
        for language in LANGUAGES {
            for a in samples {
                for b in samples {
                    for state in [
                        State::Normal,
                        State::Comment(2),
                        State::Raw(1),
                        State::Fence,
                    ] {
                        let text = format!("{a}{b}");
                        let (spans, _) = scan_line(language, state, &text);
                        let mut end = 0;
                        for (range, _) in spans {
                            assert!(range.start >= end, "{} {text:?}", language.name);
                            assert!(text.get(range.clone()).is_some());
                            end = range.end;
                        }
                    }
                }
            }
        }
    }
}
