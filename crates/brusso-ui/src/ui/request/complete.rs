//! Completion in the GraphQL editor: `{{variables}}`, and what the server's
//! schema allows at the cursor once it has been loaded. And in the script
//! editors, the greyed text an AI model suggests, which Tab takes.

use std::{cell::RefCell, rc::Rc, time::Duration};

use brusso_run::{
    ai::{self, Cursor},
    graphql::{self, Kind, Schema},
    report::ReportOptions,
};
use gpui::{App, Entity, Task, WeakEntity, Window};
use gpui_component::input::{CompletionProvider, Rope, RopeExt as _};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    CompletionTriggerKind, InlineCompletionContext, InlineCompletionItem, InlineCompletionResponse,
    TextEdit,
};

use super::{Known, RequestPanel, Session};

/// How long typing has to stop before a model is asked, as in Bruno.
const PAUSE: Duration = Duration::from_millis(750);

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

/// Suggestions in one script editor, when they are turned on.
pub struct ScriptSuggestion {
    pub kind: ai::Kind,
    pub panel: WeakEntity<RequestPanel>,
    pub session: Entity<Session>,
    pub variables: Known,
}

impl ScriptSuggestion {
    /// The question for the text at `offset`, if one is worth asking.
    fn ask(
        &self,
        text: &str,
        offset: usize,
        cx: &App,
    ) -> Option<crate::runner::InFlight<Result<String, String>>> {
        let session = self.session.read(cx);
        let settings = session.store.ai();
        if !settings.autocomplete {
            return None;
        }
        let (before, after) = (text.get(..offset)?, text.get(offset..)?);
        // Too little to go on, or in the middle of a line.
        let rest = after.split('\n').next().unwrap_or_default().trim();
        if before.trim().len() < 3 || !rest.chars().all(|c| ")]}'\";,".contains(c)) {
            return None;
        }
        let context = session.context().ok()?;
        let masking = ReportOptions::for_context(&context);
        let cursor = Cursor {
            kind: self.kind,
            request: self.panel.upgrade()?.read(cx).describe(false, &masking),
            variables: self
                .variables
                .0
                .borrow()
                .iter()
                .map(|v| v.name.clone())
                .collect(),
            before: masking.mask(before),
            after: masking.mask(after),
        };
        let proxy = session.settings.proxy.clone();
        let client = context.client.clone();
        crate::runner::spawn(async move { ai::suggest(&settings, &client, &proxy, &cursor).await })
            .ok()
    }
}

impl CompletionProvider for ScriptSuggestion {
    fn completions(
        &self,
        _: &Rope,
        _: usize,
        _: CompletionContext,
        _: &mut Window,
        _: &mut App,
    ) -> Task<gpui::Result<CompletionResponse>> {
        Task::ready(Ok(CompletionResponse::Array(Vec::new())))
    }

    fn inline_completion(
        &self,
        text: &Rope,
        offset: usize,
        _: InlineCompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<gpui::Result<InlineCompletionResponse>> {
        let none = InlineCompletionResponse::Array(Vec::new());
        let Some(in_flight) = self.ask(&text.to_string(), offset, cx) else {
            return Task::ready(Ok(none));
        };
        cx.spawn(async move |_| {
            // A failure stays quiet: it would come back at every pause.
            let text = in_flight.await.and_then(|r| r).unwrap_or_default();
            if text.is_empty() {
                return Ok(none);
            }
            Ok(InlineCompletionResponse::Array(vec![
                InlineCompletionItem {
                    insert_text: text,
                    filter_text: None,
                    range: None,
                    command: None,
                    insert_text_format: None,
                },
            ]))
        })
    }

    fn inline_completion_debounce(&self) -> Duration {
        PAUSE
    }

    fn is_completion_trigger(&self, _: usize, _: &str, _: &mut App) -> bool {
        false
    }
}
