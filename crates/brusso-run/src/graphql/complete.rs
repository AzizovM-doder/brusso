//! What can be typed at a place in a query: the fields of the type the cursor
//! is in, the arguments of a field, the values of an argument.

use super::{Argument, Field, Operation, Schema, TypeRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keyword,
    Field,
    Argument,
    Value,
    Type,
    Variable,
    Directive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// What is typed in.
    pub text: String,
    /// Its type, as GraphQL writes it.
    pub detail: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Name(String),
    /// `$name`
    Variable(String),
    /// `@name`
    Directive(String),
    Spread,
    Punct(char),
    /// A string or a number.
    Literal,
}

/// The tokens of `source`, or nothing when it ends inside a string or comment.
fn tokens(source: &str) -> Option<Vec<Token>> {
    let mut found = Vec::new();
    let mut chars = source.chars().peekable();
    let word = |c: &char| c.is_alphanumeric() || *c == '_';
    while let Some(c) = chars.next() {
        match c {
            '#' => {
                chars.find(|c| *c == '\n')?;
            }
            '"' => {
                // A block string starts and ends with three quotes.
                if chars.next_if_eq(&'"').is_some() {
                    if chars.next_if_eq(&'"').is_some() {
                        let mut quotes = 0;
                        while quotes < 3 {
                            quotes = if chars.next()? == '"' { quotes + 1 } else { 0 };
                        }
                    }
                } else {
                    loop {
                        match chars.next()? {
                            '\\' => {
                                chars.next();
                            }
                            '"' => break,
                            _ => {}
                        }
                    }
                }
                found.push(Token::Literal);
            }
            '$' | '@' => {
                let mut name = String::new();
                while let Some(next) = chars.next_if(word) {
                    name.push(next);
                }
                found.push(match c {
                    '$' => Token::Variable(name),
                    _ => Token::Directive(name),
                });
            }
            '.' => {
                while chars.next_if_eq(&'.').is_some() {}
                found.push(Token::Spread);
            }
            '{' | '}' | '(' | ')' | '[' | ']' | ':' | '!' | '=' | '|' | '&' => {
                found.push(Token::Punct(c));
            }
            c if c.is_ascii_digit() || c == '-' => {
                while chars.next_if(|c| word(c) || *c == '.').is_some() {}
                found.push(Token::Literal);
            }
            c if word(&c) => {
                let mut name = String::from(c);
                while let Some(next) = chars.next_if(word) {
                    name.push(next);
                }
                found.push(Token::Name(name));
            }
            _ => {}
        }
    }
    Some(found)
}

enum Frame {
    /// The fields of a type, between braces.
    Selection(String),
    /// The arguments of a field, or the fields of an input object.
    Values {
        of: Vec<Argument>,
        used: Vec<String>,
        /// The one whose value is being written.
        current: Option<Argument>,
        object: bool,
    },
    /// The variables an operation declares.
    Declarations,
}

struct Reader<'a> {
    schema: &'a Schema,
    frames: Vec<Frame>,
    /// The type the next `{` opens.
    opens: Option<String>,
    /// The field whose arguments the next `(` opens.
    field: Option<Field>,
    directive: bool,
    /// Variables declared so far, with their types as written.
    declared: Vec<(String, String)>,
}

