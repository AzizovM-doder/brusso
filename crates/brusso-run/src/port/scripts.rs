//! Renames the script calls Postman and Brusso spell differently. Only calls
//! with a counterpart are renamed; the rest is left as written.

/// Postman spelling, Brusso spelling.
const CALLS: &[(&str, &str)] = &[
    ("pm.environment.get(", "bru.getEnvVar("),
    ("pm.environment.set(", "bru.setEnvVar("),
    ("pm.environment.has(", "bru.hasEnvVar("),
    ("pm.environment.unset(", "bru.deleteEnvVar("),
    ("pm.variables.get(", "bru.getVar("),
    ("pm.variables.set(", "bru.setVar("),
    ("pm.variables.has(", "bru.hasVar("),
    ("pm.collectionVariables.get(", "bru.getCollectionVar("),
    ("pm.collectionVariables.set(", "bru.setCollectionVar("),
    ("pm.collectionVariables.has(", "bru.hasCollectionVar("),
    ("pm.collectionVariables.unset(", "bru.deleteCollectionVar("),
    ("pm.globals.get(", "bru.getGlobalEnvVar("),
    ("pm.globals.set(", "bru.setGlobalEnvVar("),
    ("pm.response.json()", "res.getBody()"),
    ("pm.response.code", "res.getStatus()"),
    ("pm.response.responseTime", "res.getResponseTime()"),
    ("pm.response.headers.get(", "res.getHeader("),
    ("pm.expect(", "expect("),
    ("pm.test(", "test("),
];

/// Spellings only old Postman exports use.
const LEGACY: &[(&str, &str)] = &[
    ("postman.setEnvironmentVariable(", "bru.setEnvVar("),
    ("postman.getEnvironmentVariable(", "bru.getEnvVar("),
    ("postman.setGlobalVariable(", "bru.setGlobalEnvVar("),
    ("postman.getGlobalVariable(", "bru.getGlobalEnvVar("),
    ("postman.setNextRequest(", "bru.setNextRequest("),
    ("pm.execution.setNextRequest(", "bru.setNextRequest("),
    (
        "pm.response.to.have.status(",
        "expect(res.getStatus()).to.equal(",
    ),
];

/// Replaces `from` where it starts a name, not inside `x.from` or `myfrom`.
fn replace_call(source: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(at) = rest.find(from) {
        out.push_str(&rest[..at]);
        let inside = out
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'));
        // `from` ending in a letter must end a name too.
        let longer = from.ends_with(char::is_alphanumeric)
            && rest[at + from.len()..]
                .starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '$'));
        out.push_str(if inside || longer { from } else { to });
        rest = &rest[at + from.len()..];
    }
    out.push_str(rest);
    out
}

pub(super) fn from_postman(source: &str) -> String {
    let mut out = source.to_string();
    for (postman, ours) in LEGACY.iter().chain(CALLS) {
        out = replace_call(&out, postman, ours);
    }
    out
}

pub(super) fn to_postman(source: &str) -> String {
    let mut out = source.to_string();
    for (postman, ours) in CALLS {
        out = replace_call(&out, ours, postman);
    }
    out
}

/// Whether a translated script still calls Postman.
pub(super) fn uses_postman(source: &str) -> bool {
    ["pm.", "postman."]
        .iter()
        .any(|p| replace_call(source, p, "\0").contains('\0'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_only_whole_calls() {
        let postman = "pm.test(\"ok\", () => { pm.expect(pm.response.code).to.eql(200) });\n\
                       pm.environment.set('a', pm.response.json().id); xpm.test(1); pm.cookies.jar()";
        let ours = from_postman(postman);
        assert_eq!(
            ours,
            "test(\"ok\", () => { expect(res.getStatus()).to.eql(200) });\n\
             bru.setEnvVar('a', res.getBody().id); xpm.test(1); pm.cookies.jar()"
        );
        assert!(uses_postman(&ours));
        assert!(!uses_postman("res.pm.x; npm.run()"));
        assert_eq!(
            to_postman("test('a', () => expect(res.getStatus()).to.equal(1)); x.test(2)"),
            "pm.test('a', () => pm.expect(pm.response.code).to.equal(1)); x.test(2)"
        );
    }
}
