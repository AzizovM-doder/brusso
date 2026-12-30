use std::collections::{BTreeMap, BTreeSet};

/// Variable name to value.
pub type Variables = BTreeMap<String, String>;

/// Stops values that refer to each other from expanding forever.
const MAX_DEPTH: usize = 8;
/// Caps the output of values that multiply each other (`a: {{b}}{{b}}`).
const MAX_LENGTH: usize = 1 << 20;
/// Caps the work when such values expand to nothing.
const MAX_EXPANSIONS: usize = 10_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Interpolated {
    pub text: String,
    /// Names that had no value and were left as `{{name}}`.
    pub unresolved: BTreeSet<String>,
}

/// Replaces `{{name}}` with the variable's value. Values may use other
/// variables. Unknown names stay in the text, as they do in Bruno.
pub fn interpolate(template: &str, variables: &Variables) -> Interpolated {
    let mut result = Interpolated::default();
    let mut budget = MAX_EXPANSIONS;
    expand(
        template,
        variables,
        &mut Vec::new(),
        &mut budget,
        &mut result,
    );
    result
}

fn expand<'a>(
    template: &str,
    variables: &'a Variables,
    stack: &mut Vec<&'a str>,
    budget: &mut usize,
    out: &mut Interpolated,
) {
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        let Some(length) = rest[start + 2..].find("}}") else {
            break;
        };
        let end = start + 2 + length + 2;
        let mut open = start;
        // In `{{a {{b}}` only the innermost pair is a placeholder.
        if let Some(inner) = rest[open + 2..end - 2].rfind("{{") {
            open += 2 + inner;
        }
        push_capped(&mut out.text, &rest[..open]);

        let placeholder = &rest[open..end];
        let name = placeholder[2..placeholder.len() - 2].trim();
        match variables.get_key_value(name) {
            Some((key, value))
                if stack.len() < MAX_DEPTH
                    && !stack.contains(&key.as_str())
                    && *budget > 0
                    && out.text.len() < MAX_LENGTH =>
            {
                *budget -= 1;
                stack.push(key);
                expand(value, variables, stack, budget, out);
                stack.pop();
            }
            found => {
                let generated = (found.is_none())
                    .then(|| crate::util::dynamic_variable(name))
                    .flatten();
                match generated {
                    Some(value) => push_capped(&mut out.text, &value),
                    None => {
                        out.unresolved.insert(name.to_string());
                        push_capped(&mut out.text, placeholder);
                    }
                }
            }
        }
        rest = &rest[end..];
    }
    push_capped(&mut out.text, rest);
}

fn push_capped(out: &mut String, text: &str) {
    if out.len() < MAX_LENGTH {
        out.push_str(text);
    }
}