impl Reader<'_> {
    fn read(&mut self, tokens: &[Token]) {
        for (at, token) in tokens.iter().enumerate() {
            let next = tokens.get(at + 1);
            let before = at.checked_sub(1).map(|i| &tokens[i]);
            match (self.frames.last_mut(), token) {
                (None, Token::Name(name)) => {
                    if let Some(operation) = Operation::ALL.iter().find(|o| o.word() == name) {
                        self.opens = self.schema.root(*operation).map(str::to_string);
                    } else if before == Some(&Token::Name("on".into())) {
                        self.opens = Some(name.clone());
                    }
                }
                (None, Token::Punct('(')) => self.frames.push(Frame::Declarations),
                (None, Token::Punct('{')) => {
                    let root = self.schema.root(Operation::Query).map(str::to_string);
                    let opened = self.opens.take().or(root).unwrap_or_default();
                    self.frames.push(Frame::Selection(opened));
                }
                (Some(Frame::Declarations), Token::Variable(name)) => {
                    let written = written_type(tokens.get(at + 2..).unwrap_or_default());
                    self.declared.push((name.clone(), written));
                }
                (Some(Frame::Declarations), Token::Punct(')')) => {
                    self.frames.pop();
                }
                (Some(Frame::Selection(of)), Token::Name(name)) => {
                    if before == Some(&Token::Spread) {
                        continue;
                    }
                    if before == Some(&Token::Name("on".into())) {
                        self.opens = Some(name.clone());
                    } else if next != Some(&Token::Punct(':')) {
                        let field = self.schema.fields(of).iter().find(|f| f.name == *name);
                        self.field = field.cloned();
                        self.opens = field.map(|f| f.ty.named.clone());
                    }
                }
                (Some(Frame::Selection(_)), Token::Directive(_)) => self.directive = true,
                (Some(Frame::Selection(of)), Token::Punct('{')) => {
                    // `... {` and `... @include(..) {` stay on the same type.
                    let opened = self.opens.take().unwrap_or_else(|| of.clone());
                    self.field = None;
                    self.frames.push(Frame::Selection(opened));
                }
                (Some(Frame::Selection(_)), Token::Punct('(')) => {
                    let of = if std::mem::take(&mut self.directive) {
                        vec![condition()]
                    } else {
                        self.field
                            .as_ref()
                            .map_or_else(Vec::new, |f| f.args.clone())
                    };
                    self.frames.push(Frame::Values {
                        of,
                        used: Vec::new(),
                        current: None,
                        object: false,
                    });
                }
                (Some(Frame::Selection(_)), Token::Punct('}')) => {
                    self.frames.pop();
                    self.opens = None;
                    self.field = None;
                }
                (
                    Some(Frame::Values {
                        of, used, current, ..
                    }),
                    Token::Name(name),
                ) if next == Some(&Token::Punct(':')) => {
                    used.push(name.clone());
                    *current = of.iter().find(|a| a.name == *name).cloned();
                }
                (Some(Frame::Values { current, .. }), Token::Punct('{')) => {
                    let of = current.as_ref().map_or_else(Vec::new, |argument| {
                        self.schema.input_fields(&argument.ty.named).to_vec()
                    });
                    self.frames.push(Frame::Values {
                        of,
                        used: Vec::new(),
                        current: None,
                        object: true,
                    });
                }
                (Some(Frame::Values { object: false, .. }), Token::Punct(')'))
                | (Some(Frame::Values { object: true, .. }), Token::Punct('}')) => {
                    self.frames.pop();
                }
                _ => {}
            }
        }
    }
}

/// The type of `@include(if:)` and `@skip(if:)`.
fn condition() -> Argument {
    Argument {
        name: "if".into(),
        ty: TypeRef {
            named: "Boolean".into(),
            written: "Boolean!".into(),
            required: true,
            list: false,
        },
        has_default: false,
    }
}

/// The type written at the start of `tokens`, e.g. `[ID!]!`.
fn written_type(tokens: &[Token]) -> String {
    let mut written = String::new();
    let mut named = false;
    for token in tokens {
        match token {
            Token::Punct('[') if !named => written.push('['),
            Token::Name(name) if !named => {
                written.push_str(name);
                named = true;
            }
            Token::Punct(c @ (']' | '!')) if named => written.push(*c),
            _ => break,
        }
    }
    written
}

/// The fragments the whole text declares.
fn fragments(source: &str) -> Vec<(String, String)> {
    let words: Vec<&str> = source.split_whitespace().collect();
    words
        .windows(4)
        .filter(|w| w[0] == "fragment" && w[2] == "on")
        .map(|w| (w[1].to_string(), w[3].trim_end_matches('{').to_string()))
        .collect()
}

