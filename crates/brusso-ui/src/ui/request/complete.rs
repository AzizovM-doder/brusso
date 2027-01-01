//! Completion in the GraphQL editor: `{{variables}}`, and what the server's
//! schema allows at the cursor once it has been loaded.

use std::{cell::RefCell, rc::Rc};

use brusso_run::graphql::{self, Kind, Schema};
use gpui::{App, Task, Window};
use gpui_component::input::{CompletionProvider, Rope, RopeExt as _};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    CompletionTriggerKind, TextEdit,
};

use super::Known;

#[derive(Clone, Default)]
pub struct GraphqlCompletion {
    pub variables: Known,
    /// Set once the schema has been read.
    pub schema: Rc<RefCell<Option<Rc<Schema>>>>,
}

impl CompletionProvider for GraphqlCompletion {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        context: CompletionContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<gpui::Result<CompletionResponse>> {
        let source = text.to_string();
        let open = source
            .get(..offset)
            .and_then(|before| before.rfind("{{").map(|at| &before[at..]))
            .is_some_and(|tail| !tail.contains(['}', '\n', ' ']));
        let schema = self.schema.borrow().clone();
        let (Some(schema), false) = (schema, open) else {
            return self
                .variables
                .completions(text, offset, context, window, cx);
        };
        let (start, found) = graphql::suggest(&schema, &source, offset);
        let partial = source.get(start..offset).unwrap_or_default();
        // With nothing typed the list would take the next Enter, so it waits to
        // be asked for (Ctrl+Space). A finished word needs no list either.
        let unasked = context.trigger_kind != CompletionTriggerKind::INVOKED;
        if unasked && (partial.is_empty() || found.iter().any(|s| s.text == partial)) {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }
        let range = lsp_types::Range {
            start: text.offset_to_position(start),
            end: text.offset_to_position(offset),
        };
        let items = found
            .into_iter()
            .take(100)
            .map(|suggestion| CompletionItem {
                label: suggestion.text.clone(),
                kind: Some(match suggestion.kind {
                    Kind::Field => CompletionItemKind::FIELD,
                    Kind::Argument => CompletionItemKind::PROPERTY,
                    Kind::Value => CompletionItemKind::VALUE,
                    Kind::Type => CompletionItemKind::CLASS,
                    Kind::Variable => CompletionItemKind::VARIABLE,
                    Kind::Keyword | Kind::Directive => CompletionItemKind::KEYWORD,
                }),
                detail: Some(suggestion.detail),
                filter_text: Some(suggestion.text.clone()),
                text_edit: Some(CompletionTextEdit::Edit(TextEdit {
                    range,
                    new_text: suggestion.text,
                })),
                ..CompletionItem::default()
            })
            .collect();
        Task::ready(Ok(CompletionResponse::Array(items)))
    }

    fn is_completion_trigger(&self, offset: usize, new_text: &str, cx: &mut App) -> bool {
        new_text.ends_with('@') || self.variables.is_completion_trigger(offset, new_text, cx)
    }
}
