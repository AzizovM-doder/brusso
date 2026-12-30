//! `{{name}}` in the request: its colour, what it stands for on hover, and
//! completion.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use brusso_http::DYNAMIC_VARIABLES;
use brusso_run::VariableInfo;
use gpui::{App, Context, HighlightStyle, Hsla, Task, Window};
use gpui_component::input::{
    CompletionProvider, EditorState, HoverProvider, Rope, RopeExt as _, TextDecoration,
};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    Hover, HoverContents, MarkupContent, MarkupKind, TextEdit,
};

/// The variables of one request, shared with its editors.
#[derive(Clone, Default)]
pub struct Known(pub Rc<RefCell<Vec<VariableInfo>>>);

/// A `{{…}}` in a text.
pub struct Placeholder<'a> {
    /// From the first brace to the last.
    pub range: Range<usize>,
    pub name: &'a str,
}

pub fn placeholders(text: &str) -> Vec<Placeholder<'_>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find("{{").map(|i| i + at) {
        let Some(end) = text[start + 2..].find("}}").map(|i| i + start + 2) else {
            break;
        };
        // In `{{a {{b}}` only the inner pair counts.
        let open = text[start + 2..end]
            .rfind("{{")
            .map_or(start, |i| start + 2 + i);
        let name = text[open + 2..end].trim();
        if !name.is_empty() && !name.contains('\n') {
            found.push(Placeholder {
                range: open..end + 2,
                name,
            });
        }
        at = end + 2;
    }
    found
}

/// What a name stands for.
pub enum Meaning<'a> {
    Value(&'a VariableInfo),
    /// Made up anew for every request.
    Generated,
    /// Asked for before sending.
    Asked,
    Unknown,
}

impl Known {
    pub fn meaning<'a>(list: &'a [VariableInfo], name: &str) -> Meaning<'a> {
        if let Some(found) = list.iter().find(|v| v.name == name) {
            Meaning::Value(found)
        } else if DYNAMIC_VARIABLES.contains(&name) {
            Meaning::Generated
        } else if name.starts_with('?') {
            Meaning::Asked
        } else {
            Meaning::Unknown
        }
    }

    /// Colours for the placeholders of `text`.
    pub fn decorations(&self, text: &str, known: Hsla, unknown: Hsla) -> Vec<TextDecoration> {
        let list = self.0.borrow();
        placeholders(text)
            .into_iter()
            .map(|p| {
                let color = match Self::meaning(&list, p.name) {
                    Meaning::Unknown => unknown,
                    _ => known,
                };
                TextDecoration::new(
                    p.range,
                    HighlightStyle {
                        color: Some(color),
                        ..HighlightStyle::default()
                    },
                )
            })
            .collect()
    }

    /// Gives an editor hover and completion for these variables.
    pub fn attach(&self, state: &mut EditorState, _: &mut Context<EditorState>) {
        let provider = Rc::new(self.clone());
        state.lsp_mut().completion_provider = Some(provider.clone());
        state.lsp_mut().hover_provider = Some(provider);
    }
}

/// A value as it may be shown: secrets hidden, long text cut.
pub fn shown(variable: &VariableInfo) -> String {
    if variable.secret && !variable.value.is_empty() {
        return "••••••".to_string();
    }
    let line = variable.value.replace('\n', " ");
    if line.chars().count() > 60 {
        format!("{}…", line.chars().take(60).collect::<String>())
    } else {
        line
    }
}

/// The part of a name typed after an open `{{`, and where it starts.
fn typed(before: &str) -> Option<(usize, &str)> {
    let start = before.rfind("{{")? + 2;
    let partial = &before[start..];
    (!partial.contains("}}") && !partial.contains('\n') && partial.len() < 80)
        .then_some((start, partial))
}

impl CompletionProvider for Known {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        _: &mut App,
    ) -> Task<gpui::Result<CompletionResponse>> {
        let source = text.to_string();
        let empty = Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        let Some((start, partial)) = source.get(..offset).and_then(typed) else {
            return empty;
        };
        let closed = source[offset..].starts_with("}}");
        let range = lsp_types::Range {
            start: text.offset_to_position(start),
            end: text.offset_to_position(offset),
        };
        let wanted = partial.trim().to_lowercase();
        let item = |name: &str, detail: String| CompletionItem {
            label: name.to_string(),
            kind: Some(CompletionItemKind::VARIABLE),
            detail: Some(detail),
            filter_text: Some(name.to_string()),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                range,
                new_text: if closed {
                    name.to_string()
                } else {
                    format!("{name}}}}}")
                },
            })),
            ..CompletionItem::default()
        };
        let list = self.0.borrow();
        let own = list
            .iter()
            .map(|v| (v.name.as_str(), shown(v)))
            .chain(DYNAMIC_VARIABLES.iter().map(|n| (*n, "generated".into())));
        let items = own
            .filter(|(name, _)| name.to_lowercase().contains(&wanted))
            .take(50)
            .map(|(name, detail)| item(name, detail))
            .collect();
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, _: usize, new_text: &str, _: &mut App) -> bool {
        new_text
            .chars()
            .last()
            .is_some_and(|c| c.is_alphanumeric() || matches!(c, '{' | '$' | '_' | '.' | '-'))
    }
}

impl HoverProvider for Known {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        _: &mut App,
    ) -> Task<gpui::Result<Option<Hover>>> {
        let source = text.to_string();
        let found = placeholders(&source)
            .into_iter()
            .find(|p| p.range.contains(&offset));
        let hover = found.map(|p| {
            let list = self.0.borrow();
            let value = match Self::meaning(&list, p.name) {
                Meaning::Value(v) => format!("`{}`\n\nfrom {}", shown(v), v.source),
                Meaning::Generated => "Generated for every request".to_string(),
                Meaning::Asked => "Asked for before sending".to_string(),
                Meaning::Unknown => "No value. Choose an environment that has it.".to_string(),
            };
            Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value,
                }),
                range: Some(lsp_types::Range {
                    start: text.offset_to_position(p.range.start),
                    end: text.offset_to_position(p.range.end),
                }),
            }
        });
        Task::ready(Ok(hover))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_placeholders() {
        let names: Vec<_> = placeholders("a {{x}}/{{ y }} {{a {{b}} {{}} {{open")
            .iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, ["x", "y", "b"]);
        assert_eq!(typed("url {{ba"), Some((6, "ba")));
        assert_eq!(typed("{{a}} "), None);
    }
}