/// What fits at `offset`, and where the word being typed starts. The word is
/// what the suggestion replaces.
pub fn suggest(schema: &Schema, source: &str, offset: usize) -> (usize, Vec<Suggestion>) {
    let Some(before) = source.get(..offset) else {
        return (offset, Vec::new());
    };
    let mut start = before
        .trim_end_matches(|c: char| c.is_alphanumeric() || c == '_')
        .len();
    if before[..start].ends_with(['$', '@']) {
        start -= 1;
    }
    let partial = &before[start..];
    let Some(tokens) = tokens(&before[..start]) else {
        return (start, Vec::new());
    };
    let mut reader = Reader {
        schema,
        frames: Vec::new(),
        opens: None,
        field: None,
        directive: false,
        declared: Vec::new(),
    };
    reader.read(&tokens);
    let last = tokens.last();
    let after_on = last == Some(&Token::Name("on".into()));

    let suggestion = |text: &str, detail: &str, kind| Suggestion {
        text: text.to_string(),
        detail: detail.to_string(),
        kind,
    };
    let mut found: Vec<Suggestion> = match reader.frames.last() {
        None if after_on => schema
            .composite()
            .map(|name| suggestion(name, "", Kind::Type))
            .collect(),
        None if last.is_none() || last == Some(&Token::Punct('}')) => Operation::ALL
            .iter()
            .filter(|o| schema.root(**o).is_some())
            .map(|o| o.word())
            .chain(["fragment"])
            .map(|word| suggestion(word, "", Kind::Keyword))
            .collect(),
        None => Vec::new(),
        Some(Frame::Declarations) if matches!(last, Some(Token::Punct(':' | '['))) => schema
            .inputs()
            .map(|name| suggestion(name, "", Kind::Type))
            .collect(),
        Some(Frame::Declarations) => Vec::new(),
        Some(Frame::Selection(of)) if partial.starts_with('@') => ["@include", "@skip"]
            .iter()
            .map(|d| suggestion(d, of, Kind::Directive))
            .collect(),
        Some(Frame::Selection(of)) if after_on => std::iter::once(of)
            .chain(schema.possible(of))
            .map(|name| suggestion(name, "", Kind::Type))
            .collect(),
        Some(Frame::Selection(_)) if last == Some(&Token::Spread) => fragments(source)
            .iter()
            .map(|(name, on)| suggestion(name, on, Kind::Type))
            .chain([suggestion("on", "", Kind::Keyword)])
            .collect(),
        Some(Frame::Selection(of)) => schema
            .fields(of)
            .iter()
            .map(|f| {
                let detail = if f.deprecated {
                    format!("{} (deprecated)", f.ty.written)
                } else {
                    f.ty.written.clone()
                };
                suggestion(&f.name, &detail, Kind::Field)
            })
            .chain([suggestion("__typename", "String!", Kind::Field)])
            .collect(),
        Some(Frame::Values {
            of, used, current, ..
        }) => {
            let writing_value = matches!(last, Some(Token::Punct(':' | '[')));
            let variables = reader
                .declared
                .iter()
                .filter(|(_, ty)| match current {
                    Some(argument) if writing_value => {
                        ty.trim_matches(['[', ']', '!']) == argument.ty.named
                    }
                    _ => partial.starts_with('$'),
                })
                .map(|(name, ty)| suggestion(&format!("${name}"), ty, Kind::Variable));
            if writing_value || partial.starts_with('$') {
                let named = current.as_ref().map_or("", |a| a.ty.named.as_str());
                let booleans: &[&str] = if named == "Boolean" {
                    &["true", "false"]
                } else {
                    &[]
                };
                variables
                    .chain(
                        schema
                            .values(named)
                            .iter()
                            .map(|v| v.as_str())
                            .chain(booleans.iter().copied())
                            .map(|v| suggestion(v, named, Kind::Value)),
                    )
                    .collect()
            } else {
                of.iter()
                    .filter(|a| !used.contains(&a.name))
                    .map(|a| suggestion(&a.name, &a.ty.written, Kind::Argument))
                    .collect()
            }
        }
    };
    let wanted = partial.to_lowercase();
    found.retain(|s| s.text.to_lowercase().contains(&wanted));
    // Those starting with what was typed come first, in the schema's order.
    found.sort_by_key(|s| !s.text.to_lowercase().starts_with(&wanted));
    (start, found)
}
